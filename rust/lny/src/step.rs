use std::collections::VecDeque;
use std::fs::remove_file;
use std::fs::rename;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::path::PathBuf;

use crate::blueprint::Symlink;

use itertools::Itertools as _;
use rand::RngExt as _;
use rootcause::Report;
use rootcause::Result;
use rootcause::bail;
use rootcause::prelude::ResultExt as _;
use rootcause::report;
use tap::Tap as _;
use tracing::debug;
use tracing::info;
use tracing::trace;

#[derive(Debug)]
pub struct StepQueue {
    steps: VecDeque<Step>,
}

impl StepQueue {
    #[tracing::instrument(name = "step_queue_new", skip_all)]
    pub fn new(
        new_generation: Vec<Symlink>,
        old_generation: Vec<Symlink>,
    ) -> Result<Self> {
        info!("Actualize blueprint");
        debug!("actualize blueprint into steps");
        trace!(
            new_symlinks = ?new_generation,
            old_symlinks = ?old_generation
        );

        let capacity = new_generation.len() + old_generation.len();
        let (mut new_blueprint_symlinks, mut old_blueprint_symlinks) =
            [new_generation, old_generation]
                .map(|symlinks| symlinks.into_iter().map(Some))
                .map(|iter| {
                    iter.collect_vec().tap(|symlinks| trace!(?symlinks))
                })
                .into();
        let mut planned_steps = Vec::with_capacity(capacity);

        // First resolve destinations that exist in both generations.
        for new_symlink in &mut new_blueprint_symlinks {
            let Some(new_symlink) = new_symlink.take() else {
                continue;
            };
            let mut found_old_symlink = None;

            for old_symlink in &mut old_blueprint_symlinks {
                if old_symlink
                    .as_ref()
                    .is_some_and(|old| old.same_dst(&new_symlink))
                {
                    found_old_symlink = old_symlink.take();
                    break;
                }
            }

            let step = match found_old_symlink {
                Some(old_symlink)
                    if old_symlink.same_src(&new_symlink) =>
                {
                    Step::Ensure {
                        symlink: new_symlink,
                    }
                }
                Some(old_symlink) => Step::Replace {
                    new_symlink,
                    old_symlink,
                },
                None => Step::Ensure {
                    symlink: new_symlink,
                },
            };
            trace!(?step);
            planned_steps.push(Some(step));
        }

        // A newly managed ancestor replaces all old managed descendants as
        // one topology transition. Keeping these as independent Create and
        // Remove steps would either reject the existing directory in the
        // feasibility pass or traverse the newly created symlink on retry.
        for planned_step in &mut planned_steps {
            let Some(Step::Ensure {
                symlink: collapse_symlink,
            }) = planned_step.as_ref()
            else {
                continue;
            };
            let collapsed_symlinks = old_blueprint_symlinks
                .iter_mut()
                .filter_map(|old_symlink| {
                    if old_symlink.as_ref().is_some_and(|old_symlink| {
                        collapse_symlink.dst_is_ancestor_of(old_symlink)
                    }) {
                        old_symlink.take()
                    } else {
                        None
                    }
                })
                .collect_vec();

            if collapsed_symlinks.is_empty() {
                continue;
            }
            let Some(Step::Ensure {
                symlink: collapsed_parent,
            }) = planned_step.take()
            else {
                bail!("[BUG] collapse source is not a create step");
            };
            *planned_step = Some(Step::Collapse {
                new_symlink: collapsed_parent,
                old_symlinks: collapsed_symlinks,
            });
        }

        // The inverse transition also has to be one step: remove the old
        // ancestor before creating descendants, otherwise creation follows
        // the old symlink and writes into its source directory.
        for old_symlink in &mut old_blueprint_symlinks {
            let Some(old_symlink_ref) = old_symlink.as_ref() else {
                continue;
            };
            let mut first_new_index = None;
            let mut expanded_symlinks = Vec::new();

            for (index, planned_step) in
                planned_steps.iter_mut().enumerate()
            {
                let should_expand =
                    planned_step.as_ref().is_some_and(|planned_step| {
                        let Step::Ensure {
                            symlink: expanded_symlink,
                        } = planned_step
                        else {
                            return false;
                        };
                        old_symlink_ref
                            .dst_is_ancestor_of(expanded_symlink)
                    });
                if !should_expand {
                    continue;
                }

                let Some(Step::Ensure {
                    symlink: expanded_symlink,
                }) = planned_step.take()
                else {
                    bail!("[BUG] expansion target is not a create step");
                };
                first_new_index.get_or_insert(index);
                expanded_symlinks.push(expanded_symlink);
            }

            let Some(first_new_index) = first_new_index else {
                continue;
            };
            let Some(old_symlink) = old_symlink.take() else {
                bail!("[BUG] expansion source was already consumed");
            };
            let Some(first_new_step) =
                planned_steps.get_mut(first_new_index)
            else {
                bail!("[BUG] expansion target index is out of bounds");
            };
            *first_new_step = Some(Step::Expand {
                new_symlinks: expanded_symlinks,
                old_symlink,
            });
        }

        // Remaining old destinations are unrelated removals.
        for old_symlink in &mut old_blueprint_symlinks {
            let Some(old_symlink) = old_symlink.take() else {
                continue;
            };
            let step = Step::Remove { old_symlink };
            trace!(?step);
            planned_steps.push(Some(step));
        }

        if !new_blueprint_symlinks
            .iter()
            .chain(old_blueprint_symlinks.iter())
            .all(Option::is_none)
        {
            bail!("[BUG] symlinks are not completely drained");
        }

        let steps = planned_steps.into_iter().flatten().collect();
        Ok(Self { steps })
    }

    pub fn check_feasibility(&self) -> Result<()> {
        for step in &self.steps {
            step.check_feasibility()?;
        }
        Ok(())
    }

    /// One-line summary of the planned steps, e.g. `ensure 2, remove 1`.
    /// Zero counts are omitted, so an empty plan is `nothing to do`.
    /// Counts describe the plan, not the outcome. An `Ensure` whose dst
    /// already points at src is counted although executing it is a no-op.
    #[must_use]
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

impl Iterator for StepQueue {
    type Item = Step;
    fn next(&mut self) -> Option<Self::Item> {
        self.steps.pop_front()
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
        new_symlink: Symlink,
        old_symlink: Symlink,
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
    pub fn check_feasibility(&self) -> Result<()> {
        self.real_execute(true)
    }

    #[inline]
    pub fn execute(self) -> Result<()> {
        self.real_execute(false)
    }

    #[tracing::instrument(name = "step_execute", skip(self))]
    fn real_execute(&self, dry: bool) -> Result<()> {
        trace!(?self);
        match self {
            Self::Ensure { symlink } => {
                Self::create_symlink(symlink, dry)?;
            }
            Self::Replace {
                new_symlink,
                old_symlink,
            } => Self::replace_symlink(new_symlink, old_symlink, dry)?,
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
    fn create_symlink(new_symlink: &Symlink, dry: bool) -> Result<()> {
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
        if !src.try_exists().unwrap_or(false) {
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
            Self::create_parent_dirs(parent)?;
        }

        debug!("ready to create the real symlink");
        symlink(src, dst).context_with(|| {
            format!(r#"Failed to create symlink "{}""#, dst.display())
        })?;

        Ok(())
    }

    #[tracing::instrument]
    #[inline]
    fn replace_symlink(
        new_symlink: &Symlink,
        old_symlink: &Symlink,
        dry: bool,
    ) -> Result<()> {
        let Symlink {
            src: new_src,
            dst: new_dst,
        } = new_symlink;
        let Symlink {
            src: old_src,
            dst: old_dst,
        } = old_symlink;

        if new_dst != old_dst {
            bail!("[BUG] new_dst not equals to old_dst");
        }

        // A prior run may have already swapped this link but died
        // before recording it. If dst already points to the new src
        // the replacement is done; the old-src check below would
        // misread it as a foreign link.
        if matches!(
            DstFact::check(new_src, new_dst)?,
            DstFact::SymlinkToSrc
        ) {
            debug!(
                "dst already points to the new src, nothing to replace"
            );
            return Ok(());
        }

        let dst = new_dst;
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

        if new_src == old_src {
            debug!("srcs are the same, nothing to replace");
            return Ok(());
        }

        // dst may not exist if the old blueprint was never applied or was
        // removed out of band. In that case replacement behaves like create.
        if let Some(parent) = dst.parent() {
            Self::create_parent_dirs(parent)?;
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
        symlink(new_src, &tmp_dst).context_with(|| {
            format!(
                r#"Failed to link to the temporary target "{}", \
                    the existing symlink is intact"#,
                tmp_dst.display(),
            )
        })?;
        let rename_ret = rename(&tmp_dst, dst).context_with(|| {
            format!(r#"Failed to replace symlink "{}""#, dst.display())
        });
        if let Err(rename_err) = rename_ret {
            debug!("error when renaming symlink, remove tmp file");
            if let Err(cleanup_err) = remove_file(&tmp_dst) {
                return Err(report!(cleanup_err)
                    .context(format!(
                        r#"Failed to remove intermediate symlink \
                            "{}", filesystem might be cooked. \
                            Original rename error: {rename_err}"#,
                        tmp_dst.display(),
                    ))
                    .into());
            }
            return Err(Report::from(rename_err));
        }
        Ok(())
    }

    fn remove_symlink(old_symlink: &Symlink, dry: bool) -> Result<()> {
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
        remove_file(dst).context_with(|| {
            format!(r#"Failed to remove symlink "{}""#, dst.display())
        })?;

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
    ) -> Result<()> {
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
                let metadata = new_symlink
                    .dst
                    .symlink_metadata()
                    .context_with(|| {
                        format!(
                            r#"Failed to inspect collapse destination "{}""#,
                            new_symlink.dst.display()
                        )
                    })?;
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
    ) -> Result<()> {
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
                let metadata = old_symlink
                    .dst
                    .symlink_metadata()
                    .context_with(|| {
                        format!(
                            r#"Failed to inspect expansion destination "{}""#,
                            old_symlink.dst.display()
                        )
                    })?;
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
    ) -> Result<bool> {
        let has_managed_descendant = old_symlinks
            .iter()
            .any(|old_symlink| old_symlink.dst.starts_with(path));
        if !has_managed_descendant {
            return Ok(false);
        }

        let entries = path.read_dir().context_with(|| {
            format!(r#"Failed to inspect directory "{}""#, path.display())
        })?;
        for entry in entries {
            let entry = entry.context_with(|| {
                format!(
                    r#"Failed to inspect an entry in directory "{}""#,
                    path.display()
                )
            })?;
            let entry_path = entry.path();
            if old_symlinks.iter().any(|old_symlink| {
                old_symlink.dst.as_ref() == entry_path.as_path()
            }) {
                continue;
            }

            let file_type = entry.file_type().context_with(|| {
                format!(r#"Failed to inspect "{}""#, entry_path.display())
            })?;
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

    #[inline]
    #[tracing::instrument]
    fn create_parent_dirs(path: &Path) -> Result<()> {
        debug!("attempt to create parent dirs");
        std::fs::create_dir_all(path).context_with(|| {
            format!(
                r#"Failed to create parent directories of "{}""#,
                path.display()
            )
        })?;
        Ok(())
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
    fn ensure_creatable_topology(dst: &Path) -> Result<()> {
        debug!("check topology of dst");
        let Some(parent) = dst.parent() else {
            bail!(r#"dst "{}" has no parent"#, dst.display());
        };
        for ancestor in parent.ancestors() {
            match ancestor.symlink_metadata() {
                Ok(md) if md.is_dir() || md.is_symlink() => return Ok(()),
                Ok(_) => bail!(
                    r#"Path component "{}" exists but is not a directory, \
                        cannot create symlink at "{}""#,
                    ancestor.display(),
                    dst.display(),
                ),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    // Do nothing, skip
                }
                Err(err) => {
                    return Err(report!(err)
                        .context(format!(
                            r#"Failed to stat ancestor "{}""#,
                            ancestor.display()
                        ))
                        .into());
                }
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
    fn remove_empty_parent_dirs(path: &Path) -> Result<()> {
        debug!("attempt to remove empty parent dirs");
        trace!(?path);
        for ancestor in path.ancestors() {
            trace!(?ancestor, "parent's ancestor");
            let metadata = match ancestor.symlink_metadata() {
                Ok(metadata) => metadata,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    continue;
                }
                Err(err) => {
                    return Err(report!(err)
                        .context(format!(
                            r#"Failed to read ancestor metadata for "{}""#,
                            ancestor.display()
                        ))
                        .into());
                }
            };
            let is_empty_dir = metadata.is_dir()
                && ancestor
                    .read_dir()
                    .context_with(|| {
                        format!(
                            r#"Failed to read ancestor directory "{}""#,
                            ancestor.display()
                        )
                    })?
                    .next()
                    .is_none();
            if !is_empty_dir {
                debug!("not empty, skip remaining ancestors");
                return Ok(());
            }

            debug!("ancestor dir is empty, remove it");
            std::fs::remove_dir(ancestor).context_with(|| {
                format!(
                    r#"Failed to remove empty ancestor directory "{}""#,
                    ancestor.display()
                )
            })?;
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
    pub fn check(src: &Path, dst: &Path) -> Result<Self> {
        debug!("check potential collision");
        match dst.symlink_metadata() {
            Ok(metadata) if metadata.is_symlink() => {
                debug!("dst is a symlink, do further checks");
                if dst.read_link()? == src {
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
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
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

    use std::fs::remove_file;
    use std::os::unix::fs::symlink;

    fn lexists(path: &Path) -> bool {
        path.symlink_metadata().is_ok()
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
            assert!(queue.is_ok_and(|it| it.steps.is_empty()));
        }
        // ensure
        {
            let sym = make_symlink!();
            let queue = StepQueue::new(vec![sym.clone()], vec![]);
            assert! {
                queue.is_ok_and( |mut it| {
                    it.steps.len() == 1
                    && it.steps.pop_back().unwrap()
                        == Step::Ensure { symlink: sym }
                } )
            };
        }
        // remove
        {
            let sym = make_symlink!();
            let queue = StepQueue::new(vec![], vec![sym.clone()]);
            assert! {
                queue.is_ok_and( |mut it| {
                    it.steps.len() == 1
                    && it.steps.pop_back().unwrap()
                        == Step::Remove { old_symlink: sym }
                } )
            };
        }
        // Replace
        {
            let new_symlink = make_symlink!("/src_new", "/dst");
            let old_symlink = make_symlink!("/src_old", "/dst");

            let queue = StepQueue::new(
                vec![new_symlink.clone()],
                vec![old_symlink.clone()],
            );
            assert! {
                queue.is_ok_and( |mut it| {
                    it.steps.len() == 1
                    && it.steps.pop_back().unwrap()
                        == Step::Replace { new_symlink, old_symlink }
                } )
            };
        }
        // unchanged declarations are still enforced
        {
            let new_symlink = make_symlink!("/src_x", "/dst");
            let old_symlink = make_symlink!("/src_x", "/dst");

            let queue = StepQueue::new(
                vec![new_symlink.clone()],
                vec![old_symlink],
            );
            assert! {
                queue.is_ok_and( |mut it| {
                    it.steps.len() == 1
                    && it.steps.pop_back().unwrap()
                        == Step::Ensure { symlink: new_symlink }
                } )
            };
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
            assert!(queue.is_ok());
            let queue = queue.unwrap();
            assert_eq!(queue.steps.len(), 4);
            assert! {
                queue.steps.into_iter()
                    .all( |it|
                        it == Step::Ensure {
                            symlink: unc_symlink.clone()
                        }
                        || it == Step::Ensure {
                            symlink: new_symlink.clone()
                        }
                        || it == Step::Remove {
                            old_symlink: del_symlink.clone()
                        }
                        || it == Step::Replace {
                            new_symlink: rep_symlink_new.clone(),
                            old_symlink: rep_symlink_old.clone()
                        } )
            };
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
        )
        .unwrap();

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
            let queue = StepQueue::new(vec![], vec![]).unwrap();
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
            )
            .unwrap();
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
            )
            .unwrap();
            assert_eq!(collapse_queue.plan_summary(), "collapse 1");

            let expand_queue = StepQueue::new(
                vec![make_symlink!("/src_child", "/anc/child")],
                vec![make_symlink!("/src_anc", "/anc")],
            )
            .unwrap();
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
                && dst.path().read_link().unwrap() == src.path()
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
            assert!(dir.symlink_metadata().unwrap().is_dir());
            assert_eq!(nested_dst.read_link().unwrap(), nested_src.path());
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
        assert!(!dst.try_exists().unwrap());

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
                std::fs::read_to_string(no_touch).unwrap(),
                no_touch_text
            );
        }
    }

    #[test]
    fn replace_symlink() {
        // erroneous data
        {
            let new_symlink = make_symlink!("/yjay", "/ann");
            let old_symlink = make_symlink!("/yjay", "/buffoon");
            let step = Step::Replace {
                new_symlink,
                old_symlink,
            };
            assert!({
                let ret = step.execute();
                ret.is_err()
                    && ret.err().unwrap().to_string().contains("BUG")
            });
        }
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
                new_symlink,
                old_symlink,
            };

            step.execute().unwrap();
            assert_eq!(dst.read_link().unwrap().as_path(), new_src.path());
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
                new_symlink,
                old_symlink,
            };

            let trdsrc = top.child("trd").tap(|it| it.touch().unwrap());
            symlink(&trdsrc, &dst).unwrap();

            assert!(step.execute().is_err());
            assert_eq!(dst.read_link().unwrap(), trdsrc.path());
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
                new_symlink,
                old_symlink,
            };

            step.execute().unwrap();
            assert!(dir.symlink_metadata().unwrap().is_dir());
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
                new_symlink,
                old_symlink,
            };

            step.execute().unwrap();
            assert!(lexists(dir.path()));
            assert!(dir.symlink_metadata().unwrap().is_dir());
            assert!(
                dst.is_symlink()
                    && dst.read_link().unwrap() == new_src.path()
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
            new_symlink,
            old_symlink,
        };

        step.check_feasibility().unwrap();
        step.execute().unwrap();
        assert_eq!(dst.read_link().unwrap().as_path(), new_src.path());
    }
}
