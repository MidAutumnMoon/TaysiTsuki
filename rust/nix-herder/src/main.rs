use std::env;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use ino_cli::Command;
use tracing::debug;

use crate::ci::PlanOptions;
use crate::pin::PinFile;

mod ci;
mod curl;
mod github;
mod list;
mod nix;
mod packages;
mod pin;
mod registry;

const STALE_EXIT_CODE: u8 = 3;
const DEFAULT_SYSTEM: &str = "x86_64-linux";
const DEFAULT_MAX_BATCHES: usize = 4;
const DEFAULT_OVERHEAD_SECONDS: u64 = 2 * 60;
const DEFAULT_MIN_BATCH_SECONDS: u64 = 5 * 60;

enum App {
    Check {
        targets: Vec<String>,
    },
    Update {
        force: bool,
        targets: Vec<String>,
    },
    List,
    CiPlan {
        system: String,
        max_batches: usize,
        overhead_seconds: u64,
        min_batch_seconds: u64,
    },
}

fn cli() -> Command<App> {
    let check = Command::new("check")
        .about(
            "Check whether tracked packages are up to date.\n\n\
             Exits 3 when any package is stale.",
        )
        .parser(ino_cli::fields!(App::Check {
            targets: ino_cli::positional::<String>("TARGETS")
                .many()
                .help("Optional subset of package names to check."),
        }));

    let update = Command::new("update")
        .about("Update tracked packages atomically (all-or-nothing).")
        .parser(ino_cli::fields!(App::Update {
            force: ino_cli::flag("force").help(
                "Recompute pins even when upstream version is unchanged."
            ),
            targets: ino_cli::positional::<String>("TARGETS")
                .many()
                .help("Optional subset of package names to update."),
        }));

    let list = Command::new("list")
        .about("List registered packages and CI-only builds.")
        .map(|()| App::List);

    let ci = Command::new("ci").about("CI planning utilities.").parser(
        ino_cli::subcommands([Command::new("plan")
            .about(
                "Probe caches and emit LPT-packed CI build batches as \
                 JSON.",
            )
            .parser(ino_cli::fields!(App::CiPlan {
                system: ino_cli::option::<String>("system", "SYSTEM")
                    .default(DEFAULT_SYSTEM.to_owned())
                    .help("Target Nix system triple."),
                max_batches: ino_cli::option::<usize>(
                    "max-batches",
                    "COUNT",
                )
                .default(DEFAULT_MAX_BATCHES)
                .help("Maximum parallel CI batch jobs."),
                overhead_seconds: ino_cli::option::<u64>(
                    "overhead-seconds",
                    "SECONDS",
                )
                .default(DEFAULT_OVERHEAD_SECONDS)
                .help("Estimated per-runner setup overhead in seconds."),
                min_batch_seconds: ino_cli::option::<u64>(
                    "min-batch-seconds",
                    "SECONDS",
                )
                .default(DEFAULT_MIN_BATCH_SECONDS)
                .help("Minimum target batch duration in seconds."),
            }))]),
    );

    Command::new("nix-herder")
        .about("Maintain `TaysiTsuki` packages and plan CI builds.")
        .parser(ino_cli::subcommands([check, update, list, ci]))
}

#[tracing::instrument]
fn repo_root() -> anyhow::Result<PathBuf> {
    let current_dir = env::current_dir()
        .context("Failed to read current working directory")?;
    debug!(?current_dir, "Locate repository root");
    find_repo_root(&current_dir)
}

fn find_repo_root(start: &Path) -> anyhow::Result<PathBuf> {
    start
        .ancestors()
        .find(|directory| {
            directory.join(".git").exists()
                || directory.join(".jj").exists()
        })
        .map(Path::to_path_buf)
        .with_context(|| {
            format!(
                "Failed to locate repository root above {}",
                start.display()
            )
        })
}

fn main() -> anyhow::Result<ExitCode> {
    let _log_guard = ino_tracing::init_tracing_subscriber();

    let app = match cli().parse_process() {
        Ok(app) => app,
        Err(early_exit) => return Ok(early_exit.emit()),
    };

    let root = repo_root()?;
    let registry = packages::catalog::registry();
    match app {
        App::Check { targets } => {
            let pin_file =
                PinFile::load(&root.join(pin::PINS_RELATIVE_PATH))?;
            let report = registry::run_check(
                &registry, &root, &pin_file, &targets,
            )?;
            for line in report.lines {
                println!("{line}");
            }
            Ok(if report.has_stale {
                ExitCode::from(STALE_EXIT_CODE)
            } else {
                ExitCode::SUCCESS
            })
        }
        App::Update { force, targets } => {
            let mut pin_file =
                PinFile::load(&root.join(pin::PINS_RELATIVE_PATH))?;
            let summary = registry::run_update(
                &registry,
                &root,
                &mut pin_file,
                force,
                &targets,
            )?;
            if !summary.is_empty() {
                println!("{summary}");
            }
            Ok(ExitCode::SUCCESS)
        }
        App::List => {
            let pin_file =
                PinFile::load(&root.join(pin::PINS_RELATIVE_PATH))?;
            println!("{}", list::render(&registry, &pin_file.packages));
            Ok(ExitCode::SUCCESS)
        }
        App::CiPlan {
            system,
            max_batches,
            overhead_seconds,
            min_batch_seconds,
        } => {
            let plan = ci::plan(
                &root,
                &registry.builds,
                &PlanOptions {
                    system,
                    max_batches,
                    overhead_seconds,
                    min_batch_seconds,
                },
            )?;
            println!("{}", serde_json::to_string(&plan)?);
            Ok(ExitCode::SUCCESS)
        }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use std::path::Path;

    use tempfile::tempdir;

    use super::find_repo_root;
    use crate::packages;
    use crate::pin;
    use crate::pin::PinFile;
    use crate::registry;

    #[test]
    fn registry_covers_pins_json() {
        let registry = packages::catalog::registry();
        let pins_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(pin::PINS_RELATIVE_PATH);
        // Absent inside the isolated Nix build sandbox (selectSrc keeps
        // pins.json out of nix-herder's source closure to avoid rebuilds).
        if pins_path.exists() {
            let pin_file = PinFile::load(&pins_path).unwrap();
            for key in pin_file.packages.keys() {
                assert!(
                    registry.updates.contains_key(key.as_str()),
                    "pin {key} has no updater"
                );
                let attr_path =
                    format!("{}{key}", registry::TSUKI_ATTR_PREFIX);
                assert!(
                    registry.builds.contains_key(attr_path.as_str()),
                    "pin {key} has no CI build ({attr_path})"
                );
            }
        }
    }

    #[test]
    fn finds_repo_root_from_nested_directories() {
        let git_root = tempdir().unwrap();
        let git_nested = git_root.path().join("rust/nix-herder");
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
