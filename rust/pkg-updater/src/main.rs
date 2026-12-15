use std::env;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use ino_cli as cli;
use ino_cli::Command;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::debug;

mod cachyos;
mod checksum;
mod curl;
mod firefox;
mod package;

const STALE_EXIT_CODE: u8 = 3;

enum App {
    Update {
        manifest: Option<PathBuf>,
    },
    CachyosCheck {
        package_dir: Option<PathBuf>,
    },
    CachyosUpdate {
        package_dir: Option<PathBuf>,
        force: bool,
    },
    CachyosGenConfig {
        input: PathBuf,
        output: PathBuf,
    },
    FirefoxCheck {
        package_dir: Option<PathBuf>,
    },
    FirefoxUpdate {
        package_dir: Option<PathBuf>,
        force: bool,
    },
}

fn package_dir_option(
    default_relative: &str,
) -> cli::ValueOption<Option<PathBuf>, cli::Optional> {
    cli::option::<PathBuf>("package-dir", "DIR")
        .help(format!(
            "Package directory. Defaults to {default_relative} in this worktree."
        ))
        .optional()
}

fn cli() -> Command<App> {
    let update = Command::new("update")
        .about("Update upstream packages via `nix-update`.")
        .parser(cli::fields!(App::Update {
            manifest: cli::option::<PathBuf>(
                ('m', "manifest"),
                "MANIFEST"
            )
            .help(
                "Manifest path. Defaults to packages/tsuki.nix \
                 in this worktree."
            )
            .optional(),
        }));

    let cachyos = Command::new("cachyos")
        .about("Maintain the prebuilt CachyOS kernel pin.")
        .parser(cli::subcommands([
            Command::new("check")
                .about(
                    "Check whether the pinned CachyOS kernel is current.\n\n\
                     Exits 3 when the pinned release is stale.",
                )
                .parser(cli::fields!(App::CachyosCheck {
                    package_dir: package_dir_option(
                        cachyos::DEFAULT_PACKAGE_DIR,
                    ),
                })),
            Command::new("update")
                .about(
                    "Download and pin the current CachyOS kernel and headers.",
                )
                .parser(cli::fields!(App::CachyosUpdate {
                    package_dir: package_dir_option(
                        cachyos::DEFAULT_PACKAGE_DIR,
                    ),
                    force: cli::flag("force").help(
                        "Regenerate the pin even when upstream metadata \
                         is unchanged.",
                    ),
                })),
            Command::new("gen-config")
                .about("Convert a Linux kernel `.config` to a JSON object.")
                .parser(cli::fields!(App::CachyosGenConfig {
                    input: cli::positional::<PathBuf>("CONFIG")
                        .help(
                            "Kernel .config path, or - for standard input.",
                        ),
                    output: cli::option::<PathBuf>(('o', "output"), "OUTPUT")
                        .default(PathBuf::from("-"))
                        .help("Output path, or - for standard output."),
                })),
        ]));

    let firefox = Command::new("firefox")
        .about("Maintain the Mozilla Firefox binary pin.")
        .parser(cli::subcommands([
            Command::new("check")
                .about(
                    "Check whether the pinned Firefox release is current.\n\n\
                     Exits 3 when a newer patched release is available.",
                )
                .parser(cli::fields!(App::FirefoxCheck {
                    package_dir: package_dir_option(
                        firefox::DEFAULT_PACKAGE_DIR,
                    ),
                })),
            Command::new("update")
                .about("Pin the latest patched Mozilla Firefox release.")
                .parser(cli::fields!(App::FirefoxUpdate {
                    package_dir: package_dir_option(
                        firefox::DEFAULT_PACKAGE_DIR,
                    ),
                    force: cli::flag("force").help(
                        "Regenerate release.json even when the pin is \
                         unchanged.",
                    ),
                })),
        ]));

    Command::new("pkg-updater")
        .about("Maintain `TaysiTsuki` packages.")
        .parser(cli::subcommands([update, cachyos, firefox]))
}

fn main() -> Result<ExitCode> {
    let _log_guard = ino_tracing::init_tracing_subscriber();

    let app = match cli().parse_process() {
        Ok(app) => app,
        Err(early_exit) => return Ok(early_exit.emit()),
    };

    match app {
        App::Update { manifest } => {
            let summary = package::update(manifest.as_deref())
                .context("Failed to update packages")?;
            println!("{summary}");
            Ok(ExitCode::SUCCESS)
        }
        App::CachyosCheck { package_dir } => {
            cachyos::check(package_dir.as_deref())
        }
        App::CachyosUpdate { package_dir, force } => {
            cachyos::update(package_dir.as_deref(), force)?;
            Ok(ExitCode::SUCCESS)
        }
        App::CachyosGenConfig { input, output } => {
            cachyos::generate_config(&input, &output)?;
            Ok(ExitCode::SUCCESS)
        }
        App::FirefoxCheck { package_dir } => {
            firefox::check(package_dir.as_deref())
        }
        App::FirefoxUpdate { package_dir, force } => {
            firefox::update(package_dir.as_deref(), force)?;
            Ok(ExitCode::SUCCESS)
        }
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
    let raw = fs_err::read(path)?;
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
    if fs_err::read(path)
        .is_ok_and(|current| current == content.as_bytes())
    {
        return Ok(false);
    }
    fs_err::write(path, content)?;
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
    use std::path::Path;

    use tempfile::tempdir;

    use super::find_repo_root;

    #[test]
    fn finds_repo_root_from_nested_directories() {
        let git_root = tempdir().unwrap();
        let git_nested = git_root.path().join("rust/pkg-updater");
        fs_err::create_dir_all(git_root.path().join(".git")).unwrap();
        fs_err::create_dir_all(&git_nested).unwrap();
        assert_eq!(find_repo_root(&git_nested).unwrap(), git_root.path());

        let worktree_root = tempdir().unwrap();
        let worktree_nested =
            worktree_root.path().join("packages/cachyos");
        fs_err::write(
            worktree_root.path().join(".git"),
            "gitdir: ../main",
        )
        .unwrap();
        fs_err::create_dir_all(&worktree_nested).unwrap();
        assert_eq!(
            find_repo_root(&worktree_nested).unwrap(),
            worktree_root.path()
        );

        let jj_root = tempdir().unwrap();
        let jj_nested = jj_root.path().join("packages/firefox-bin");
        fs_err::create_dir_all(jj_root.path().join(".jj")).unwrap();
        fs_err::create_dir_all(&jj_nested).unwrap();
        assert_eq!(find_repo_root(&jj_nested).unwrap(), jj_root.path());

        find_repo_root(Path::new("/")).unwrap_err();
    }
}
