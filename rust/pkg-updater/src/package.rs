use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use itertools::Itertools as _;
use rayon::ThreadPoolBuilder;
use rayon::iter::IntoParallelIterator as _;
use rayon::iter::ParallelIterator as _;
use serde::Deserialize;
use tap::Pipe as _;
use tempfile::NamedTempFile;
use tracing::debug;
use tracing::debug_span;
use tracing::instrument;

use crate::git_toplevel;

#[derive(Debug)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Package {
    attrpath: String,
    update_args: Option<Vec<String>>,
}

#[instrument]
pub fn update(manifest: Option<&Path>) -> Result<String> {
    let toplevel = git_toplevel().context("Failed to get git toplevel")?;
    let manifest_path = manifest.map_or_else(
        || toplevel.join("packages/tsuki.nix"),
        Path::to_owned,
    );
    let groups = load_manifest(&manifest_path)?;
    let packages = collect_tracked(&groups);
    update_all_packages(&packages, &toplevel)
}

fn load_manifest(
    manifest_path: &Path,
) -> Result<BTreeMap<String, Vec<Package>>> {
    debug!(?manifest_path, "Evaluate manifest");
    let output = Command::new("nix")
        .args(["eval", "--json", "--file"])
        .arg(manifest_path)
        .output()
        .with_context(|| {
            format!(
                "Failed to run nix eval on {}",
                manifest_path.display()
            )
        })?;
    ensure!(
        output.status.success(),
        "nix eval failed for {}:\n{}",
        manifest_path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_manifest(&output.stdout).with_context(|| {
        format!("Failed to parse manifest {}", manifest_path.display())
    })
}

fn parse_manifest(raw: &[u8]) -> Result<BTreeMap<String, Vec<Package>>> {
    serde_json::from_slice(raw).context("Failed to parse manifest JSON")
}

fn collect_tracked(
    groups: &BTreeMap<String, Vec<Package>>,
) -> Vec<&Package> {
    groups
        .values()
        .flatten()
        .filter(|package| package.update_args.is_some())
        .collect()
}

fn update_all_packages(
    packages: &[&Package],
    toplevel: &Path,
) -> Result<String> {
    debug!(count = packages.len(), "Update packages");

    let pool = ThreadPoolBuilder::new()
        .num_threads(6)
        .build()
        .context("Failed to create threadpool")?;

    // Stop starting new nix-update runs once one fails. Ones already
    // running still finish, as child processes can't be preempted.
    let cancelled = AtomicBool::new(false);

    let results = pool.install(|| {
        packages
            .into_par_iter()
            .copied()
            .map(|package| {
                if cancelled.load(Ordering::Relaxed) {
                    debug!(?package, "Cancelled by earlier failure");
                    return Ok(None);
                }
                let res = debug_span!("update_package", ?package)
                    .in_scope(|| update_one_package(package, toplevel))
                    .with_context(|| {
                        format!("Failed to update {}", package.attrpath)
                    });
                if res.is_err() {
                    cancelled.store(true, Ordering::Relaxed);
                }
                res
            })
            .collect::<Vec<_>>()
    });

    let mut summaries = Vec::new();
    let mut errors = Vec::new();

    for res in results {
        match res {
            Ok(Some(summary)) => summaries.push(summary),
            Ok(None) => (),
            Err(err) => errors.push(err),
        }
    }

    ensure!(
        errors.is_empty(),
        "Failed to update {} package(s):\n{}",
        errors.len(),
        errors.iter().map(|error| format!("{error:#}")).join("\n"),
    );

    Ok(summaries.join("\n\n"))
}

#[instrument]
fn update_one_package(
    package: &Package,
    toplevel: &Path,
) -> Result<Option<String>> {
    let Some(update_args) = &package.update_args else {
        debug!("Package does not track upstream");
        return Ok(None);
    };

    let commit_message_file = NamedTempFile::new()
        .context("Failed to create tempfile to store update summary")?;

    debug!(
        "temporary file to store commit message {}",
        commit_message_file.path().display()
    );

    let output = Command::new("nix-update")
        .current_dir(toplevel)
        .args(update_args)
        .arg("--use-github-releases")
        .arg("--write-commit-message")
        .arg(commit_message_file.path())
        .arg("--flake")
        .arg(&package.attrpath)
        .output()
        .context("Failed to run nix-update")?;

    if !output.status.success() {
        bail!(
            "nix-update exited with error.\nStderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fs::read_to_string(commit_message_file.path())
        .context("Failed to read commit message from file")?
        .pipe(|message| {
            if message.trim().is_empty() {
                None
            } else {
                // Add Markdown heading so that it looks nicer in pull request.
                Some(format!("## {message}"))
            }
        })
        .pipe(Ok)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::collect_tracked;
    use super::parse_manifest;

    #[test]
    fn parses_grouped_wire_manifest_and_filters_tracked() {
        let groups = parse_manifest(
            br#"{
                "Go_1": [
                    { "attrpath": "tsuki.caddy", "updateArgs": [] },
                    { "attrpath": "tsuki.hysteria", "updateArgs": ["--version-regex", "app/v(.*)"] },
                    { "attrpath": "sops-install-secrets", "updateArgs": null }
                ],
                "Rust_1": [
                    { "attrpath": "tsuki.pkg-updater", "updateArgs": null },
                    { "attrpath": "tsuki.cryslen", "updateArgs": ["--version", "branch"] }
                ]
            }"#,
        )
        .unwrap();

        let tracked: Vec<_> = collect_tracked(&groups)
            .into_iter()
            .map(|package| {
                let args: Vec<_> = package
                    .update_args
                    .as_deref()
                    .unwrap()
                    .iter()
                    .map(String::as_str)
                    .collect();
                (package.attrpath.as_str(), args)
            })
            .collect();

        assert_eq!(
            tracked,
            [
                ("tsuki.caddy", vec![]),
                ("tsuki.hysteria", vec!["--version-regex", "app/v(.*)"]),
                ("tsuki.cryslen", vec!["--version", "branch"]),
            ]
        );
    }

    #[test]
    fn rejects_unknown_fields() {
        parse_manifest(
            br#"{
                "Rust_1": [
                    { "attrpath": "tsuki.zed", "track": {} }
                ]
            }"#,
        )
        .unwrap_err();
    }
}
