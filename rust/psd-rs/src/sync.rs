//! Profile mount lifecycle: startup and explicit unsync.
//!
//! Checkpoint construction and publication live in `checkpoint.rs`.
//!
//! ```text
//! Active session:
//!   DIR  --symlink--> TMP (overlay mount)
//!   BACKUP           = frozen lowerdir (read-only while mounted)
//!   UPPER (tmpfs)    = overlay writes (the delta)
//!   BACK_OVFS (disk) = last atomically committed checkpoint
//! ```
//!
//! Invariants:
//!
//! - Commands converge: a profile already in the target state is a success.
//! - Each FUSE daemon is owned by an independent transient user service.
//! - Never write a lowerdir (`BACKUP`) while its overlay is mounted.
//! - Never tear down while a known app process is running.
//! - Unsync promotes a committed `BACK_OVFS` to `DIR` with an atomic rename.
//! - Unmount before unlinking `DIR`, and verify the mount postcondition before
//!   advancing to the next transition.
//!
//! TODO: track dirty upperdirs so clean profiles skip checkpoint scans.

use fs_err::File;
use fs_err::os::unix::fs::symlink;
use fs_err::remove_dir_all;
use std::env;
use std::fs::Metadata;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context as _;
use anyhow::bail;
use tracing::debug;
use tracing::info;
use tracing::warn;

use crate::apps::AppKind;
use crate::apps::AppProfile;
use crate::apps::ProcessMatch;
use crate::checkpoint;
use crate::exec;
use crate::overlay;
use crate::paths::ProfilePaths;
use crate::paths::SessionState;
use crate::paths::append_suffix;

/// Runtime state shared across operations. Cheap to clone.
#[derive(Debug, Clone)]
pub struct State {
    pub volatile_root: PathBuf,
    pub user: String,
}

impl State {
    pub fn new() -> anyhow::Result<Self> {
        let user = env::var("USER")
            .context("USER is not set; refusing to run")?;
        let runtime_dir = PathBuf::from(
            env::var("XDG_RUNTIME_DIR")
                .context("XDG_RUNTIME_DIR is not set; refusing to run")?,
        );
        if !runtime_dir.is_absolute() {
            bail!(
                "XDG_RUNTIME_DIR must be absolute, got {}",
                runtime_dir.display()
            );
        }
        Ok(Self {
            volatile_root: runtime_dir.join("psd"),
            user,
        })
    }

    /// Serialize every mutating command for this user session.
    pub fn acquire_lock(&self) -> anyhow::Result<File> {
        use fs_err::OpenOptions;

        fs_err::create_dir_all(&self.volatile_root)?;
        let lock_path = self.volatile_root.join(".lock");
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        lock.lock()?;
        Ok(lock)
    }

    pub fn paths_for(&self, profile: &AppProfile) -> ProfilePaths {
        ProfilePaths::new(profile, &self.volatile_root)
    }
}

/// True if the app's process is running for `user`.
pub fn app_running(kind: AppKind, user: &str) -> anyhow::Result<bool> {
    let mut command = Command::new("pgrep");
    command.arg("-u").arg(user);
    match kind.process_match() {
        ProcessMatch::Name(name) => {
            command.args(["-x", name]);
        }
        ProcessMatch::CommandLine(pattern) => {
            command.args(["-f", "-x", pattern]);
        }
    }
    let output = exec::output(&mut command)?;
    // 0 = match, 1 = no match; other codes mean pgrep itself failed
    // and must not look like "not running".
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        code => bail!(
            "pgrep failed (exit {}): {}",
            code.unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).trim(),
        ),
    }
}

/// True only when the managed symlink and actual overlay mount are live.
pub fn overlay_live(paths: &ProfilePaths) -> anyhow::Result<bool> {
    match paths.session_state()? {
        SessionState::Live => Ok(true),
        SessionState::PlainDirectory | SessionState::Missing => Ok(false),
        SessionState::StaleSymlink => {
            warn!(
                dir = %paths.dir.display(),
                tmp = %paths.tmp.display(),
                "managed symlink outlived its overlay; startup recovery required"
            );
            Ok(false)
        }
        SessionState::OrphanMount => {
            bail!(
                "{} is mounted without {}; run `psd recover` before syncing",
                paths.tmp.display(),
                paths.dir.display()
            );
        }
        SessionState::DisconnectedMount => {
            bail!(
                "overlay for {} is disconnected because its fuse-overlayfs \
                 daemon exited; run `psd startup` to reconnect it",
                paths.dir.display()
            );
        }
    }
}

/// Startup: mount the overlay and symlink DIR -> TMP.
///
/// Precondition: the caller serialized commands, skipped live profiles, and
/// ran `crash::recover`; `DIR` must be a plain directory here.
pub fn startup(state: &State, profile: &AppProfile) -> anyhow::Result<()> {
    let paths = state.paths_for(profile);

    if paths.dir.is_symlink() || !paths.dir.is_dir() {
        bail!(
            "{} is not a plain directory; expected `recover` to have \
             normalized it first",
            paths.dir.display()
        );
    }
    // A checkpoint marker may remain in a plain profile only if a previous
    // promotion was interrupted after its atomic rename.
    checkpoint::remove_marker(&paths.dir)
        .context("remove checkpoint marker from plain profile")?;

    // Tmpfs dirs inherit DIR's mode.
    for directory in [&paths.tmp, &paths.upper, &paths.work] {
        if !directory.exists() {
            fs_err::create_dir_all(directory)?;
            copy_mode(&paths.dir, directory)?;
        }
    }

    if let Some(metadata) = metadata_if_exists(&paths.backup)? {
        if !metadata.is_dir() {
            bail!(
                "{} is not a plain backup directory",
                paths.backup.display()
            );
        }
        // Stale backup from a failed startup: rotate aside, never clobber.
        let aside = next_stale_backup(&paths.backup)?;
        warn!(
            backup = %paths.backup.display(),
            aside = %aside.display(),
            "stale BACKUP exists; moving aside (prior startup failed?)"
        );
        fs_err::rename(&paths.backup, &aside)?;
    }
    // DIR becomes the frozen lowerdir (atomic same-dir rename).
    fs_err::rename(&paths.dir, &paths.backup)?;

    if let Err(error) = overlay::mount(
        &paths.backup,
        &paths.upper,
        &paths.work,
        &paths.tmp,
    ) {
        return Err(rollback_failed_startup(&paths, error));
    }

    // The app sees the overlay through this symlink.
    if let Err(error) = symlink(&paths.tmp, &paths.dir) {
        return Err(rollback_failed_startup(&paths, error.into()));
    }

    info!(app = %profile.kind.as_ref(), dir = %paths.dir.display(), "startup ok");
    Ok(())
}

fn rollback_failed_startup(
    paths: &ProfilePaths,
    error: anyhow::Error,
) -> anyhow::Error {
    match rollback_startup(paths) {
        Ok(()) => error,
        Err(rollback_error) => error.context(format!(
            "startup rollback also failed: {rollback_error:#}"
        )),
    }
}

fn rollback_startup(paths: &ProfilePaths) -> anyhow::Result<()> {
    if matches!(
        overlay::mount_state(&paths.tmp)?,
        overlay::MountState::Mounted | overlay::MountState::Disconnected
    ) {
        overlay::unmount(&paths.tmp)?;
    }
    rollback_detached_startup(paths)
}

fn rollback_detached_startup(paths: &ProfilePaths) -> anyhow::Result<()> {
    match fs_err::symlink_metadata(&paths.dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error.into());
        }
        Ok(_) => {
            bail!(
                "{} appeared during startup; refusing to replace it while \
                 rolling back",
                paths.dir.display()
            );
        }
    }
    fs_err::rename(&paths.backup, &paths.dir)?;

    for directory in [&paths.tmp, &paths.upper, &paths.work] {
        match remove_dir_all(directory) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error.into());
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResyncOutcome {
    Committed,
    SourceChanged,
    Skipped,
}

/// Resync: refresh `BACK_OVFS` from the overlay view. Safe while
/// mounted -- the target sits outside the overlay. Non-live profiles
/// are skipped.
pub fn resync(
    state: &State,
    profile: &AppProfile,
) -> anyhow::Result<ResyncOutcome> {
    let paths = state.paths_for(profile);
    if !overlay_live(&paths)? {
        debug!(dir = %paths.dir.display(), "not live; skipping resync");
        return Ok(ResyncOutcome::Skipped);
    }
    match checkpoint::run(&paths)? {
        checkpoint::Outcome::Committed => {
            info!(app = %profile.kind.as_ref(), "resync ok");
            Ok(ResyncOutcome::Committed)
        }
        checkpoint::Outcome::SourceChanged => {
            warn!(
                app = %profile.kind.as_ref(),
                dir = %paths.dir.display(),
                "profile changed during resync; previous checkpoint remains \
                 committed"
            );
            Ok(ResyncOutcome::SourceChanged)
        }
    }
}

/// Per-profile result of [`unsync`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsyncOutcome {
    /// Torn down; the profile is back on disk as a plain directory.
    TornDown,
    /// Not live; nothing to do.
    Skipped,
}

/// Unsync: explicitly checkpoint and tear down one profile. The caller must
/// close the application first. Non-live profiles are a no-op.
pub fn unsync(
    state: &State,
    profile: &AppProfile,
) -> anyhow::Result<UnsyncOutcome> {
    let paths = state.paths_for(profile);
    if !overlay_live(&paths)? {
        debug!(dir = %paths.dir.display(), "not live; unsync is a no-op");
        return Ok(UnsyncOutcome::Skipped);
    }

    // Migration: old versions left a `.flagged` marker in the overlay;
    // don't let it reach the real profile.
    let flagged = paths.dir.join(".flagged");
    if let Err(error) = fs_err::remove_file(&flagged)
        && error.kind() != ErrorKind::NotFound
    {
        warn!(
            marker = %flagged.display(),
            error = %format_args!("{error:#}"),
            "could not remove legacy .flagged marker"
        );
    }

    // Persist first -- safe under a running app -- so the staging copy
    // is fresh no matter what follows.
    let mut sync_outcome = checkpoint::run(&paths)?;
    if sync_outcome == checkpoint::Outcome::SourceChanged {
        if app_running(profile.kind, &state.user)? {
            bail!(
                "{} changed files during checkpoint and is still running; \
                 close it before `psd unsync`",
                profile.kind.process_name()
            );
        }
        warn!(
            app = %profile.kind.as_ref(),
            "source changed after the app exited; retrying checkpoint"
        );
        sync_outcome = checkpoint::run(&paths)?;
        if sync_outcome == checkpoint::Outcome::SourceChanged {
            bail!(
                "{} kept changing during persistence; refusing to unmount",
                paths.dir.display()
            );
        }
    }

    // Final guard against an app launch after the caller established
    // quiescence.
    if app_running(profile.kind, &state.user)? {
        bail!(
            "{} is running; close it before `psd unsync`",
            profile.kind.process_name()
        );
    }

    // The committed mirror is durable before the destructive transition.
    fsync_dir(&paths.back_ovfs)?;

    // Unmount first: EBUSY then bails while the session is still intact.
    overlay::unmount(&paths.tmp)?;
    promote_unmounted_checkpoint(&paths)?;

    info!(app = %profile.kind.as_ref(), "unsync ok");
    Ok(UnsyncOutcome::TornDown)
}

fn promote_unmounted_checkpoint(
    paths: &ProfilePaths,
) -> anyhow::Result<()> {
    fs_err::remove_file(&paths.dir)?;
    // Best-effort: durable state is in BACK_OVFS, and tmpfs dies on reboot.
    for directory in [&paths.tmp, &paths.upper, &paths.work] {
        if let Err(error) = remove_dir_all(directory) {
            debug!(
                dir = %directory.display(),
                error = %format_args!("{error:#}"),
                "cleanup of runtime directory failed"
            );
        }
    }

    // The mirror replaces DIR wholesale -- atomic, no merge pass.
    fs_err::rename(&paths.back_ovfs, &paths.dir)?;
    fsync_parent(&paths.dir)?;
    if let Err(error) = checkpoint::remove_marker(&paths.dir) {
        warn!(
            marker = %paths.dir.join(checkpoint::MARKER_NAME).display(),
            error = %format_args!("{error:#}"),
            "plain profile restored but checkpoint marker could not be removed"
        );
    }
    if let Err(error) = checkpoint::remove_legacy_marker(paths) {
        warn!(
            marker = %paths.legacy_back_ovfs_committed.display(),
            error = %format_args!("{error:#}"),
            "plain profile restored but legacy marker could not be removed"
        );
    }
    if let Err(error) = checkpoint::discard_staging(paths) {
        warn!(
            staging = %paths.back_ovfs_stage.display(),
            error = %format_args!("{error:#}"),
            "plain profile restored but stale staging could not be removed"
        );
    }
    // Superseded. Removal failure is non-fatal: the next startup rotates a
    // stale BACKUP aside.
    if paths.backup.exists()
        && let Err(error) = fs_err::remove_dir_all(&paths.backup)
    {
        warn!(
            dir = %paths.backup.display(),
            error = %format_args!("{error:#}"),
            "failed to remove superseded backup"
        );
    }
    Ok(())
}

/// Copy permission bits from `src` to `dst`.
fn copy_mode(src: &Path, dst: &Path) -> anyhow::Result<()> {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;
    let mode = fs_err::metadata(src)?.permissions().mode();
    fs_err::set_permissions(dst, Permissions::from_mode(mode))?;
    Ok(())
}

fn fsync_parent(path: &Path) -> anyhow::Result<()> {
    let parent = path.parent().with_context(|| {
        format!("{} has no parent directory", path.display())
    })?;
    fsync_dir(parent)
}

fn next_stale_backup(backup: &Path) -> anyhow::Result<PathBuf> {
    for index in 0..1024 {
        let suffix = if index == 0 {
            "-stale".to_owned()
        } else {
            format!("-stale-{index}")
        };
        let candidate = append_suffix(backup, &suffix);
        if metadata_if_exists(&candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    bail!(
        "too many stale backups beside {}; clean them up manually",
        backup.display()
    )
}

fn metadata_if_exists(path: &Path) -> anyhow::Result<Option<Metadata>> {
    match fs_err::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn fsync_dir(dir_path: &Path) -> anyhow::Result<()> {
    let file = File::open(dir_path)?;
    match file.sync_all() {
        Ok(()) => Ok(()),
        // Some filesystems reject fsync on directories.
        Err(error) if error.kind() == ErrorKind::InvalidInput => {
            warn!(
                dir = %dir_path.display(),
                "filesystem does not support syncing directories"
            );
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use fs_err::create_dir_all;
    use fs_err::os::unix::fs::symlink;
    use fs_err::read;
    use fs_err::write;

    use super::*;

    use tempfile::tempdir;

    use crate::apps::AppKind;

    fn make_paths(root: &Path) -> ProfilePaths {
        let profile = AppProfile {
            kind: AppKind::Firefox,
            user: "user".to_owned(),
            path: root.join("profile"),
            suffix: "profile".to_owned(),
        };
        ProfilePaths::new(&profile, root)
    }

    #[test]
    fn stale_backup_rotation_never_clobbers_an_existing_generation() {
        let temp = tempdir().unwrap();
        let backup = temp.path().join("profile-backup");
        create_dir_all(append_suffix(&backup, "-stale")).unwrap();
        create_dir_all(append_suffix(&backup, "-stale-1")).unwrap();

        assert_eq!(
            next_stale_backup(&backup).unwrap(),
            append_suffix(&backup, "-stale-2")
        );
    }

    #[test]
    fn detached_startup_rollback_restores_profile_and_cleans_runtime() {
        let temp = tempdir().unwrap();
        let paths = make_paths(temp.path());
        create_dir_all(&paths.backup).unwrap();
        write(paths.backup.join("data"), b"saved").unwrap();
        for directory in [&paths.tmp, &paths.upper, &paths.work] {
            create_dir_all(directory).unwrap();
            write(directory.join("artifact"), b"temporary").unwrap();
        }

        rollback_detached_startup(&paths).unwrap();

        assert_eq!(read(paths.dir.join("data")).unwrap(), b"saved");
        assert!(!paths.backup.exists());
        assert!(!paths.tmp.exists());
        assert!(!paths.upper.exists());
        assert!(!paths.work.exists());
    }

    #[test]
    fn detached_startup_rollback_never_replaces_an_appeared_profile() {
        let temp = tempdir().unwrap();
        let paths = make_paths(temp.path());
        create_dir_all(&paths.backup).unwrap();
        create_dir_all(&paths.dir).unwrap();

        let error = rollback_detached_startup(&paths).unwrap_err();

        assert!(error.to_string().contains("appeared during startup"));
        assert!(paths.backup.is_dir());
        assert!(paths.dir.is_dir());
    }

    #[test]
    fn unmounted_checkpoint_promotion_restores_a_plain_clean_profile() {
        let temp = tempdir().unwrap();
        let paths = make_paths(temp.path());
        create_dir_all(&paths.backup).unwrap();
        write(paths.backup.join("data"), b"old").unwrap();
        create_dir_all(&paths.back_ovfs).unwrap();
        write(paths.back_ovfs.join("data"), b"new").unwrap();
        write(paths.back_ovfs.join(checkpoint::MARKER_NAME), b"format 1")
            .unwrap();
        create_dir_all(&paths.back_ovfs_stage).unwrap();
        write(&paths.legacy_back_ovfs_committed, b"legacy").unwrap();
        for directory in [&paths.tmp, &paths.upper, &paths.work] {
            create_dir_all(directory).unwrap();
        }
        symlink(&paths.tmp, &paths.dir).unwrap();

        promote_unmounted_checkpoint(&paths).unwrap();

        assert_eq!(read(paths.dir.join("data")).unwrap(), b"new");
        assert!(paths.dir.is_dir());
        assert!(!paths.dir.is_symlink());
        assert!(!paths.dir.join(checkpoint::MARKER_NAME).exists());
        assert!(!paths.backup.exists());
        assert!(!paths.back_ovfs_stage.exists());
        assert!(!paths.legacy_back_ovfs_committed.exists());
        assert!(!paths.tmp.exists());
        assert!(!paths.upper.exists());
        assert!(!paths.work.exists());
    }
}
