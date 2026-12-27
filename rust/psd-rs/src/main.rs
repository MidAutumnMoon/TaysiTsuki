//! psd: sync app profiles to tmpfs via overlayfs.
//!
//! The path model lives in `paths.rs`; crash recovery in `crash.rs`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;
use std::time::Instant;

use anyhow::Context as _;
use anyhow::bail;
use tracing::debug;
use tracing::error;
use tracing::info;
use tracing::warn;

mod apps;
mod checkpoint;
mod config;
mod crash;
mod exec;
mod flatpak;
mod overlay;
mod paths;
mod sync;

use apps::AppKind;
use apps::AppProfile;
use config::Config;
use strum::IntoEnumIterator as _;
use sync::State;

const APP_EXIT_TIMEOUT: Duration = Duration::from_secs(120);
const APP_EXIT_POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug)]
struct Cli {
    config: Option<PathBuf>,
    command: Command,
}

#[derive(Debug, Clone, Copy)]
enum Command {
    Startup,
    Resync,
    Unsync,
    Shutdown,
    Recover,
    Preview,
}

fn cli() -> ino_cli::Command<Cli> {
    let config = ino_cli::option::<PathBuf>("config", "CONFIG")
        .help(
            "Path to config.json. Required for sync commands; \
             ignored by `preview`",
        )
        .optional()
        .global();
    let command = ino_cli::subcommands([
        ino_cli::Command::new("startup")
            .about("Mount overlays and symlink profiles")
            .value(Command::Startup),
        ino_cli::Command::new("resync")
            .about("Rsync overlay view -> back-ovfs")
            .value(Command::Resync),
        ino_cli::Command::new("unsync")
            .about(
                "Persist the delta and tear down; refuses while the app is \
                 running",
            )
            .value(Command::Unsync),
        ino_cli::Command::new("shutdown")
            .about("Wait for terminating apps, then persist and tear down")
            .value(Command::Shutdown),
        ino_cli::Command::new("recover")
            .about("Detect and normalize ungraceful state")
            .value(Command::Recover),
        ino_cli::Command::new("preview")
            .about(
                "Show what would be / is being managed. Scans all supported \
                 apps; does not require config",
            )
            .value(Command::Preview),
    ]);
    ino_cli::Command::new("psd")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Sync app profiles to tmpfs via overlayfs")
        .completion_command()
        .parser(ino_cli::fields!(Cli {
            config: config,
            command: command,
        }))
}

fn main() -> ExitCode {
    let _log_guard = ino_tracing::init_tracing_subscriber();
    let options = match cli().parse_process() {
        Ok(options) => options,
        Err(early_exit) => return early_exit.emit(),
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Alternate Display includes anyhow's context chain without the
            // debug backtrace, which is noise for normal operational errors.
            error!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Cli) -> anyhow::Result<()> {
    let state = State::new()?;
    let Cli { config, command } = options;
    let config = config.as_deref();
    match command {
        Command::Preview => {
            let found = discover(&state, AppKind::iter())?;
            for (kind, err) in &found.failures {
                warn!(app = kind.as_ref(), error = %format_args!("{err:#}"), "discovery failed");
            }
            validate_profiles(&state, &found.profiles)?;
            cmd_preview(&state, &found.profiles)
        }
        Command::Startup => run_sync(&state, config, cmd_startup),
        Command::Resync => run_sync(&state, config, cmd_resync),
        Command::Unsync => run_sync(&state, config, cmd_unsync),
        Command::Shutdown => run_sync(&state, config, cmd_shutdown),
        Command::Recover => run_sync(&state, config, cmd_recover),
    }
}

fn run_sync(
    state: &State,
    config: Option<&std::path::Path>,
    command: impl FnOnce(&State, &[AppProfile]) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let _lock = state.acquire_lock()?;
    let profiles = load_profiles(config, state)?;
    validate_profiles(state, &profiles)?;
    command(state, &profiles)
}

fn load_config(path: Option<&std::path::Path>) -> anyhow::Result<Config> {
    let resolved = match path {
        Some(path) => path.to_owned(),
        None => Config::default_path()?,
    };
    Config::load(&resolved).with_context(|| {
        format!("loading config from {}", resolved.display())
    })
}

fn load_profiles(
    config: Option<&std::path::Path>,
    state: &State,
) -> anyhow::Result<Vec<AppProfile>> {
    let cfg = load_config(config)?;
    let discovered = discover(state, cfg.apps.iter().copied())?;
    // Report broken installs but carry on with what was found.
    for (kind, err) in &discovered.failures {
        error!(app = kind.as_ref(), error = %format_args!("{err:#}"), "discovery failed");
    }
    Ok(discovered.profiles)
}

/// Discovery results: profiles found plus per-app failures. One
/// broken app never aborts the scan; callers decide how failures are
/// reported.
#[derive(Debug)]
struct Discovered {
    profiles: Vec<AppProfile>,
    failures: Vec<(AppKind, anyhow::Error)>,
}

fn discover(
    state: &State,
    kinds: impl Iterator<Item = AppKind>,
) -> anyhow::Result<Discovered> {
    let home = std::env::home_dir()
        .context("could not determine home directory")?;
    let mut out = Discovered {
        profiles: Vec::new(),
        failures: Vec::new(),
    };
    for kind in kinds {
        match AppProfile::discover(kind, &state.user, &home) {
            Ok(found) => out.profiles.extend(found),
            Err(err) => out.failures.push((kind, err)),
        }
    }
    Ok(out)
}

fn validate_profiles(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    let mut remaining = profiles;
    while let Some((profile, rest)) = remaining.split_first() {
        if !profile.path.is_absolute() {
            bail!(
                "profile path must be absolute: {}",
                profile.path.display()
            );
        }
        let paths = state.paths_for(profile);
        for path in [&paths.backup, &paths.upper, &paths.work] {
            validate_overlay_option_path(path)?;
        }
        for other in rest {
            if profile.path == other.path {
                bail!(
                    "profile {} was discovered more than once",
                    profile.path.display()
                );
            }
            if profile.path.starts_with(&other.path)
                || other.path.starts_with(&profile.path)
            {
                bail!(
                    "nested profiles are unsafe to manage together: {} and {}",
                    profile.path.display(),
                    other.path.display()
                );
            }
            let other_paths = state.paths_for(other);
            if paths.tmp == other_paths.tmp {
                bail!(
                    "profiles {} and {} map to the same volatile path {}; \
                     rename one profile",
                    profile.path.display(),
                    other.path.display(),
                    paths.tmp.display()
                );
            }
        }
        remaining = rest;
    }
    Ok(())
}

fn validate_overlay_option_path(
    path: &std::path::Path,
) -> anyhow::Result<()> {
    let value = path.to_str().with_context(|| {
        format!(
            "overlay path is not valid UTF-8 and cannot be encoded safely: {}",
            path.display()
        )
    })?;
    if value
        .bytes()
        .any(|byte| matches!(byte, b',' | b':' | b'\\'))
    {
        bail!(
            "overlay path contains `,`, `:`, or `\\`, which fuse-overlayfs \
             treats as option syntax: {}",
            path.display()
        );
    }
    Ok(())
}

/// Run `op` on every profile, log each failure, then return one aggregate
/// error. Successful mount operations remain independently supervised and
/// healthy while the failed profile is repaired on a later run.
fn run_per_profile<O>(
    what: &'static str,
    state: &State,
    profiles: &[AppProfile],
    op: impl Fn(&State, &AppProfile) -> anyhow::Result<O>,
) -> anyhow::Result<Vec<O>> {
    let mut outcomes = Vec::with_capacity(profiles.len());
    let mut failed = Vec::new();
    for profile in profiles {
        match op(state, profile) {
            Ok(outcome) => outcomes.push(outcome),
            Err(err) => {
                error!(
                    op = what,
                    app = %profile.kind.as_ref(),
                    dir = %profile.path.display(),
                    error = %format_args!("{err:#}"),
                    "profile operation failed"
                );
                failed.push(profile.path.display().to_string());
            }
        }
    }
    if failed.is_empty() {
        Ok(outcomes)
    } else {
        bail!("{what} failed for: {}", failed.join(", "))
    }
}

fn cmd_startup(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    if profiles.is_empty() {
        bail!("no app profiles found; nothing to manage");
    }
    overlay::check_dependencies()?;

    // Grant flatpak sandboxes tmpfs access before mounting
    // (idempotent).
    for kind in profiles.iter().map(|profile| profile.kind) {
        if let Some(app_id) = kind.flatpak_id()
            && let Err(err) =
                flatpak::ensure_psd_access(app_id, &state.volatile_root)
        {
            return Err(err).with_context(|| {
                format!("granting flatpak access for {app_id}")
            });
        }
    }

    run_per_profile("startup", state, profiles, |state, profile| {
        let paths = state.paths_for(profile);
        match crash::recover(&paths)? {
            crash::RecoverOutcome::Live
            | crash::RecoverOutcome::Reattached
            | crash::RecoverOutcome::Reconnected => {
                debug!(
                    app = %profile.kind.as_ref(),
                    dir = %paths.dir.display(),
                    "profile overlay is live; skipping startup"
                );
                return Ok(());
            }
            crash::RecoverOutcome::Absent => {
                warn!(
                    app = %profile.kind.as_ref(),
                    dir = %paths.dir.display(),
                    "no durable profile found; skipping startup"
                );
                return Ok(());
            }
            crash::RecoverOutcome::Already
            | crash::RecoverOutcome::Recovered => {}
        }
        // Mounting under a running app would corrupt its state.
        if sync::app_running(profile.kind, &state.user)? {
            bail!(
                "{} is running (user={}); refusing to mount -- stop the \
                 app first",
                profile.kind.process_name(),
                state.user
            );
        }
        sync::startup(state, profile)
    })?;

    info!("startup complete");
    Ok(())
}

fn cmd_resync(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    let outcomes =
        run_per_profile("resync", state, profiles, |state, profile| {
            reconnect_if_disconnected(state, profile)?;
            sync::resync(state, profile)
        })?;
    let source_changed = outcomes
        .iter()
        .filter(|outcome| {
            matches!(outcome, sync::ResyncOutcome::SourceChanged)
        })
        .count();
    if source_changed > 0 {
        bail!(
            "{source_changed} profile checkpoint(s) were not advanced because \
             their source changed; previous committed checkpoints remain safe"
        );
    }
    Ok(())
}

fn cmd_unsync(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    run_per_profile("unsync", state, profiles, |state, profile| {
        reconnect_if_disconnected(state, profile)?;
        sync::unsync(state, profile)
    })?;
    info!("unsync complete");
    Ok(())
}

fn cmd_shutdown(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    run_per_profile("shutdown", state, profiles, |state, profile| {
        reconnect_if_disconnected(state, profile)?;
        if !sync::overlay_live(&state.paths_for(profile))? {
            return Ok(sync::UnsyncOutcome::Skipped);
        }
        wait_for_app_exit(state, profile)?;
        sync::unsync(state, profile)
    })?;
    info!("shutdown sync complete");
    Ok(())
}

fn wait_for_app_exit(
    state: &State,
    profile: &AppProfile,
) -> anyhow::Result<()> {
    wait_for_app_exit_with(
        profile,
        APP_EXIT_TIMEOUT,
        APP_EXIT_POLL_INTERVAL,
        || sync::app_running(profile.kind, &state.user),
    )
}

fn wait_for_app_exit_with(
    profile: &AppProfile,
    timeout: Duration,
    poll_interval: Duration,
    mut app_running: impl FnMut() -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    if !app_running()? {
        return Ok(());
    }

    info!(
        app = %profile.kind.as_ref(),
        process = profile.kind.process_name(),
        "waiting for app to exit before shutdown persistence"
    );
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        sleep(poll_interval);
        if !app_running()? {
            info!(
                app = %profile.kind.as_ref(),
                "app exited; continuing shutdown persistence"
            );
            return Ok(());
        }
    }
    bail!(
        "{} is still running after {}s; refusing shutdown teardown",
        profile.kind.process_name(),
        timeout.as_secs()
    )
}

fn reconnect_if_disconnected(
    state: &State,
    profile: &AppProfile,
) -> anyhow::Result<()> {
    let paths = state.paths_for(profile);
    if paths.session_state()? == paths::SessionState::DisconnectedMount {
        let outcome = crash::recover(&paths)?;
        if outcome != crash::RecoverOutcome::Reconnected {
            bail!(
                "expected disconnected profile {} to reconnect, got \
                 {outcome:?}",
                profile.path.display()
            );
        }
    }
    Ok(())
}

fn cmd_recover(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    run_per_profile("recover", state, profiles, |state, profile| {
        let paths = state.paths_for(profile);
        let outcome = crash::recover(&paths)?;
        info!(
            dir = %paths.dir.display(),
            ?outcome,
            "recover done"
        );
        Ok(())
    })?;
    Ok(())
}

fn cmd_preview(
    state: &State,
    profiles: &[AppProfile],
) -> anyhow::Result<()> {
    let mut live = 0;
    let mut states = Vec::with_capacity(profiles.len());
    for profile in profiles {
        let paths = state.paths_for(profile);
        let session = paths.session_state().with_context(|| {
            format!(
                "inspect {} profile at {}",
                profile.kind.as_ref(),
                profile.path.display()
            )
        })?;
        let committed_at =
            checkpoint::committed_at(&paths).with_context(|| {
                format!(
                    "inspect checkpoint for {}",
                    profile.path.display()
                )
            })?;
        if session == paths::SessionState::Live {
            live += 1;
        }
        states.push((profile, paths, session, committed_at));
    }

    println!("psd");
    println!("  profiles: {live}/{} live", profiles.len());
    println!("  volatile root: {}", state.volatile_root.display());
    println!("  profiles:");
    for (profile, paths, session, committed_at) in states {
        println!("    - app:        {}", profile.kind.as_ref());
        println!("      state:      {session}");
        println!(
            "      checkpoint: {}",
            format_checkpoint_age(committed_at)
        );
        println!("      dir:        {}", paths.dir.display());
        println!("      backup:     {}", paths.backup.display());
        println!("      tmp:        {}", paths.tmp.display());
        // UPPER is the session's RAM cost; it only exists while live.
        if session == paths::SessionState::Live
            && let Ok(delta) = dir_size_human(&paths.upper)
        {
            println!("      delta:      {delta}");
        }
    }
    Ok(())
}

#[expect(
    clippy::integer_division,
    reason = "whole minutes/hours/days; truncation is intended"
)]
fn format_checkpoint_age(
    modified: Option<std::time::SystemTime>,
) -> String {
    let Some(modified) = modified else {
        return "none".to_owned();
    };
    let Ok(age) = std::time::SystemTime::now().duration_since(modified)
    else {
        return "in the future (clock changed)".to_owned();
    };
    let seconds = age.as_secs();
    match seconds {
        0..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86_399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

fn dir_size_human(path: &std::path::Path) -> anyhow::Result<String> {
    let out = std::process::Command::new("du")
        .args(["-sh", "--"])
        .arg(path)
        .output()
        .context("spawning du")?;
    // du returns non-zero for broken symlinks inside the tree but still
    // prints the size -- parse stdout regardless of exit code.
    let line = String::from_utf8_lossy(&out.stdout);
    Ok(line.split_whitespace().next().unwrap_or("?").to_owned())
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    use super::*;

    #[test]
    fn overlay_option_paths_reject_fuse_delimiters() {
        validate_overlay_option_path(std::path::Path::new(
            "/home/user/profile",
        ))
        .unwrap();
        for path in [
            "/home/user/pro,file",
            "/home/user/pro:file",
            "/home/user/pro\\file",
        ] {
            assert!(
                validate_overlay_option_path(std::path::Path::new(path))
                    .is_err()
            );
        }
    }

    #[test]
    fn overlay_option_paths_reject_non_utf8() {
        let path = std::path::PathBuf::from(OsString::from_vec(vec![
            b'/', b't', b'm', b'p', b'/', 0xff,
        ]));
        assert!(validate_overlay_option_path(&path).is_err());
    }

    fn profile(path: std::path::PathBuf, suffix: &str) -> AppProfile {
        AppProfile {
            kind: AppKind::Firefox,
            user: "user".to_owned(),
            path,
            suffix: suffix.to_owned(),
        }
    }

    #[test]
    fn shutdown_waits_until_the_app_exits() {
        let profile =
            profile(std::path::PathBuf::from("/tmp/profile"), "profile");
        let mut observations = [true, false].into_iter();

        wait_for_app_exit_with(
            &profile,
            Duration::from_secs(1),
            Duration::ZERO,
            || Ok(observations.next().unwrap_or(false)),
        )
        .unwrap();

        assert!(observations.next().is_none());
    }

    #[test]
    fn shutdown_wait_refuses_an_app_that_does_not_exit() {
        let profile =
            profile(std::path::PathBuf::from("/tmp/profile"), "profile");

        let error = wait_for_app_exit_with(
            &profile,
            Duration::ZERO,
            Duration::ZERO,
            || Ok(true),
        )
        .unwrap_err();

        assert!(error.to_string().contains("still running after 0s"));
    }

    #[test]
    fn profile_validation_rejects_conflicting_layouts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let state = State {
            volatile_root: root.join("runtime"),
            user: "user".to_owned(),
        };
        let duplicate = root.join("duplicate");
        let nested_parent = root.join("nested");

        for (profiles, expected) in [
            (
                vec![
                    profile(duplicate.clone(), "duplicate"),
                    profile(duplicate, "duplicate"),
                ],
                "discovered more than once",
            ),
            (
                vec![
                    profile(nested_parent.clone(), "nested"),
                    profile(nested_parent.join("child"), "child"),
                ],
                "nested profiles",
            ),
            (
                vec![
                    profile(root.join("one/shared"), "shared"),
                    profile(root.join("two/shared"), "shared"),
                ],
                "same volatile path",
            ),
        ] {
            let error = validate_profiles(&state, &profiles).unwrap_err();
            assert!(
                error.to_string().contains(expected),
                "expected {expected:?}, got {error:#}"
            );
        }
    }
}
