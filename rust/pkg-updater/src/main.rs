use std::env;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use gix_discover::repository;
use tracing::debug;
use ureq::Agent;

use crate::cachyos::Args as CachyosArgs;
use crate::firefox::Args as FirefoxArgs;

mod cachyos;
mod checksum;
mod firefox;
mod kernel_config;
mod package;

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

fn http_agent() -> Agent {
    Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_mins(15)))
        .user_agent(concat!(
            env!("CARGO_PKG_NAME"),
            "/",
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .into()
}

fn write_if_changed(path: &Path, content: &[u8]) -> Result<bool> {
    if fs::read(path).is_ok_and(|current| current == content) {
        return Ok(false);
    }
    fs::write(path, content)
        .with_context(|| format!("Failed to write {}", path.display()))?;
    Ok(true)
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
