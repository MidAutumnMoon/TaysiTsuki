use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::str;
use std::str::FromStr as _;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use serde::Deserialize;
use serde::Serialize;

use crate::STALE_EXIT_CODE;
use crate::change_description;
use crate::checksum::Checksum;
use crate::curl;
use crate::package_dir;
use crate::read_json;
use crate::write_json_if_changed;

const PACKAGE_NAME: &str = "firefox-bin";
pub const DEFAULT_PACKAGE_DIR: &str = "packages/firefox-bin";
const RELEASES_METADATA_URL: &str =
    "https://product-details.mozilla.org/1.0/firefox.json";
const ARCHIVE_RELEASES_ORIGIN: &str =
    "https://archive.mozilla.org/pub/firefox/releases";
const RELEASE_NOTES_ORIGIN: &str = "https://www.firefox.com";
const LOCALE: &str = "en-US";
const ARCHITECTURES: [&str; 2] = ["linux-x86_64", "linux-aarch64"];

enum ReleaseStatus {
    UpToDate,
    PinnedNewer,
    UpdateAvailable,
}

fn compare_releases(
    pinned: &Release,
    upstream: &Release,
) -> Result<ReleaseStatus> {
    let pinned_version = FirefoxVersion::parse(&pinned.version)?;
    let upstream_version = FirefoxVersion::parse(&upstream.version)?;
    if pinned == upstream {
        Ok(ReleaseStatus::UpToDate)
    } else if pinned_version > upstream_version {
        Ok(ReleaseStatus::PinnedNewer)
    } else {
        Ok(ReleaseStatus::UpdateAvailable)
    }
}

pub fn check(package_dir_arg: Option<&Path>) -> Result<ExitCode> {
    let directory = package_dir(package_dir_arg, DEFAULT_PACKAGE_DIR)?;
    let pinned: Release = read_json(&directory.join("release.json"))?;
    let upstream = fetch_upstream()?.release;

    match compare_releases(&pinned, &upstream)? {
        ReleaseStatus::UpToDate => {
            println!("{} is up to date.", upstream.label());
            Ok(ExitCode::SUCCESS)
        }
        ReleaseStatus::PinnedNewer => {
            println!(
                "{} is newer than latest patched release {}.",
                pinned.label(),
                upstream.version
            );
            Ok(ExitCode::SUCCESS)
        }
        ReleaseStatus::UpdateAvailable => {
            println!(
                "{}",
                change_description(
                    &pinned.label(),
                    &upstream.label(),
                    "checksums",
                )
            );
            Ok(ExitCode::from(STALE_EXIT_CODE))
        }
    }
}

pub fn update(package_dir_arg: Option<&Path>, force: bool) -> Result<()> {
    let directory = package_dir(package_dir_arg, DEFAULT_PACKAGE_DIR)?;
    let release_path = directory.join("release.json");
    let pinned: Release = read_json(&release_path)?;

    eprintln!("Checking Mozilla Firefox release metadata...");
    let Upstream {
        release: upstream,
        metadata,
    } = fetch_upstream()?;
    let status = compare_releases(&pinned, &upstream)?;

    if !force {
        match status {
            ReleaseStatus::UpToDate => {
                eprintln!("{} is already up to date.", upstream.label());
                return Ok(());
            }
            ReleaseStatus::PinnedNewer => {
                eprintln!(
                    "Pinned {} is newer than latest patched release {}; keeping current pin.",
                    pinned.label(),
                    upstream.version
                );
                return Ok(());
            }
            ReleaseStatus::UpdateAvailable => (),
        }
    }

    for source in &upstream.sources {
        curl::head(&source.url).with_context(|| {
            format!("Failed to verify Firefox archive URL {}", source.url)
        })?;
    }

    let description = change_description(
        &pinned.label(),
        &upstream.label(),
        "checksums",
    );
    let notes =
        metadata.release_notes(&pinned.version, &upstream.version)?;
    let description = if notes.is_empty() {
        description
    } else {
        format!("{description}\n\nRelease notes:\n{}", notes.join("\n"))
    };
    let changed = write_json_if_changed(&release_path, &upstream)?;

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

struct Upstream {
    release: Release,
    metadata: ProductDetails,
}

fn fetch_upstream() -> Result<Upstream> {
    let metadata_bytes = curl::get(RELEASES_METADATA_URL)?;
    let metadata = ProductDetails::parse(&metadata_bytes)?;
    let version = metadata.latest_patched_version()?;

    let sums_url =
        format!("{ARCHIVE_RELEASES_ORIGIN}/{version}/SHA256SUMS");
    let sums_bytes = curl::get(&sums_url)?;
    let sums_text = str::from_utf8(&sums_bytes)
        .with_context(|| format!("Invalid UTF-8 in {sums_url}"))?;
    let sources = parse_sha256sums(sums_text, &version)?;

    Ok(Upstream {
        release: Release { version, sources },
        metadata,
    })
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

impl ProductDetails {
    fn parse(raw: &[u8]) -> Result<Self> {
        serde_json::from_slice(raw)
            .context("Failed to parse Mozilla Firefox release metadata")
    }

    fn released_versions(
        &self,
    ) -> impl Iterator<Item = (FirefoxVersion, &str)> {
        self.releases.iter().filter_map(|(release_key, entry)| {
            if !matches!(entry.category.as_str(), "major" | "stability") {
                return None;
            }
            // ESR entries use `category = "stability"` with a non-esr `version`
            // field, so matching the key excludes ESR releases.
            if release_key.strip_prefix("firefox-")
                != Some(entry.version.as_str())
            {
                return None;
            }
            let parsed = FirefoxVersion::parse(&entry.version).ok()?;
            Some((parsed, entry.version.as_str()))
        })
    }

    fn latest_patched_version(&self) -> Result<String> {
        self.released_versions()
            .filter(|(version, _)| version.is_patched())
            .max_by_key(|(version, _)| *version)
            .map(|(_, version)| version.to_owned())
            .context(
                "No patched Firefox release found in Mozilla metadata",
            )
    }

    fn release_notes(
        &self,
        pinned_version: &str,
        upstream_version: &str,
    ) -> Result<Vec<String>> {
        let pinned = FirefoxVersion::parse(pinned_version)?;
        let upstream = FirefoxVersion::parse(upstream_version)?;
        let mut versions: Vec<_> = self
            .released_versions()
            .filter(|(version, _)| {
                *version > pinned && *version <= upstream
            })
            .collect();
        versions.sort_unstable_by_key(|(version, _)| *version);
        Ok(versions
            .into_iter()
            .map(|(_, version)| {
                let url = format!(
                    "{RELEASE_NOTES_ORIGIN}/{LOCALE}/firefox/{version}/releasenotes/"
                );
                format!("- [Firefox {version}]({url})")
            })
            .collect())
    }
}

fn parse_sha256sums(raw: &str, version: &str) -> Result<Vec<Source>> {
    let mut entries = ARCHITECTURES.map(|arch| {
        (
            arch,
            format!("{arch}/{LOCALE}/firefox-{version}.tar.xz"),
            None,
        )
    });

    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        let (digest_hex, relative_path) =
            trimmed.split_once("  ").with_context(|| {
                format!("Malformed SHA256SUMS line: {trimmed:?}")
            })?;
        for (_, expected_path, slot) in &mut entries {
            if relative_path == expected_path {
                ensure!(
                    slot.is_none(),
                    "Duplicate SHA256SUMS entry for {expected_path}"
                );
                let checksum = Checksum::from_str(digest_hex)
                    .with_context(|| {
                        format!(
                            "Invalid SHA256 digest for {expected_path}"
                        )
                    })?;
                *slot = Some(checksum.sri());
            }
        }
    }

    entries
        .into_iter()
        .map(|(arch, relative_path, hash)| {
            let sha256 = hash.with_context(|| {
                format!("Missing SHA256SUMS entry for {relative_path}")
            })?;
            Ok(Source {
                url: format!(
                    "{ARCHIVE_RELEASES_ORIGIN}/{version}/{relative_path}"
                ),
                locale: LOCALE.to_owned(),
                arch: arch.to_owned(),
                sha256,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct FirefoxVersion([u32; 4]);

impl FirefoxVersion {
    fn parse(raw: &str) -> Result<Self> {
        let parts: Vec<&str> = raw.split('.').collect();
        ensure!(
            (2..=4).contains(&parts.len()),
            "Invalid Firefox version {raw:?}"
        );
        let mut numbers = [0_u32; 4];
        for (slot, part) in numbers.iter_mut().zip(parts) {
            ensure!(
                !part.is_empty()
                    && part.bytes().all(|byte| byte.is_ascii_digit())
                    && (part.len() == 1 || !part.starts_with('0')),
                "Invalid component {part:?} in Firefox version {raw:?}"
            );
            *slot = part.parse().with_context(|| {
                format!(
                    "Firefox version component overflows u32 in {raw:?}"
                )
            })?;
        }
        Ok(Self(numbers))
    }

    fn is_patched(self) -> bool {
        let [_, minor, patch, build] = self.0;
        minor > 0 || patch > 0 || build > 0
    }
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
    fn label(&self) -> String {
        format!("{PACKAGE_NAME} {}", self.version)
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::FirefoxVersion;
    use super::ProductDetails;
    use super::Release;
    use super::Source;
    use super::parse_sha256sums;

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

        let metadata = ProductDetails::parse(metadata).unwrap();
        assert_eq!(metadata.latest_patched_version().unwrap(), "161.0.1");
    }

    #[test]
    fn lists_release_notes_between_pinned_and_upstream() {
        let metadata = br#"{
            "releases": {
                "firefox-115.47.0esr": { "category": "stability", "version": "115.47.0" },
                "firefox-161.0.1": { "category": "stability", "version": "161.0.1" },
                "firefox-162.0": { "category": "major", "version": "162.0" },
                "firefox-162.0.1": { "category": "stability", "version": "162.0.1" },
                "firefox-162.0.2": { "category": "stability", "version": "162.0.2" },
                "firefox-162.0.3": { "category": "stability", "version": "162.0.3" },
                "firefox-163.0b1": { "category": "dev", "version": "163.0b1" }
            }
        }"#;
        let metadata = ProductDetails::parse(metadata).unwrap();

        assert_eq!(
            metadata.release_notes("161.0.1", "162.0.3").unwrap(),
            [
                "- [Firefox 162.0](https://www.firefox.com/en-US/firefox/162.0/releasenotes/)".to_owned(),
                "- [Firefox 162.0.1](https://www.firefox.com/en-US/firefox/162.0.1/releasenotes/)".to_owned(),
                "- [Firefox 162.0.2](https://www.firefox.com/en-US/firefox/162.0.2/releasenotes/)".to_owned(),
                "- [Firefox 162.0.3](https://www.firefox.com/en-US/firefox/162.0.3/releasenotes/)".to_owned(),
            ]
        );
        assert_eq!(
            metadata.release_notes("161.0.1", "162.0.1").unwrap(),
            [
                "- [Firefox 162.0](https://www.firefox.com/en-US/firefox/162.0/releasenotes/)".to_owned(),
                "- [Firefox 162.0.1](https://www.firefox.com/en-US/firefox/162.0.1/releasenotes/)".to_owned(),
            ]
        );
        assert_eq!(
            metadata.release_notes("162.0.3", "162.0.3").unwrap(),
            Vec::<String>::new()
        );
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
