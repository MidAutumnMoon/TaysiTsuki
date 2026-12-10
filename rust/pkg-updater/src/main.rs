use std::env;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use gix_discover::repository;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::debug;

use crate::cachyos::Args as CachyosArgs;
use crate::firefox::Args as FirefoxArgs;

mod cachyos;
mod checksum;
mod curl;
mod firefox;
mod package;

const STALE_EXIT_CODE: u8 = 3;

/// Maintain `TaysiTsuki` packages.
#[derive(clap::Parser)]
#[expect(
    clippy::doc_markdown,
    reason = "Clap renders these comments as plain text"
)]
enum App {
    /// Update upstream packages via `nix-update`.
    Update {
        /// Manifest path. Defaults to packages/tsuki.nix in this worktree.
        #[arg(long, short)]
        manifest: Option<PathBuf>,
    },

    /// Maintain the prebuilt CachyOS kernel pin.
    Cachyos(CachyosArgs),

    /// Maintain the Mozilla Firefox binary pin.
    Firefox(FirefoxArgs),
}

fn main() -> Result<ExitCode> {
    let _log_guard = ino_tracing::init_tracing_subscriber();

    let app = <App as clap::Parser>::parse();

    match app {
        App::Update { manifest } => {
            let summary = package::update(manifest.as_deref())
                .context("Failed to update packages")?;
            println!("{summary}");
            Ok(ExitCode::SUCCESS)
        }

        App::Cachyos(args) => cachyos::run(args),
        App::Firefox(args) => firefox::run(args),
    }
}

fn package_dir(
    requested: Option<&Path>,
    default_relative: &str,
) -> Result<PathBuf> {
    let directory = match requested {
        Some(directory) => directory.to_owned(),
        None => git_toplevel()
            .context("Failed to locate the Git worktree")?
            .join(default_relative),
    };
    ensure!(
        directory.is_dir(),
        "Package directory does not exist: {}",
        directory.display()
    );
    Ok(directory)
}

fn read_json<T>(path: &Path) -> Result<T>
where
    T: DeserializeOwned,
{
    let raw = fs::read(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    serde_json::from_slice(&raw)
        .with_context(|| format!("Failed to parse {}", path.display()))
}

fn render_json<T>(value: &T) -> Result<String>
where
    T: Serialize,
{
    let mut output = serde_json::to_string_pretty(value)
        .context("Failed to serialize JSON")?;
    output.push('\n');
    Ok(output)
}

fn write_json_if_changed<T>(path: &Path, value: &T) -> Result<bool>
where
    T: Serialize,
{
    let content = render_json(value)?;
    if fs::read(path).is_ok_and(|current| current == content.as_bytes()) {
        return Ok(false);
    }
    fs::write(path, content)
        .with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(true)
}

fn change_description(old: &str, new: &str, reason: &str) -> String {
    if old == new {
        format!("Refreshed `{new}` because the upstream {reason} changed.")
    } else {
        format!("Updated `{old}` to `{new}`.")
    }
}

#[tracing::instrument]
fn git_toplevel() -> Result<PathBuf> {
    debug!("Get git repository toplevel");
    let current_dir = env::current_dir()?;
    // trust discarded
    let (path, _) = gix_discover::upwards(&current_dir)
        .context("Failed to locate git repo toplevel")?;
    match path {
        repository::Path::WorkTree(path) => Ok(path),
        #[expect(
            clippy::rest_pattern_accessible_field,
            reason = "We don't care about the fields"
        )]
        repository::Path::LinkedWorkTree { .. }
        | repository::Path::Repository(_) => {
            bail!("Other types of repo are not handled")
        }
    }
}
