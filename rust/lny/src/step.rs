use fs_err::os::unix::fs::symlink;
use fs_err::remove_file;
use fs_err::rename;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;

use crate::blueprint::AbsPath;
use crate::blueprint::Symlink;

use anyhow::Context as _;
use anyhow::bail;
use rand::RngExt as _;
use tracing::debug;
use tracing::info;
use tracing::trace;

#[derive(Debug)]
pub struct StepQueue {
    steps: Vec<Step>,
}

impl StepQueue {
    #[tracing::instrument(name = "step_queue_new", skip_all)]
    pub fn new(
        new_generation: Vec<Symlink>,
        mut old_generation: Vec<Symlink>,
    ) -> Self {
        info!("Actualize blueprint");
        debug!("actualize blueprint into steps");
        trace!(
            new_symlinks = ?new_generation,
            old_symlinks = ?old_generation
        );

        let mut steps = Vec::with_capacity(new_generation.len());

        // First resolve destinations that exist in both generations.
        for new_symlink in new_generation {
            let old_symlink = old_generation
                .iter()
                .position(|old_symlink| old_symlink.same_dst(&new_symlink))
                .map(|index| old_generation.remove(index));

            let step = match old_symlink {
                Some(old_symlink)
                    if !old_symlink.same_src(&new_symlink) =>
                {
                    Step::Replace {
                        dst: new_symlink.dst,
                        new_src: new_symlink.src,
                        old_src: old_symlink.src,
                    }
                }
                Some(_) | None => Step::Ensure {
                    symlink: new_symlink,
                },
            };
            trace!(?step);
            steps.push(step);
        }

        // A newly managed ancestor replaces all old managed descendants as
        // one topology transition. Keeping these as independent Create and
        // Remove steps would either reject the existing directory in the
        // feasibility pass or traverse the newly created symlink on retry.
        let mut steps: Vec<Step> = steps
            .into_iter()
            .map(|step| {
                let Step::Ensure { symlink } = step else {
                    return step;
                };
                let collapsed_symlinks: Vec<Symlink> = old_generation
                    .extract_if(.., |old_symlink| {
                        symlink.dst_is_ancestor_of(old_symlink)
                    })
                    .collect();
                if collapsed_symlinks.is_empty() {
                    Step::Ensure { symlink }
                } else {
                    Step::Collapse {
                        new_symlink: symlink,
                        old_symlinks: collapsed_symlinks,
                    }
                }
            })
            .collect();

        // The inverse transition also has to be one step: remove the old
        // ancestor before creating descendants, otherwise creation follows
        // the old symlink and writes into its source directory. Remaining
        // old destinations are unrelated removals.
        for old_symlink in old_generation {
            let mut expansion_index = None;
            let mut expanded_symlinks = Vec::new();
            let mut updated_steps = Vec::with_capacity(steps.len());

            for step in steps {
                if let Step::Ensure { symlink } = step {
                    if old_symlink.dst_is_ancestor_of(&symlink) {
                        expansion_index.get_or_insert(updated_steps.len());
                        expanded_symlinks.push(symlink);
                    } else {
                        updated_steps.push(Step::Ensure { symlink });
                    }
                } else {
                    updated_steps.push(step);
                }
            }

            if let Some(expansion_index) = expansion_index {
                updated_steps.insert(
                    expansion_index,
                    Step::Expand {
                        new_symlinks: expanded_symlinks,
                        old_symlink,
                    },
                );
            } else {
                let step = Step::Remove { old_symlink };
                trace!(?step);
                updated_steps.push(step);
            }
            steps = updated_steps;
        }

        Self { steps }
    }

    pub fn check_feasibility(&self) -> anyhow::Result<()> {
        for step in &self.steps {
            step.check_feasibility()?;
        }
        Ok(())
    }

    /// One-line summary of the planned steps, e.g. `ensure 2, remove 1`.
    /// Zero counts are omitted, so an empty plan is `nothing to do`.
    /// Counts describe the plan, not the outcome. An `Ensure` whose dst
    /// already points at src is counted although executing it is a no-op.
    #[expect(
        clippy::rest_pattern_accessible_field,
        reason = "Only the variant kind is counted"
    )]
    pub fn plan_summary(&self) -> String {
        let (mut ensure, mut replace) = (0, 0);
        let (mut collapse, mut expand, mut remove) = (0, 0, 0);
        for step in &self.steps {
            match step {
                Step::Ensure { .. } => ensure += 1,
                Step::Replace { .. } => replace += 1,
                Step::Collapse { .. } => collapse += 1,
                Step::Expand { .. } => expand += 1,
                Step::Remove { .. } => remove += 1,
            }
        }

        let mut parts = Vec::new();
        for (label, count) in [
            ("ensure", ensure),
            ("replace", replace),
            ("collapse", collapse),
            ("expand", expand),
            ("remove", remove),
        ] {
            if count > 0 {
                parts.push(format!("{label} {count}"));
            }
        }

        if parts.is_empty() {
            "nothing to do".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

impl IntoIterator for StepQueue {
    type Item = Step;
    type IntoIter = std::vec::IntoIter<Step>;

    fn into_iter(self) -> Self::IntoIter {
        self.steps.into_iter()
    }
}

/// N.B. Best effort [TOC/TOU](https://w.wiki/GQE) prevention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Ensure a desired symlink exists, creating it when absent.
    Ensure {
        symlink: Symlink,
    },
    Remove {
        old_symlink: Symlink,
    },
    Replace {
        dst: AbsPath,
        new_src: AbsPath,
        old_src: AbsPath,
    },
    /// Replace managed descendants and their directory tree with one link.
    Collapse {
        new_symlink: Symlink,
        old_symlinks: Vec<Symlink>,
    },
    /// Replace one managed ancestor link with links below its destination.
    Expand {
        new_symlinks: Vec<Symlink>,
        old_symlink: Symlink,
    },
}

impl Step {
    /// Check whether this step is feasible without mutating the filesystem.
    ///
    /// N.B. Catches path topology mistakes and collisions but
    /// intentionally does not probe writability. The rationale is in
    /// [`Self::ensure_creatable_topology`]. ENOSPC, permission errors,
    /// and similar surface only at [`Self::execute`] time.
    #[inline]
    pub fn check_feasibility(&self) -> anyhow::Result<()> {
        self.real_execute(true)
    }

    #[inline]
    pub fn execute(self) -> anyhow::Result<()> {
        self.real_execute(false)
    }

    #[tracing::instrument(name = "step_execute", skip(self))]
    fn real_execute(&self, dry: bool) -> anyhow::Result<()> {
        trace!(?self);
        match self {
            Self::Ensure { symlink } => {
                Self::create_symlink(symlink, dry)?;
            }
            Self::Replace {
                dst,
                new_src,
                old_src,
            } => Self::replace_symlink(dst, new_src, old_src, dry)?,
            Self::Remove { old_symlink } => {
                Self::remove_symlink(old_symlink, dry)?;
            }
            Self::Collapse {
                new_symlink,
                old_symlinks,
            } => Self::collapse_symlinks(new_symlink, old_symlinks, dry)?,
            Self::Expand {
                new_symlinks,
                old_symlink,
            } => Self::expand_symlinks(new_symlinks, old_symlink, dry)?,
        }
        Ok(())
    }

    #[tracing::instrument]
    #[inline]
    fn create_symlink(
        new_symlink: &Symlink,
        dry: bool,
    ) -> anyhow::Result<()> {
        let Symlink { src, dst } = new_symlink;
        let dst_fact = DstFact::check(src, dst)?;

        if dst_fact.is_collision() {
            debug!("dst collides");
            bail!(
                r#"Symlink target "{}" is occupied by another file"#,
                dst.display()
            );
        }

        // N.B. Deliberately allow a nonexistent src (e.g. linking
        // before installing). Emit a trace so typos are diagnosable.
        if !fs_err::exists(src).unwrap_or(false) {
            trace!(
                ?src,
                "src does not exist; will create a dangling symlink"
            );
        }

        if dry {
            debug!("dry run, check feasibility");
            Self::ensure_creatable_topology(dst)?;
            return Ok(());
        }

        debug!("not dry run, do symlink");

        if matches!(dst_fact, DstFact::SymlinkToSrc) {
            debug!("dst points to src already, nothing to do");
            return Ok(());
        }

        if let Some(parent) = dst.parent() {
            debug!("attempt to create parent dirs");
            fs_err::create_dir_all(parent)?;
        }

        debug!("ready to create the real symlink");
        symlink(src, dst)?;

        Ok(())
    }

    #[tracing::instrument]
    #[inline]
    fn replace_symlink(
        dst: &Path,
        new_src: &Path,
        old_src: &Path,
        dry: bool,
    ) -> anyhow::Result<()> {
        // A prior run may have already swapped this link but died
        // before recording it. If dst already points to the new src
        // the replacement is done; the old-src check below would
        // misread it as a foreign link.
        if matches!(DstFact::check(new_src, dst)?, DstFact::SymlinkToSrc) {
            debug!(
                "dst already points to the new src, nothing to replace"
            );
            return Ok(());
        }

        let dst_fact = DstFact::check(old_src, dst)?;

        if dst_fact.is_collision() {
            debug!("dst collides");
            bail!(
                r#"Symlink target "{}" is not controlled by us, \
                refuse to replace"#,
                dst.display(),
            );
        }

        if matches!(dst_fact, DstFact::NotExist) {
            debug!("dst not exist, ignore");
        }

        if dry {
            debug!("dry run, check feasibility");
            Self::ensure_creatable_topology(dst)?;
            return Ok(());
        }

        debug!("not dry run, replace symlink");

        // dst may not exist if the old blueprint was never applied or was
        // removed out of band. In that case replacement behaves like create.
        if let Some(parent) = dst.parent() {
            debug!("attempt to create parent dirs");
            fs_err::create_dir_all(parent)?;
        }

        let tmp_dst = {
            use rand::distr::Alphanumeric;
            trace!("generate temporary dst");
            let suffix = rand::rng()
                .sample_iter(&Alphanumeric)
                .take(6)
                .map(char::from)
                .collect::<String>();
            let mut ostr = dst.as_os_str().to_owned();
            ostr.push(suffix);
            let tmp_dst = PathBuf::from(ostr);
            trace!(?tmp_dst);
            tmp_dst
        };
        symlink(new_src, &tmp_dst).context(
            "failed to link to the temporary target; \
             the existing symlink is intact",
        )?;
        if let Err(rename_error) = rename(&tmp_dst, dst) {
            debug!("error when renaming symlink, remove tmp file");
            if let Err(cleanup_error) = remove_file(&tmp_dst) {
                return Err(cleanup_error).context(format!(
                    "filesystem might be cooked; \
                     original rename error: {rename_error}",
                ));
            }
            return Err(rename_error.into());
        }
        Ok(())
    }

    fn remove_symlink(
        old_symlink: &Symlink,
        dry: bool,
    ) -> anyhow::Result<()> {
        let Symlink { src, dst } = old_symlink;
        let dst_fact = DstFact::check(src, dst)?;

        if dst_fact.is_collision() {
            debug!("dst collides");
            bail!(
                r#"Symlink target "{}" is not controlled by us, \
                refuse to remove"#,
                dst.display(),
            );
        }

        if dry {
            debug!("dry run");
            return Ok(());
        }

        debug!("not dry run, remove symlink");
        if matches!(dst_fact, DstFact::NotExist) {
            debug!("dst does not exist, do nothing");
            return Ok(());
        }

        debug!("ready to remove the old symlink");
        remove_file(dst)?;

        if let Some(parent) = dst.parent() {
            Self::remove_empty_parent_dirs(parent)?;
        }

        Ok(())
    }

    #[tracing::instrument(skip(old_symlinks))]
    fn collapse_symlinks(
        new_symlink: &Symlink,
        old_symlinks: &[Symlink],
        dry: bool,
    ) -> anyhow::Result<()> {
        if old_symlinks.is_empty()
            || !old_symlinks.iter().all(|old_symlink| {
                new_symlink.dst_is_ancestor_of(old_symlink)
            })
        {
            bail!("[BUG] invalid collapse topology");
        }

        match DstFact::check(&new_symlink.src, &new_symlink.dst)? {
            DstFact::SymlinkToSrc => {
                // A previous run completed the collapse. Descendant paths now
                // traverse the new link and must not be treated as old links.
                debug!("collapsed symlink already exists, do nothing");
                return Ok(());
            }
            DstFact::NotExist => {
                if dry {
                    Self::ensure_creatable_topology(&new_symlink.dst)?;
                    return Ok(());
                }
                return Self::create_symlink(new_symlink, false);
            }
            DstFact::SymlinkNotSrc => {
                bail!(
                    r#"Symlink target "{}" is occupied by another symlink"#,
                    new_symlink.dst.display()
                );
            }
            DstFact::Exist => {
                let metadata = fs_err::symlink_metadata(&new_symlink.dst)?;
                if !metadata.is_dir() {
                    bail!(
                        r#"Symlink target "{}" is occupied by another file"#,
                        new_symlink.dst.display()
                    );
                }
            }
        }

        // Refuse before mutation if any declared child is no longer ours or
        // any unrelated entry would keep the destination directory alive.
        for old_symlink in old_symlinks {
            Self::remove_symlink(old_symlink, true)?;
        }
        if !Self::directory_will_be_pruned(&new_symlink.dst, old_symlinks)?
        {
            bail!(
                r#"Directory "{}" contains paths not controlled by lny, \
                    refuse to replace it with a symlink"#,
                new_symlink.dst.display()
            );
        }
        Self::ensure_creatable_topology(&new_symlink.dst)?;

        if dry {
            return Ok(());
        }

        for old_symlink in old_symlinks {
            Self::remove_symlink(old_symlink, false)?;
        }
        // Missing descendants may leave empty directories from an
        // interrupted prior run. This cleanup is safe here because the
        // feasibility pass proved the entire tree is managed by this
        // collapse transition.
        for old_symlink in old_symlinks {
            if let Some(parent) = old_symlink.dst.parent() {
                Self::remove_empty_parent_dirs(parent)?;
            }
        }
        Self::create_symlink(new_symlink, false)
    }

    #[tracing::instrument(skip(new_symlinks))]
    fn expand_symlinks(
        new_symlinks: &[Symlink],
        old_symlink: &Symlink,
        dry: bool,
    ) -> anyhow::Result<()> {
        if new_symlinks.is_empty()
            || !new_symlinks.iter().all(|new_symlink| {
                old_symlink.dst_is_ancestor_of(new_symlink)
            })
        {
            bail!("[BUG] invalid expansion topology");
        }

        let dst_fact = DstFact::check(&old_symlink.src, &old_symlink.dst)?;
        match dst_fact {
            DstFact::SymlinkToSrc => {
                // All descendant destinations disappear when this link is
                // removed, so checking them through the link would inspect
                // the old source tree rather than the future filesystem.
                Self::ensure_creatable_topology(&old_symlink.dst)?;
                if dry {
                    return Ok(());
                }
                Self::remove_symlink(old_symlink, false)?;
            }
            DstFact::NotExist => {}
            DstFact::Exist => {
                let metadata = fs_err::symlink_metadata(&old_symlink.dst)?;
                if !metadata.is_dir() {
                    bail!(
                        r#"Symlink target "{}" is not controlled by us, \
                            refuse to expand"#,
                        old_symlink.dst.display()
                    );
                }
            }
            DstFact::SymlinkNotSrc => {
                bail!(
                    r#"Symlink target "{}" is not controlled by us, \
                        refuse to expand"#,
                    old_symlink.dst.display()
                );
            }
        }

        for new_symlink in new_symlinks {
            Self::create_symlink(new_symlink, dry)?;
        }
        Ok(())
    }

    fn directory_will_be_pruned(
        path: &Path,
        old_symlinks: &[Symlink],
    ) -> anyhow::Result<bool> {
        let has_managed_descendant = old_symlinks
            .iter()
            .any(|old_symlink| old_symlink.dst.starts_with(path));
        if !has_managed_descendant {
            return Ok(false);
        }

        let entries = fs_err::read_dir(path)?;
        for entry in entries {
            let entry = entry?;
            let entry_path = entry.path();
            if old_symlinks.iter().any(|old_symlink| {
                old_symlink.dst.as_ref() == entry_path.as_path()
            }) {
                continue;
            }

            let file_type = entry.file_type()?;
            if file_type.is_dir()
                && Self::directory_will_be_pruned(
                    &entry_path,
                    old_symlinks,
                )?
            {
                continue;
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Walk up from `dst`'s parent and bail if any existing ancestor
    /// is neither a directory nor a symlink. Catches typo'd paths like
    /// `/etc/hosts/foo` before the real pass commits anything.
    ///
    /// Topology-only by design: writability probing via `access(2)` is
    /// TOCTOU-prone and opens an unbounded scope (quotas, ACLs, MAC,
    /// read-only filesystems). Permission errors from the real write
    /// path produce clear OS-level messages; topology errors do not.
    #[inline]
    #[tracing::instrument]
    fn ensure_creatable_topology(dst: &Path) -> anyhow::Result<()> {
        debug!("check topology of dst");
        let Some(parent) = dst.parent() else {
            bail!(r#"dst "{}" has no parent"#, dst.display());
        };
        for ancestor in parent.ancestors() {
            match fs_err::symlink_metadata(ancestor) {
                Ok(md) if md.is_dir() || md.is_symlink() => return Ok(()),
                Ok(_) => bail!(
                    r#"Path component "{}" exists but is not a directory, \
                        cannot create symlink at "{}""#,
                    ancestor.display(),
                    dst.display(),
                ),
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
        bail!(r#"No existing ancestor found for dst "{}""#, dst.display());
    }

    /// Walk up from `path` removing empty ancestor directories, stopping
    /// at the first non-empty one. The walk is unbounded (up to `/`) and
    /// does not track ownership. The state file records symlinks only,
    /// not created directories, so dirs you created manually may be
    /// pruned if they become empty. Accepted under the assumption that
    /// all symlinks in a managed tree belong to lny.
    #[inline]
    #[tracing::instrument]
    fn remove_empty_parent_dirs(path: &Path) -> anyhow::Result<()> {
        debug!("attempt to remove empty parent dirs");
        trace!(?path);
        for ancestor in path.ancestors() {
            trace!(?ancestor, "parent's ancestor");
            let metadata = match fs_err::symlink_metadata(ancestor) {
                Ok(metadata) => metadata,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.into()),
            };
            let is_empty_dir = metadata.is_dir()
                && fs_err::read_dir(ancestor)?.next().is_none();
            if !is_empty_dir {
                debug!("not empty, skip remaining ancestors");
                return Ok(());
            }

            debug!("ancestor dir is empty, remove it");
            fs_err::remove_dir(ancestor)?;
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum DstFact {
    /// Solid collision between two unrelated files.
    Exist,
    /// `dst` is a symlink not pointing to our `src`.
    SymlinkNotSrc,
    /// `dst` is a symlink pointing to our `src`.
    SymlinkToSrc,
    /// Nothing occupies `dst`.
    NotExist,
}

impl DstFact {
    #[inline]
    #[tracing::instrument(name = "dst_fact_check")]
    pub fn check(src: &Path, dst: &Path) -> anyhow::Result<Self> {
        debug!("check potential collision");
        match fs_err::symlink_metadata(dst) {
            Ok(metadata) if metadata.is_symlink() => {
                debug!("dst is a symlink, do further checks");
                if fs_err::read_link(dst)? == src {
                    debug!("dst symlink is ours");
                    Ok(Self::SymlinkToSrc)
                } else {
                    debug!("dst symlink doesn't point to our src");
                    Ok(Self::SymlinkNotSrc)
                }
            }
            Ok(_) => {
                debug!("dst is not a symlink, it can't be ours");
                Ok(Self::Exist)
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                debug!("dst is clear from collision");
                Ok(Self::NotExist)
            }
            Err(err) => Err(err.into()),
        }
    }

    pub fn is_collision(&self) -> bool {
        match self {
            Self::Exist | Self::SymlinkNotSrc => true,
            Self::SymlinkToSrc | Self::NotExist => false,
        }
    }
}

#[expect(clippy::unwrap_used, reason = "Tests")]
#[cfg(test)]
mod test {
    use super::*;
    use crate::blueprint::AbsPath;
    use std::assert_matches;

    use assert_fs::TempDir;
    use assert_fs::prelude::*;

    use fs_err::os::unix::fs::symlink;
    use fs_err::remove_file;
    use tap::Tap as _;

    fn lexists(path: &Path) -> bool {
        fs_err::symlink_metadata(path).is_ok()
    }

    #[macro_export]
    macro_rules! make_tempdir {
        () => {{ TempDir::new().expect("Failed to setup tempdir") }};
    }

    #[macro_export]
    macro_rules! make_symlink {
        () => {{ make_symlink!("/ssrc", "/ddst") }};
        ( $src:expr ) => {
            make_symlink!($src, "/ddst")
        };
        ( $src:expr, $dst:expr ) => {{
            let src = AbsPath::from_test_str($src)
                .expect("Failed to make src AbsPath");
            let dst = AbsPath::from_test_str($dst)
                .expect("Failed to make dst AbsPath");
            Symlink { src, dst }
        }};
    }

    macro_rules! make_random_str {
        () => {{
            use rand::distr::Alphanumeric;
            rand::rng()
                .sample_iter(&Alphanumeric)
                .take(8)
                .map(char::from)
                .collect::<String>()
        }};
    }

    #[test]
    fn generate_steps() {
        // no step
        {
            let queue = StepQueue::new(vec![], vec![]);
            assert_eq!(queue.steps, [] as [Step; 0]);
        }
        // ensure
        {
            let sym = make_symlink!();
            let queue = StepQueue::new(vec![sym.clone()], vec![]);
            assert_eq!(queue.steps, vec![Step::Ensure { symlink: sym }]);
        }
        // remove
        {
            let sym = make_symlink!();
            let queue = StepQueue::new(vec![], vec![sym.clone()]);
            assert_eq!(
                queue.steps,
                vec![Step::Remove { old_symlink: sym }]
            );
        }
        // Replace
        {
            let new_symlink = make_symlink!("/src_new", "/dst");
            let old_symlink = make_symlink!("/src_old", "/dst");

            let queue = StepQueue::new(
                vec![new_symlink.clone()],
                vec![old_symlink.clone()],
            );
            assert_eq!(
                queue.steps,
                vec![Step::Replace {
                    dst: new_symlink.dst,
                    new_src: new_symlink.src,
                    old_src: old_symlink.src,
                }]
            );
        }
        // unchanged declarations are still enforced
        {
            let new_symlink = make_symlink!("/src_x", "/dst");
            let old_symlink = make_symlink!("/src_x", "/dst");

            let queue = StepQueue::new(
                vec![new_symlink.clone()],
                vec![old_symlink],
            );
            assert_eq!(
                queue.steps,
                vec![Step::Ensure {
                    symlink: new_symlink
                }]
            );
        }
        // Mixed
        {
            let unc_symlink = make_symlink!("/uncha", "/unch_dst");
            let new_symlink = make_symlink!("/src_new_1", "/dst_1");
            let del_symlink = make_symlink!("/src_old", "/dst_dd");
            let rep_symlink_old =
                make_symlink!("/src_ooo", "/dst_replace");
            let rep_symlink_new =
                make_symlink!("/src_yee", "/dst_replace");

            let new_symlinks = vec![
                unc_symlink.clone(),
                new_symlink.clone(),
                rep_symlink_new.clone(),
            ];

            let old_symlinks = vec![
                unc_symlink.clone(),
                del_symlink.clone(),
                rep_symlink_old.clone(),
            ];

            let queue = StepQueue::new(new_symlinks, old_symlinks);
            assert_eq!(
                queue.steps,
                vec![
                    Step::Ensure {
                        symlink: unc_symlink
                    },
                    Step::Ensure {
                        symlink: new_symlink
                    },
                    Step::Replace {
                        dst: rep_symlink_new.dst,
                        new_src: rep_symlink_new.src,
                        old_src: rep_symlink_old.src,
                    },
                    Step::Remove {
                        old_symlink: del_symlink
                    },
                ]
            );
        }
    }

    /// The iterator must yield steps in insertion order (FIFO), not LIFO.
    #[test]
    fn step_queue_is_fifo() {
        // New-generation steps precede unrelated old-generation removals.
        let first = make_symlink!("/a", "/dst_a");
        let second = make_symlink!("/b", "/dst_b");
        let removed = make_symlink!("/c", "/dst_c");

        let queue = StepQueue::new(
            vec![first.clone(), second.clone()],
            vec![removed.clone()],
        );

        let steps: Vec<Step> = queue.into_iter().collect();
        assert_eq!(
            steps,
            vec![
                Step::Ensure { symlink: first },
                Step::Ensure { symlink: second },
                Step::Remove {
                    old_symlink: removed
                },
            ]
        );
    }

    #[test]
    fn plan_summary_format() {
        // empty plan
        {
            let queue = StepQueue::new(vec![], vec![]);
            assert_eq!(queue.plan_summary(), "nothing to do");
        }
        // ensure, replace, remove
        {
            let queue = StepQueue::new(
                vec![
                    make_symlink!("/src_new", "/dst_new"),
                    make_symlink!("/src_new", "/dst_replaced"),
                ],
                vec![
                    make_symlink!("/src_old", "/dst_replaced"),
                    make_symlink!("/src_old", "/dst_removed"),
                ],
            );
            assert_eq!(
                queue.plan_summary(),
                "ensure 1, replace 1, remove 1"
            );
        }
        // collapse, expand
        {
            let collapse_queue = StepQueue::new(
                vec![make_symlink!("/src_anc", "/anc")],
                vec![make_symlink!("/src_child", "/anc/child")],
            );
            assert_eq!(collapse_queue.plan_summary(), "collapse 1");

            let expand_queue = StepQueue::new(
                vec![make_symlink!("/src_child", "/anc/child")],
                vec![make_symlink!("/src_anc", "/anc")],
            );
            assert_eq!(expand_queue.plan_summary(), "expand 1");
        }
    }

    #[test]
    fn check_collision() {
        let top = make_tempdir!();
        let src = top.child("src");
        let dst = top.child("dst");

        // collide
        dst.touch().unwrap();
        assert_matches!(
            DstFact::check(src.path(), dst.path()).unwrap(),
            DstFact::Exist
        );
        remove_file(dst.path()).unwrap();

        // symlink collide
        symlink("/yeebie", dst.path()).unwrap();
        assert_matches!(
            DstFact::check(src.path(), dst.path()).unwrap(),
            DstFact::SymlinkNotSrc
        );
        remove_file(dst.path()).unwrap();

        // our symlink
        symlink(src.path(), dst.path()).unwrap();
        assert_matches!(
            DstFact::check(src.path(), dst.path()).unwrap(),
            DstFact::SymlinkToSrc
        );
        remove_file(dst.path()).unwrap();

        // coast is clear
        assert_matches!(
            DstFact::check(src.path(), dst.path()).unwrap(),
            DstFact::NotExist
        );
    }

    #[test]
    fn ensure_creatable_topology() {
        let top = make_tempdir!();

        // parent exists and is a dir
        {
            let dst = top.child(make_random_str!());
            Step::ensure_creatable_topology(dst.path()).unwrap();
        }

        // partial chain missing, no obstacle
        {
            let grandparent = top.child(make_random_str!());
            let parent = grandparent.child(make_random_str!());
            let dst = parent.child(make_random_str!());
            // parent and grandparent don't exist yet
            Step::ensure_creatable_topology(dst.path()).unwrap();
        }

        // ancestor is a regular file
        {
            let file = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());
            let dst = file.child(make_random_str!());
            assert!(Step::ensure_creatable_topology(dst.path()).is_err());
        }

        // ancestor is a symlink (deferred to OS at write time)
        {
            let real_dir = top
                .child(make_random_str!())
                .tap(|it| it.create_dir_all().unwrap());
            let link = top.child(make_random_str!());
            symlink(real_dir.path(), link.path()).unwrap();
            let dst = link.child(make_random_str!());
            Step::ensure_creatable_topology(dst.path()).unwrap();
        }
    }

    #[test]
    fn create_symlink() {
        let top = make_tempdir!();

        let src =
            top.child(make_random_str!()).tap(|it| it.touch().unwrap());
        let dst = top.child(make_random_str!());

        let sym =
            make_symlink!(src.to_str().unwrap(), dst.to_str().unwrap());
        let step = Step::Ensure { symlink: sym };

        // create symlink normally
        step.clone().execute().unwrap();
        // TODO structural error
        assert!(
            dst.path().is_symlink()
                && fs_err::read_link(dst.path()).unwrap() == src.path()
        );

        // our symlinks (executed once, dst now is to src)
        step.execute().unwrap();

        // dst is a symlink but not ours
        let foreign_sym =
            make_symlink!("/bbbbbr", dst.path().to_str().unwrap());
        let foreign_step = Step::Ensure {
            symlink: foreign_sym,
        };
        remove_file(dst.path()).unwrap();
        symlink(src.path(), dst.path()).unwrap();
        assert!(foreign_step.execute().is_err());

        // create missing parent dirs
        {
            // don't create the dir
            let dir = top.child(make_random_str!());
            let nested_src = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());
            let nested_dst = dir.child(make_random_str!());

            let symlink = make_symlink!(
                nested_src.to_str().unwrap(),
                nested_dst.to_str().unwrap()
            );
            let symlink = Step::Ensure { symlink };

            symlink.execute().unwrap();
            assert!(lexists(dir.path()));
            assert!(fs_err::symlink_metadata(&dir).unwrap().is_dir());
            assert_eq!(
                fs_err::read_link(&nested_dst).unwrap(),
                nested_src.path()
            );
        }
    }

    #[test]
    fn remove_symlink() {
        let top = make_tempdir!();
        let src = top.child("src").tap(|it| it.touch().unwrap());
        let dst = top.child("dst");

        let sym =
            make_symlink!(&src.to_str().unwrap(), &dst.to_str().unwrap());
        let step = Step::Remove { old_symlink: sym };

        // normal case
        symlink(&src, &dst).unwrap();
        step.clone().execute().unwrap();
        assert!(!fs_err::exists(&dst).unwrap());

        // Not our symlinks
        // the dst is removed last step, this symlink call
        // shouldn't fail because of "file already exists"
        symlink("/", &dst).unwrap();
        assert!(step.clone().execute().is_err());
        assert!(lexists(&dst));

        // dst already deleted
        remove_file(&dst).unwrap();
        step.execute().unwrap();

        // A missing managed link is a no-op, including its empty parent.
        {
            let empty_parent = top
                .child(make_random_str!())
                .tap(|it| it.create_dir_all().unwrap());
            let missing_dst = empty_parent.child(make_random_str!());
            let missing_symlink = make_symlink!(
                src.to_str().unwrap(),
                missing_dst.to_str().unwrap()
            );

            Step::Remove {
                old_symlink: missing_symlink,
            }
            .execute()
            .unwrap();

            assert!(lexists(empty_parent.path()));
        }

        // clean up the remaining dirs
        {
            let dir = top
                .child(make_random_str!())
                .tap(|it| it.create_dir_all().unwrap());
            let dir_dir = dir
                .child(make_random_str!())
                .tap(|it| it.create_dir_all().unwrap());
            let dir_dir_dir = dir_dir
                .child(make_random_str!())
                .tap(|it| it.create_dir_all().unwrap());

            let no_touch_text = make_random_str!();
            let no_touch = dir_dir
                .child(make_random_str!())
                .tap(|it| it.write_str(&no_touch_text).unwrap());

            let nested_src = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());
            let nested_dst = dir_dir_dir
                .child(make_random_str!())
                .tap(|it| it.symlink_to_file(&nested_src).unwrap());

            let symlink = make_symlink!(
                nested_src.to_str().unwrap(),
                nested_dst.to_str().unwrap()
            );
            let nested_step = Step::Remove {
                old_symlink: symlink,
            };

            nested_step.execute().unwrap();

            assert!(lexists(dir.path()));
            assert!(lexists(dir_dir.path()));
            assert!(!lexists(dir_dir_dir.path()));

            assert!(!lexists(nested_dst.path()));
            assert_eq!(
                fs_err::read_to_string(no_touch).unwrap(),
                no_touch_text
            );
        }
    }

    #[test]
    fn replace_symlink() {
        // normal case
        {
            let top = make_tempdir!();
            let old_src =
                top.child("old_src").tap(|it| it.touch().unwrap());
            let new_src = top.child("src").tap(|it| it.touch().unwrap());
            let dst = top.child("dst");

            symlink(&old_src, &dst).unwrap();

            let new_symlink = make_symlink!(
                &new_src.to_str().unwrap(),
                &dst.to_str().unwrap()
            );
            let old_symlink = make_symlink!(
                &old_src.to_str().unwrap(),
                &dst.to_str().unwrap()
            );
            let step = Step::Replace {
                dst: new_symlink.dst,
                new_src: new_symlink.src,
                old_src: old_symlink.src,
            };

            step.execute().unwrap();
            assert_eq!(
                fs_err::read_link(&dst).unwrap().as_path(),
                new_src.path()
            );
        }
        // not ours
        {
            let top = make_tempdir!();
            let old_src =
                top.child("old_src").tap(|it| it.touch().unwrap());
            let new_src = top.child("src").tap(|it| it.touch().unwrap());
            let dst = top.child("dst");

            let new_symlink = make_symlink!(
                &new_src.to_str().unwrap(),
                &dst.to_str().unwrap()
            );
            let old_symlink = make_symlink!(
                &old_src.to_str().unwrap(),
                &dst.to_str().unwrap()
            );
            let step = Step::Replace {
                dst: new_symlink.dst,
                new_src: new_symlink.src,
                old_src: old_symlink.src,
            };

            let trdsrc = top.child("trd").tap(|it| it.touch().unwrap());
            symlink(&trdsrc, &dst).unwrap();

            assert!(step.execute().is_err());
            assert_eq!(fs_err::read_link(&dst).unwrap(), trdsrc.path());
        }
        // subdirs
        {
            let top = make_tempdir!();
            let dir = top
                .child(make_random_str!())
                .tap(|it| it.create_dir_all().unwrap());

            let old_src = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());
            let new_src = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());

            let dst = dir
                .child(make_random_str!())
                .tap(|it| it.symlink_to_file(&old_src).unwrap());

            let new_symlink = make_symlink!(
                &new_src.to_str().unwrap(),
                &dst.to_str().unwrap()
            );
            let old_symlink = make_symlink!(
                &old_src.to_str().unwrap(),
                &dst.to_str().unwrap()
            );
            let step = Step::Replace {
                dst: new_symlink.dst,
                new_src: new_symlink.src,
                old_src: old_symlink.src,
            };

            step.execute().unwrap();
            assert!(fs_err::symlink_metadata(&dir).unwrap().is_dir());
        }
        // Regression for BUGS.md #1: parent dir doesn't exist.
        {
            let top = make_tempdir!();
            let dir = top.child(make_random_str!()); // deliberately not created
            let old_src = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());
            let new_src = top
                .child(make_random_str!())
                .tap(|it| it.touch().unwrap());
            let dst = dir.child(make_random_str!());

            let new_symlink = make_symlink!(
                new_src.to_str().unwrap(),
                dst.to_str().unwrap()
            );
            let old_symlink = make_symlink!(
                old_src.to_str().unwrap(),
                dst.to_str().unwrap()
            );
            let step = Step::Replace {
                dst: new_symlink.dst,
                new_src: new_symlink.src,
                old_src: old_symlink.src,
            };

            step.execute().unwrap();
            assert!(lexists(dir.path()));
            assert!(fs_err::symlink_metadata(&dir).unwrap().is_dir());
            assert!(
                dst.is_symlink()
                    && fs_err::read_link(&dst).unwrap() == new_src.path()
            );
        }
    }

    // An interrupted run may leave dst already pointing at the new src.
    // Re-running the replacement must be a no-op, not a "not controlled
    // by us" refusal.
    #[test]
    fn replace_symlink_already_applied() {
        let top = make_tempdir!();
        let old_src = top.child("old_src").tap(|it| it.touch().unwrap());
        let new_src = top.child("src").tap(|it| it.touch().unwrap());
        let dst = top.child("dst");

        symlink(&new_src, &dst).unwrap();

        let new_symlink = make_symlink!(
            &new_src.to_str().unwrap(),
            &dst.to_str().unwrap()
        );
        let old_symlink = make_symlink!(
            &old_src.to_str().unwrap(),
            &dst.to_str().unwrap()
        );
        let step = Step::Replace {
            dst: new_symlink.dst,
            new_src: new_symlink.src,
            old_src: old_symlink.src,
        };

        step.check_feasibility().unwrap();
        step.execute().unwrap();
        assert_eq!(
            fs_err::read_link(&dst).unwrap().as_path(),
            new_src.path()
        );
    }
}
