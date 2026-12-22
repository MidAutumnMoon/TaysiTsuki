use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use serde::Deserialize;
use serde::Serialize;

use crate::curl;
use crate::nix;
use crate::registry::BuildCost;

const CACHIX_ORIGIN: &str = "https://nuirrce.cachix.org";
const NIXOS_CACHE_ORIGIN: &str = "https://cache.nixos.org";
const CACHE_PROBE_CONCURRENCY: usize = 16;
const HTTP_OK: u16 = 200;
const HTTP_NOT_FOUND: u16 = 404;
const NIX_STORE_PREFIX: &str = "/nix/store/";
const NIX_STORE_HASH_LENGTH: usize = 32;

pub struct PlanOptions {
    pub system: String,
    pub max_batches: usize,
    pub overhead_seconds: u64,
    pub min_batch_seconds: u64,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CiPlan {
    pub has_batches: bool,
    pub batches: Vec<BatchPlan>,
    pub hostnames: Vec<String>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct BatchPlan {
    pub name: String,
    pub targets: Vec<String>,
}

pub fn plan(
    root: &Path,
    builds: &BTreeMap<&'static str, BuildCost>,
    options: &PlanOptions,
) -> Result<CiPlan> {
    let attr_paths: Vec<&str> = builds.keys().copied().collect();
    let evaluated = eval_targets(root, &options.system, &attr_paths)?;
    ensure!(
        evaluated.out_paths.len() == builds.len(),
        "Expected {} outPaths, got {}",
        builds.len(),
        evaluated.out_paths.len()
    );

    let store_hashes: Vec<&str> = evaluated
        .out_paths
        .iter()
        .map(|path| extract_store_hash(path))
        .collect::<Result<_>>()?;

    let mut uncached: Vec<(&'static str, BuildCost, &str)> = builds
        .iter()
        .zip(&store_hashes)
        .map(|((&attr_path, &cost), &store_hash)| {
            (attr_path, cost, store_hash)
        })
        .collect();

    for origin in [CACHIX_ORIGIN, NIXOS_CACHE_ORIGIN] {
        if uncached.is_empty() {
            break;
        }
        let urls: Vec<String> = uncached
            .iter()
            .map(|&(_, _, store_hash)| {
                format!("{origin}/{store_hash}.narinfo")
            })
            .collect();
        let statuses =
            curl::parallel_head_status(&urls, CACHE_PROBE_CONCURRENCY)?;
        let mut still_missing = Vec::new();
        for (entry, status) in uncached.into_iter().zip(statuses) {
            let (attr_path, _cost, _store_hash) = entry;
            match status {
                HTTP_OK => (),
                HTTP_NOT_FOUND => still_missing.push(entry),
                _ => bail!(
                    "Unexpected HTTP {status} from {origin} for {attr_path}"
                ),
            }
        }
        uncached = still_missing;
    }

    let uncached_durations: Vec<(&'static str, u64)> = uncached
        .iter()
        .map(|&(attr_path, cost, _)| (attr_path, cost.seconds()))
        .collect();

    let batches = pack_batches(
        &uncached_durations,
        options.max_batches,
        options.overhead_seconds,
        options.min_batch_seconds,
    );

    eprintln!(
        "CI plan: {}/{} cached, {} to build in {} batch(es).",
        builds.len() - uncached_durations.len(),
        builds.len(),
        uncached_durations.len(),
        batches.len()
    );
    for batch in &batches {
        eprintln!("  {}: {}", batch.name, batch.targets.join(", "));
    }

    Ok(CiPlan {
        has_batches: !batches.is_empty(),
        batches,
        hostnames: evaluated.hostnames,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvalOutput {
    out_paths: Vec<String>,
    hostnames: Vec<String>,
}

fn eval_targets(
    root: &Path,
    system: &str,
    attr_paths: &[&str],
) -> Result<EvalOutput> {
    #[derive(Serialize)]
    struct EvalArgs<'input> {
        system: &'input str,
        targets: &'input [&'input str],
    }

    nix::eval_flake(
        root,
        &EvalArgs {
            system,
            targets: attr_paths,
        },
        "let pkgs = flake.packages.${args.system}; \
         in { \
           outPaths = map (attrPath: (pkgs.lib.getAttrFromPath (pkgs.lib.splitString \".\" attrPath) pkgs).outPath) args.targets; \
           hostnames = builtins.attrNames flake.nixosConfigurations; \
         }",
    )
    .context("Failed to evaluate CI plan")
}

fn extract_store_hash(out_path: &str) -> Result<&str> {
    let rest = out_path
        .strip_prefix(NIX_STORE_PREFIX)
        .with_context(|| format!("Not a Nix store path: {out_path:?}"))?;
    let (hash, _) = rest.split_once('-').with_context(|| {
        format!("Malformed Nix store path: {out_path:?}")
    })?;
    ensure!(
        hash.len() == NIX_STORE_HASH_LENGTH,
        "Expected {NIX_STORE_HASH_LENGTH}-char store hash in {out_path:?}, got {}",
        hash.len()
    );
    Ok(hash)
}

fn pack_batches(
    items: &[(&str, u64)],
    max_batches: usize,
    overhead_seconds: u64,
    min_batch_seconds: u64,
) -> Vec<BatchPlan> {
    if items.is_empty() {
        return Vec::new();
    }
    let total_seconds: u64 =
        items.iter().map(|&(_, duration)| duration).sum();
    let max_item_seconds = items
        .iter()
        .map(|&(_, duration)| duration)
        .max()
        .unwrap_or(0);
    let target_batch_seconds =
        max_item_seconds.max(min_batch_seconds).max(1);
    let ideal_batch_count = total_seconds
        .saturating_sub(overhead_seconds)
        .div_ceil(target_batch_seconds);
    let max_batch_count = max_batches.max(1).min(items.len());
    let batch_count = usize::try_from(ideal_batch_count)
        .unwrap_or(max_batch_count)
        .clamp(1, max_batch_count);

    let mut sorted_items: Vec<(&str, u64)> = items.to_vec();
    sorted_items.sort_unstable_by_key(|&(attr_path, duration)| {
        (Reverse(duration), attr_path)
    });

    let mut batches: Vec<(u64, Vec<String>)> =
        vec![(0, Vec::new()); batch_count];

    for (attr_path, duration) in sorted_items {
        if let Some((load_seconds, targets)) = batches
            .iter_mut()
            .enumerate()
            .min_by_key(|(index, (load_seconds, _))| {
                (*load_seconds, *index)
            })
            .map(|(_, batch)| batch)
        {
            *load_seconds += duration;
            targets.push(attr_path.to_owned());
        }
    }

    batches
        .into_iter()
        .enumerate()
        .filter(|(_, (_, targets))| !targets.is_empty())
        .map(|(index, (_, targets))| BatchPlan {
            name: format!("batch-{}", index + 1),
            targets,
        })
        .collect()
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::BatchPlan;
    use super::pack_batches;

    #[test]
    fn packs_with_lpt_rules() {
        assert_eq!(pack_batches(&[], 4, 120, 300), []);

        let short_builds = [("fast", 15), ("light", 60)];
        let single = pack_batches(&short_builds, 4, 120, 300);
        assert_eq!(single.len(), 1);
        assert_eq!(single.first().unwrap().targets, ["light", "fast"]);

        let heavy_builds = [
            ("heavy-1", 480),
            ("heavy-2", 480),
            ("heavy-3", 480),
            ("medium-1", 180),
            ("medium-2", 180),
            ("light-1", 60),
        ];
        assert_eq!(
            pack_batches(&heavy_builds, 2, 120, 300),
            [
                BatchPlan {
                    name: "batch-1".to_owned(),
                    targets: vec![
                        "heavy-1".to_owned(),
                        "heavy-3".to_owned(),
                    ],
                },
                BatchPlan {
                    name: "batch-2".to_owned(),
                    targets: vec![
                        "heavy-2".to_owned(),
                        "medium-1".to_owned(),
                        "medium-2".to_owned(),
                        "light-1".to_owned(),
                    ],
                },
            ]
        );
    }
}
