use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;
use tracing::debug;
use tracing::info;
use tracing::trace;

use crate::pin::Pin;
use crate::pin::SriHash;

const ERROR_TAIL_LINES: usize = 20;
const ANSI_ESCAPE: char = '\x1b';
const CSI_FINAL_START: char = '@';
const CSI_FINAL_END: char = '~';
const MISMATCH_PREFIX: &str = "hash mismatch in fixed-output derivation '";

pub fn prefetch_github_tag(
    owner: &str,
    repo: &str,
    tag: &str,
) -> Result<SriHash> {
    let url = format!(
        "https://github.com/{owner}/{repo}/archive/refs/tags/{tag}.tar.gz"
    );
    prefetch_unpack(&url)
}

pub fn prefetch_github_commit(
    owner: &str,
    repo: &str,
    commit: &str,
) -> Result<SriHash> {
    let url = format!(
        "https://github.com/{owner}/{repo}/archive/{commit}.tar.gz"
    );
    prefetch_unpack(&url)
}

pub fn prefetch_url(url: &str) -> Result<SriHash> {
    run_prefetch(&["store", "prefetch-file", "--json", url])
}

fn prefetch_unpack(url: &str) -> Result<SriHash> {
    run_prefetch(&[
        "store",
        "prefetch-file",
        "--unpack",
        "--name",
        "source",
        "--json",
        url,
    ])
}

fn run_prefetch(args: &[&str]) -> Result<SriHash> {
    #[derive(Deserialize)]
    struct PrefetchOutput {
        hash: String,
    }
    debug!(?args, "Run nix store prefetch-file");
    let output = Command::new("nix")
        .args(args)
        .output()
        .context("Failed to run nix store prefetch-file")?;
    ensure!(
        output.status.success(),
        "nix store prefetch-file failed:\n{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let parsed: PrefetchOutput = serde_json::from_slice(&output.stdout)
        .context("Failed to parse nix store prefetch-file JSON")?;
    debug!(hash = %parsed.hash, "Prefetched hash");
    SriHash::parse(&parsed.hash)
}

pub fn eval_flake<Args, Out>(
    root: &Path,
    args: &Args,
    body: &str,
) -> Result<Out>
where
    Args: Serialize,
    Out: DeserializeOwned,
{
    #[derive(Serialize)]
    struct FlakeInput<'input, InputArgs> {
        root: &'input str,
        args: &'input InputArgs,
    }

    let root_text = root
        .to_str()
        .context("Repository root path is not valid UTF-8")?;
    let mut input_file = NamedTempFile::new()
        .context("Failed to create temp file for nix eval input")?;
    let json = serde_json::to_vec(&FlakeInput {
        root: root_text,
        args,
    })
    .context("Failed to serialize nix eval input")?;
    input_file
        .write_all(&json)
        .context("Failed to write nix eval input")?;
    input_file.flush()?;

    let input_path = input_file
        .path()
        .to_str()
        .context("Temp file path is not valid UTF-8")?;
    let quoted_path = serde_json::to_string(input_path)
        .context("Failed to quote temp file path")?
        .replace("${", "\\${");
    let expression = format!(
        "let input = builtins.fromJSON (builtins.readFile {quoted_path}); \
         flake = builtins.getFlake input.root; \
         args = input.args; \
         in {body}"
    );

    debug!("Run nix eval");
    trace!(%expression, "nix eval expression");
    let output = Command::new("nix")
        .args(["eval", "--json", "--impure", "--expr", &expression])
        .output()
        .context("Failed to run nix eval")?;
    ensure!(
        output.status.success(),
        "nix eval failed:\n{}",
        last_stderr_lines(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
        .context("Failed to parse nix eval JSON")
}

pub fn compute_fixed_output_hash(
    root: &Path,
    attr_path: &str,
    hash_name: &str,
    derivation_subpath: &str,
    candidate: &Pin,
) -> Result<SriHash> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct FixedOutputArgs<'input> {
        attr_path: &'input str,
        derivation_subpath: &'input str,
        pin: &'input Pin,
    }

    let mut probe_pin = candidate.clone();
    probe_pin.hashes.insert(hash_name.to_owned(), SriHash::ZERO);

    info!(attr_path, derivation_subpath, hash_name, "Resolve FOD hash");
    let derivation_path: String = eval_flake(
        root,
        &FixedOutputArgs {
            attr_path,
            derivation_subpath,
            pin: &probe_pin,
        },
        "let pkgs = flake.packages.${builtins.currentSystem}; \
         pin = pkgs.tsuki.mkPin args.pin; \
         pkg = (pkgs.lib.getAttrFromPath (pkgs.lib.splitString \".\" args.attrPath) pkgs).override { inherit pin; }; \
         in (pkgs.lib.getAttrFromPath (pkgs.lib.splitString \".\" args.derivationSubpath) pkg).drvPath",
    )
    .with_context(|| format!("Failed to evaluate {attr_path}.{derivation_subpath}"))?;
    debug!(%derivation_path, "Evaluated FOD drvPath");

    let show = Command::new("nix")
        .args(["derivation", "show", &derivation_path])
        .output()
        .context("Failed to run nix derivation show")?;
    ensure!(
        show.status.success(),
        "nix derivation show failed for {derivation_path}:\n{}",
        last_stderr_lines(&show.stderr)
    );
    trace!(
        json = %String::from_utf8_lossy(&show.stdout),
        "nix derivation show output"
    );
    let hash = derivation_output_hash(&show.stdout, &derivation_path)?
        .with_context(|| {
            format!(
                "{attr_path}.{derivation_subpath} ({derivation_path}) is not a fixed-output derivation"
            )
        })?;
    ensure!(
        is_zero_hash(&hash),
        "{attr_path}.{derivation_subpath} kept hash {hash:?} after overriding {hash_name}"
    );
    debug!(%derivation_path, %hash, "Verified FOD probe hash");

    let target = format!("{derivation_path}^out");
    debug!(%target, "Build FOD oracle");
    let build = Command::new("nix")
        .args(["build", "--no-link", "--log-format", "raw", &target])
        .output()
        .context("Failed to run nix build for FOD oracle")?;
    ensure!(
        !build.status.success(),
        "{attr_path}.{derivation_subpath} unexpectedly built with a fake hash"
    );
    let stderr = String::from_utf8_lossy(&build.stderr);
    let got =
        extract_mismatch_hash(&stderr, &derivation_path).with_context(|| {
            format!(
                "No hash mismatch for {derivation_path} in nix build output:\n{}",
                last_stderr_lines(&build.stderr)
            )
        })?;
    info!(attr_path, hash_name, hash = %got, "Resolved FOD hash");
    SriHash::parse(&got)
}

/// Extracts the output hash from `nix derivation show` (format v4 or legacy v3).
fn derivation_output_hash(
    show: &[u8],
    derivation_path: &str,
) -> Result<Option<String>> {
    let json: serde_json::Value = serde_json::from_slice(show)
        .context("Failed to parse nix derivation show JSON")?;
    let derivations = json.get("derivations").unwrap_or(&json);
    let outputs = derivations
        .as_object()
        .and_then(|map| {
            map.get(derivation_path)
                .or_else(|| map.get(base_name(derivation_path)))
        })
        .and_then(|derivation| derivation.get("outputs"))
        .and_then(serde_json::Value::as_object)
        .with_context(|| {
            format!("Missing derivation outputs for {derivation_path}")
        })?;
    if outputs.len() != 1 {
        return Ok(None);
    }
    Ok(outputs
        .values()
        .next()
        .and_then(|output| output.get("hash"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned))
}

/// Extracts the `got:` hash for `derivation_path`, ignoring mismatches from dependencies.
fn extract_mismatch_hash(
    stderr: &str,
    derivation_path: &str,
) -> Option<String> {
    let target_name = derivation_name(derivation_path);
    let cleaned = strip_ansi(stderr);
    let mut rest = cleaned.as_str();
    while let Some(start_index) = rest.find(MISMATCH_PREFIX) {
        let (path, after) = rest
            .get(start_index + MISMATCH_PREFIX.len()..)
            .and_then(|after_prefix| after_prefix.split_once('\''))?;
        let block = after.split(MISMATCH_PREFIX).next().unwrap_or(after);
        let matches_derivation = path == derivation_path
            || (derivation_name(path) == target_name
                && field_value(block, "specified:")
                    .is_some_and(is_zero_hash));
        if matches_derivation {
            return field_value(block, "got:").map(str::to_owned);
        }
        rest = after;
    }
    None
}

fn is_zero_hash(raw: &str) -> bool {
    SriHash::parse(raw)
        .or_else(|_| {
            SriHash::from_hex(raw.strip_prefix("sha256:").unwrap_or(raw))
        })
        .is_ok_and(|hash| hash == SriHash::ZERO)
}

fn field_value<'block>(
    block: &'block str,
    key: &str,
) -> Option<&'block str> {
    block
        .lines()
        .find_map(|line| line.trim().strip_prefix(key))
        .map(str::trim)
}

fn base_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn derivation_name(path: &str) -> Option<&str> {
    base_name(path).split_once('-').map(|(_, name)| name)
}

fn strip_ansi(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character != ANSI_ESCAPE {
            cleaned.push(character);
        } else if chars.next() == Some('[') {
            chars.by_ref().find(|next| {
                (CSI_FINAL_START..=CSI_FINAL_END).contains(next)
            });
        } else {
            // Skip non-CSI escape character.
        }
    }
    cleaned
}

fn last_stderr_lines(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().collect();
    lines
        .get(lines.len().saturating_sub(ERROR_TAIL_LINES)..)
        .unwrap_or_default()
        .join("\n")
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::derivation_output_hash;
    use super::extract_mismatch_hash;
    use crate::pin::SriHash;

    #[test]
    fn reads_fod_hash_v4_and_v3_and_rejects_non_fod() {
        let zero_sri = String::from(SriHash::ZERO);
        let format_v4 = format!(
            r#"{{"version":4,"derivations":{{"x-mod.drv":{{"outputs":{{"out":{{"hash":"{zero_sri}","method":"nar"}}}}}}}}}}"#
        );
        assert_eq!(
            derivation_output_hash(
                format_v4.as_bytes(),
                "/nix/store/x-mod.drv"
            )
            .unwrap()
            .as_deref(),
            Some(zero_sri.as_str())
        );

        let format_v3 = format!(
            r#"{{"/nix/store/x-mod.drv":{{"outputs":{{"out":{{"hash":"{}"}}}}}}}}"#,
            "0".repeat(64)
        );
        assert_eq!(
            derivation_output_hash(
                format_v3.as_bytes(),
                "/nix/store/x-mod.drv"
            )
            .unwrap()
            .as_deref(),
            Some("0".repeat(64).as_str())
        );

        let non_fod = br#"{"version":4,"derivations":{"a-pkg.drv":{"outputs":{"out":{"path":"y-pkg"}}}}}"#;
        assert_eq!(
            derivation_output_hash(non_fod, "/nix/store/a-pkg.drv")
                .unwrap(),
            None
        );
    }

    #[test]
    fn extracts_only_matching_fod_mismatch() {
        let derivation_path = "/nix/store/f9i6-caddy-go-modules.drv";
        let stderr = "\
error: hash mismatch in fixed-output derivation '/nix/store/other-dep.drv':
         specified: sha256-AAAA
            got:    sha256-wrong=
error: hash mismatch in fixed-output derivation '\x1b[35;1m/nix/store/f9i6-caddy-go-modules.drv\x1b[0m':
         specified: \x1b[35;1msha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\x1b[0m
            got:    \x1b[35;1msha256-right=\x1b[0m
";
        assert_eq!(
            extract_mismatch_hash(stderr, derivation_path).as_deref(),
            Some("sha256-right=")
        );
        assert_eq!(
            extract_mismatch_hash(stderr, "/nix/store/nope.drv"),
            None
        );
    }
}
