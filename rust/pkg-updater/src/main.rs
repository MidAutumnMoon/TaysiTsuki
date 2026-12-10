use std::env;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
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
        None => repo_root()?.join(default_relative),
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
fn repo_root() -> Result<PathBuf> {
    let current_dir = env::current_dir()
        .context("Failed to read current working directory")?;
    debug!(?current_dir, "Locate repository root");
    find_repo_root(&current_dir)
}

fn find_repo_root(start: &Path) -> Result<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists() || dir.join(".jj").exists())
        .map(Path::to_path_buf)
        .with_context(|| {
            format!(
                "Failed to locate repository root above {}",
                start.display()
            )
        })
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::tempdir;

    use super::find_repo_root;

    #[test]
    fn finds_repo_root_from_nested_directories() {
        let git_root = tempdir().unwrap();
        let git_nested = git_root.path().join("rust/pkg-updater");
        fs::create_dir_all(git_root.path().join(".git")).unwrap();
        fs::create_dir_all(&git_nested).unwrap();
        assert_eq!(find_repo_root(&git_nested).unwrap(), git_root.path());

        let worktree_root = tempdir().unwrap();
        let worktree_nested =
            worktree_root.path().join("packages/cachyos");
        fs::write(worktree_root.path().join(".git"), "gitdir: ../main")
            .unwrap();
        fs::create_dir_all(&worktree_nested).unwrap();
        assert_eq!(
            find_repo_root(&worktree_nested).unwrap(),
            worktree_root.path()
        );

        let jj_root = tempdir().unwrap();
        let jj_nested = jj_root.path().join("packages/firefox-bin");
        fs::create_dir_all(jj_root.path().join(".jj")).unwrap();
        fs::create_dir_all(&jj_nested).unwrap();
        assert_eq!(find_repo_root(&jj_nested).unwrap(), jj_root.path());

        find_repo_root(Path::new("/")).unwrap_err();
    }
}
