use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr as _;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use serde::Deserialize;
use serde::Serialize;
use ureq::Agent;

use crate::checksum::Checksum;
use crate::git_toplevel;
use crate::http_agent;
use crate::write_if_changed;

const PACKAGE_NAME: &str = "firefox-bin";
const RELEASES_METADATA_URL: &str =
    "https://product-details.mozilla.org/1.0/firefox.json";
const ARCHIVE_RELEASES_ORIGIN: &str =
    "https://archive.mozilla.org/pub/firefox/releases";
const LOCALE: &str = "en-US";
const ARCHITECTURES: [&str; 2] = ["linux-x86_64", "linux-aarch64"];

#[derive(clap::Args)]
#[derive(Debug)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
#[derive(Debug)]
enum Command {
    /// Check whether the pinned Firefox release is current.
    ///
    /// Exits 3 when a newer patched release is available.
    Check {
        /// Package directory. Defaults to packages/firefox-bin in this worktree.
        #[arg(long, value_name = "DIR")]
        package_dir: Option<PathBuf>,
    },

    /// Pin the latest patched Mozilla Firefox release.
    Update {
        /// Package directory. Defaults to packages/firefox-bin in this worktree.
        #[arg(long, value_name = "DIR")]
        package_dir: Option<PathBuf>,

        /// Regenerate release.json even when the pin is unchanged.
        #[arg(long)]
        force: bool,
    },
}

pub fn run(args: Args) -> Result<ExitCode> {
    match args.command {
        Command::Check { package_dir } => check(package_dir.as_deref()),
        Command::Update { package_dir, force } => {
            update(package_dir.as_deref(), force)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn check(package_dir: Option<&Path>) -> Result<ExitCode> {
    let directory = package_directory(package_dir)?;
    let pinned = Release::load(&directory.join("release.json"))?;
    let pinned_version = FirefoxVersion::parse(&pinned.version)?;
    let agent = http_agent();
    let upstream = fetch_upstream(&agent)?;
    let upstream_version = FirefoxVersion::parse(&upstream.version)?;

    if pinned == upstream {
        println!("{} is up to date.", upstream.label());
        Ok(ExitCode::SUCCESS)
    } else if pinned_version > upstream_version {
        println!(
            "{} is newer than latest patched release {}.",
            pinned.label(),
            upstream.version
        );
        Ok(ExitCode::SUCCESS)
    } else {
        println!("{}", change_description(&pinned, &upstream));
        Ok(ExitCode::from(3))
    }
}

fn update(package_dir: Option<&Path>, force: bool) -> Result<()> {
    let directory = package_directory(package_dir)?;
    let release_path = directory.join("release.json");
    let pinned = Release::load(&release_path)?;
    let pinned_version = FirefoxVersion::parse(&pinned.version)?;
    let agent = http_agent();

    eprintln!("Checking Mozilla Firefox release metadata...");
    let upstream = fetch_upstream(&agent)?;
    let upstream_version = FirefoxVersion::parse(&upstream.version)?;

    if !force && pinned == upstream {
        eprintln!("{} is already up to date.", upstream.label());
        return Ok(());
    }
    if !force && pinned_version > upstream_version {
        eprintln!(
            "Pinned {} is newer than latest patched release {}; keeping current pin.",
            pinned.label(),
            upstream.version
        );
        return Ok(());
    }

    verify_sources(&agent, &upstream.sources)?;

    let description = change_description(&pinned, &upstream);
    let release_json = upstream.render_json()?;
    let changed = write_if_changed(&release_path, release_json.as_bytes())?;

    if changed {
        eprintln!("Pinned {}.", upstream.label());
        println!("## Firefox\n\n{description}");
    } else {
        eprintln!(
            "Regenerated files are unchanged for {}.",
            upstream.label()
        );
    }

    Ok(())
}

fn package_directory(requested: Option<&Path>) -> Result<PathBuf> {
    let directory = match requested {
        Some(directory) => directory.to_owned(),
        None => git_toplevel()
            .context("Failed to locate the Git worktree")?
            .join("packages/firefox-bin"),
    };
    ensure!(
        directory.is_dir(),
        "Firefox package directory does not exist: {}",
        directory.display()
    );
    Ok(directory)
}

fn fetch_upstream(agent: &Agent) -> Result<Release> {
    let mut metadata_response = agent
        .get(RELEASES_METADATA_URL)
        .call()
        .with_context(|| {
            format!("Failed to fetch {RELEASES_METADATA_URL}")
        })?;
    let metadata_bytes = metadata_response
        .body_mut()
        .read_to_vec()
        .with_context(|| {
            format!("Failed to read {RELEASES_METADATA_URL}")
        })?;
    let version = select_latest_patched_version(&metadata_bytes)?;

    let sums_url = format!("{ARCHIVE_RELEASES_ORIGIN}/{version}/SHA256SUMS");
    let mut sums_response = agent
        .get(&sums_url)
        .call()
        .with_context(|| format!("Failed to fetch {sums_url}"))?;
    let sums_text = sums_response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("Failed to read {sums_url}"))?;
    let sources = parse_sha256sums(&sums_text, &version)?;

    Ok(Release { version, sources })
}

fn verify_sources(agent: &Agent, sources: &[Source]) -> Result<()> {
    for source in sources {
        agent.head(&source.url).call().with_context(|| {
            format!("Failed to verify Firefox archive URL {}", source.url)
        })?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct ProductDetails {
    releases: BTreeMap<String, ReleaseEntry>,
}

#[derive(Deserialize)]
struct ReleaseEntry {
    category: String,
    version: String,
}

fn select_latest_patched_version(raw: &[u8]) -> Result<String> {
    let metadata: ProductDetails = serde_json::from_slice(raw)
        .context("Failed to parse Mozilla Firefox release metadata")?;

    metadata
        .releases
        .iter()
        .filter_map(|(release_key, entry)| {
            if !matches!(entry.category.as_str(), "major" | "stability") {
                return None;
            }
            // ESR entries use `category = "stability"` with a non-esr `version`
            // field, so matching the key excludes ESR releases.
            if *release_key != format!("firefox-{}", entry.version) {
                return None;
            }
            let parsed = FirefoxVersion::parse(&entry.version).ok()?;
            parsed.is_patched().then_some((parsed, entry.version.as_str()))
        })
        .max_by_key(|&(parsed, _)| parsed)
        .map(|(_, version)| version.to_owned())
        .context("No patched Firefox release found in Mozilla metadata")
}

fn parse_sha256sums(raw: &str, version: &str) -> Result<Vec<Source>> {
    let targets = ARCHITECTURES.map(|arch| {
        (
            arch,
            format!("{arch}/{LOCALE}/firefox-{version}.tar.xz"),
        )
    });
    let mut hashes: [Option<String>; 2] = [None, None];

    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        let (digest_hex, relative_path) =
            trimmed.split_once("  ").with_context(|| {
                format!("Malformed SHA256SUMS line: {trimmed:?}")
            })?;
        for ((_, expected_path), slot) in targets.iter().zip(hashes.iter_mut())
        {
            if relative_path == expected_path {
                ensure!(
                    slot.is_none(),
                    "Duplicate SHA256SUMS entry for {expected_path}"
                );
                let checksum = Checksum::from_str(digest_hex)
                    .with_context(|| {
                        format!("Invalid SHA256 digest for {expected_path}")
                    })?;
                *slot = Some(checksum.sri());
            }
        }
    }

    targets
        .into_iter()
        .zip(hashes)
        .map(|((arch, relative_path), hash)| {
            let sha256 = hash.with_context(|| {
                format!("Missing SHA256SUMS entry for {relative_path}")
            })?;
            Ok(Source {
                url: format!("{ARCHIVE_RELEASES_ORIGIN}/{version}/{relative_path}"),
                locale: LOCALE.to_owned(),
                arch: arch.to_owned(),
                sha256,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct FirefoxVersion {
    major: u32,
    minor: u32,
    patch: u32,
    build: u32,
}

impl FirefoxVersion {
    fn parse(raw: &str) -> Result<Self> {
        let mut segments = raw.split('.');
        let major = parse_required_segment(segments.next(), raw, "major")?;
        let minor = parse_required_segment(segments.next(), raw, "minor")?;
        let patch = match segments.next() {
            Some(segment) => parse_numeric_segment(segment, raw, "patch")?,
            None => 0,
        };
        let build = match segments.next() {
            Some(segment) => parse_numeric_segment(segment, raw, "build")?,
            None => 0,
        };
        ensure!(
            segments.next().is_none(),
            "Too many version components in Firefox version {raw:?}"
        );
        Ok(Self {
            major,
            minor,
            patch,
            build,
        })
    }

    fn is_patched(self) -> bool {
        self.minor > 0 || self.patch > 0 || self.build > 0
    }
}

fn parse_required_segment(
    segment: Option<&str>,
    raw: &str,
    label: &str,
) -> Result<u32> {
    let segment = segment.with_context(|| {
        format!("Firefox version {raw:?} has no {label} component")
    })?;
    parse_numeric_segment(segment, raw, label)
}

fn parse_numeric_segment(
    segment: &str,
    raw: &str,
    label: &str,
) -> Result<u32> {
    ensure!(
        !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit()),
        "Invalid {label} component in Firefox version {raw:?}"
    );
    ensure!(
        segment.len() == 1 || !segment.starts_with('0'),
        "Leading zero in {label} component of Firefox version {raw:?}"
    );
    segment.parse::<u32>().with_context(|| {
        format!("Firefox {label} component overflows u32 in {raw:?}")
    })
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Release {
    version: String,
    sources: Vec<Source>,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    url: String,
    locale: String,
    arch: String,
    sha256: String,
}

impl Release {
    fn load(path: &Path) -> Result<Self> {
        let raw = fs::read(path).with_context(|| {
            format!("Failed to read {}", path.display())
        })?;
        serde_json::from_slice(&raw)
            .with_context(|| format!("Failed to parse {}", path.display()))
    }

    fn render_json(&self) -> Result<String> {
        let mut output = serde_json::to_string_pretty(self)
            .context("Failed to serialize Firefox release metadata")?;
        output.push('\n');
        Ok(output)
    }

    fn label(&self) -> String {
        format!("{PACKAGE_NAME} {}", self.version)
    }
}

fn change_description(pinned: &Release, upstream: &Release) -> String {
    let old = pinned.label();
    let new = upstream.label();
    if old == new {
        format!("Refreshed `{new}` because the upstream checksums changed.")
    } else {
        format!("Updated `{old}` to `{new}`.")
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::FirefoxVersion;
    use super::Release;
    use super::Source;
    use super::parse_sha256sums;
    use super::select_latest_patched_version;

    const X86_64_HEX: &str =
        "9ea2b36e5d7e5d2b73893d632dee3a74a6d3f35216a2f609b938cb1a8f5f91e9";
    const AARCH64_HEX: &str =
        "8823be72d0b519f73061d3010728d6eaf2be49ab5c28b310c59cd9efbd391a6d";

    #[test]
    fn parses_and_orders_firefox_versions() {
        let v161_0_1 = FirefoxVersion::parse("161.0.1").unwrap();
        let v162_0 = FirefoxVersion::parse("162.0").unwrap();
        let v162_0_0 = FirefoxVersion::parse("162.0.0").unwrap();
        let v162_0_1 = FirefoxVersion::parse("162.0.1").unwrap();
        let v162_0_2 = FirefoxVersion::parse("162.0.2").unwrap();
        let v162_1_0 = FirefoxVersion::parse("162.1.0").unwrap();

        assert!(v161_0_1 < v162_0);
        assert_eq!(v162_0, v162_0_0);
        assert!(v162_0 < v162_0_1);
        assert!(v162_0_1 < v162_0_2);
        assert!(v162_0_2 < v162_1_0);

        assert!(!v162_0.is_patched());
        assert!(!v162_0_0.is_patched());
        assert!(v161_0_1.is_patched());
        assert!(v162_1_0.is_patched());

        FirefoxVersion::parse("162").unwrap_err();
        FirefoxVersion::parse("162.0b1").unwrap_err();
        FirefoxVersion::parse("162.01.1").unwrap_err();
        FirefoxVersion::parse("162.0.1esr").unwrap_err();
    }

    #[test]
    fn selects_latest_patched_release_skipping_dot_zero_and_esr() {
        let metadata = br#"{
            "releases": {
                "firefox-115.47.0esr": { "category": "stability", "version": "115.47.0" },
                "firefox-153.9.0esr": { "category": "esr", "version": "153.9.0" },
                "firefox-161.0": { "category": "major", "version": "161.0" },
                "firefox-161.0.1": { "category": "stability", "version": "161.0.1" },
                "firefox-162.0": { "category": "major", "version": "162.0" },
                "firefox-163.0b2": { "category": "dev", "version": "163.0b2" }
            }
        }"#;

        let selected = select_latest_patched_version(metadata).unwrap();
        assert_eq!(selected, "161.0.1");
    }

    #[test]
    fn extracts_linux_sources_from_sha256sums() {
        let sums = format!(
            "03f6db13149483d32cc032f3688f26ca81a6a8d1b158debc56c0c8d270b79cac  jsshell/jsshell-linux-x86_64.zip\n\
             {AARCH64_HEX}  linux-aarch64/en-US/firefox-161.0.1.tar.xz\n\
             7a5553578f0ffd7952813a7a2d8a4da46b7eedced055e7e88cad13c4a9776b77  linux-aarch64/fi/firefox-161.0.1.tar.xz\n\
             {X86_64_HEX}  linux-x86_64/en-US/firefox-161.0.1.tar.xz\n\
             7e9ef064f02fd972d5676cecdffbd07e729647cdd1cd80c12e7028ef7a865495  update/linux-x86_64/en-US/firefox-161.0-161.0.1.partial.mar\n"
        );

        let sources = parse_sha256sums(&sums, "161.0.1").unwrap();
        let release = Release {
            version: "161.0.1".to_owned(),
            sources,
        };

        assert_eq!(
            release,
            Release {
                version: "161.0.1".to_owned(),
                sources: vec![
                    Source {
                        url: "https://archive.mozilla.org/pub/firefox/releases/161.0.1/linux-x86_64/en-US/firefox-161.0.1.tar.xz".to_owned(),
                        locale: "en-US".to_owned(),
                        arch: "linux-x86_64".to_owned(),
                        sha256: "sha256-nqKzbl1+XStziT1jLe46dKbT81IWovYJuTjLGo9fkek=".to_owned(),
                    },
                    Source {
                        url: "https://archive.mozilla.org/pub/firefox/releases/161.0.1/linux-aarch64/en-US/firefox-161.0.1.tar.xz".to_owned(),
                        locale: "en-US".to_owned(),
                        arch: "linux-aarch64".to_owned(),
                        sha256: "sha256-iCO+ctC1GfcwYdMBByjW6vK+SatcKLMQxZzZ7705Gm0=".to_owned(),
                    },
                ],
            }
        );

        let missing_arch = format!(
            "{X86_64_HEX}  linux-x86_64/en-US/firefox-161.0.1.tar.xz\n"
        );
        parse_sha256sums(&missing_arch, "161.0.1").unwrap_err();

        let duplicate = format!(
            "{X86_64_HEX}  linux-x86_64/en-US/firefox-161.0.1.tar.xz\n\
             {X86_64_HEX}  linux-x86_64/en-US/firefox-161.0.1.tar.xz\n\
             {AARCH64_HEX}  linux-aarch64/en-US/firefox-161.0.1.tar.xz\n"
        );
        parse_sha256sums(&duplicate, "161.0.1").unwrap_err();
    }
}
