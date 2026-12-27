use std::str;

use anyhow::Context as _;
use anyhow::bail;
use anyhow::ensure;
use serde::Deserialize;

use crate::curl;
use crate::pin::Source;
use crate::pin::SriHash;

const GITHUB_API_ORIGIN: &str = "https://api.github.com";
const GITHUB_ORIGIN: &str = "https://github.com";
const PKT_LENGTH_BYTES: usize = 4;
const GIT_SHA1_HEX_LENGTH: usize = 40;

#[derive(Debug, Deserialize)]
pub struct Release {
    #[serde(skip)]
    pub owner: String,
    #[serde(skip)]
    pub repo: String,
    #[serde(rename = "tag_name")]
    pub tag: String,
    pub html_url: String,
    pub assets: Vec<Asset>,
}

impl Release {
    pub fn strip_tag(&self, prefix: &str) -> anyhow::Result<&str> {
        self.tag.strip_prefix(prefix).with_context(|| {
            format!(
                "Release tag {:?} does not start with expected prefix {prefix:?}",
                self.tag
            )
        })
    }

    pub fn asset(&self, name: &str) -> anyhow::Result<&Asset> {
        self.assets
            .iter()
            .find(|asset| asset.name == name)
            .with_context(|| {
                format!("Release {} has no asset named {name:?}", self.tag)
            })
    }
}

#[derive(Debug, Deserialize)]
pub struct Asset {
    pub name: String,
    #[serde(rename = "browser_download_url")]
    pub url: String,
    pub digest: Option<String>,
}

impl Asset {
    pub fn digest_sri(&self) -> anyhow::Result<Option<SriHash>> {
        let Some(digest) = &self.digest else {
            return Ok(None);
        };
        let hex = digest.strip_prefix("sha256:").with_context(|| {
            format!(
                "Unsupported digest format {digest:?} for asset {}",
                self.name
            )
        })?;
        SriHash::from_hex(hex).map(Some).with_context(|| {
            format!("Invalid SHA-256 digest for asset {}", self.name)
        })
    }
}

pub fn compare_url(old: &Source, new: &Source) -> Option<String> {
    let (old_owner, old_repo, old_ref) = source_ref(old)?;
    let (new_owner, new_repo, new_ref) = source_ref(new)?;
    (old_owner == new_owner && old_repo == new_repo && old_ref != new_ref)
        .then(|| {
            format!(
                "{GITHUB_ORIGIN}/{new_owner}/{new_repo}/compare/{old_ref}...{new_ref}"
            )
        })
}

fn source_ref(source: &Source) -> Option<(&str, &str, &str)> {
    match source {
        Source::Github {
            owner,
            repo,
            rev,
            tag,
            ..
        } => Some((
            owner.as_str(),
            repo.as_str(),
            tag.as_deref().or(rev.as_deref())?,
        )),
        Source::Url { url, .. } => {
            let path =
                url.strip_prefix(GITHUB_ORIGIN)?.strip_prefix('/')?;
            let (owner, after_owner) = path.split_once('/')?;
            let (repo, tag_and_asset) =
                after_owner.split_once("/releases/download/")?;
            let (tag, asset) = tag_and_asset.rsplit_once('/')?;
            (!owner.is_empty()
                && !repo.is_empty()
                && !repo.contains('/')
                && !tag.is_empty()
                && !asset.is_empty())
            .then_some((owner, repo, tag))
        }
    }
}

pub fn latest_release(owner: &str, repo: &str) -> anyhow::Result<Release> {
    let url = format!(
        "{GITHUB_API_ORIGIN}/repos/{owner}/{repo}/releases/latest"
    );
    let body = curl::get_github(&url).with_context(|| {
        format!("Failed to fetch latest release for {owner}/{repo}")
    })?;
    let mut release: Release = serde_json::from_slice(&body)
        .with_context(|| {
            format!(
                "Failed to parse latest release JSON for {owner}/{repo}"
            )
        })?;
    owner.clone_into(&mut release.owner);
    repo.clone_into(&mut release.repo);
    Ok(release)
}

pub fn head_commit(owner: &str, repo: &str) -> anyhow::Result<String> {
    let url = format!(
        "{GITHUB_ORIGIN}/{owner}/{repo}.git/info/refs?service=git-upload-pack"
    );
    let body = curl::get(&url).with_context(|| {
        format!("Failed to fetch git refs for {owner}/{repo}")
    })?;
    parse_head_ref(&body).with_context(|| {
        format!("Failed to find HEAD in git refs for {owner}/{repo}")
    })
}

pub fn commit_date(
    owner: &str,
    repo: &str,
    commit: &str,
) -> anyhow::Result<String> {
    use serde_json::Value;
    use time::OffsetDateTime;
    use time::UtcOffset;
    use time::format_description::well_known::Rfc3339;

    let url = format!(
        "{GITHUB_API_ORIGIN}/repos/{owner}/{repo}/commits/{commit}"
    );
    let body = curl::get_github(&url).with_context(|| {
        format!("Failed to fetch commit {commit} for {owner}/{repo}")
    })?;
    let parsed: Value =
        serde_json::from_slice(&body).with_context(|| {
            format!(
                "Failed to parse commit JSON for {owner}/{repo}@{commit}"
            )
        })?;
    let raw_date = parsed
        .pointer("/commit/committer/date")
        .and_then(Value::as_str)
        .with_context(|| {
            format!(
                "Commit JSON missing /commit/committer/date for {owner}/{repo}@{commit}"
            )
        })?;
    let timestamp =
        OffsetDateTime::parse(raw_date, &Rfc3339).with_context(|| {
            format!(
                "Unexpected commit date format {raw_date:?} for {owner}/{repo}@{commit}"
            )
        })?;
    Ok(timestamp.to_offset(UtcOffset::UTC).date().to_string())
}

/// Parses a Git Smart HTTP protocol v0 ref advertisement made of pkt-lines.
fn parse_head_ref(mut body: &[u8]) -> anyhow::Result<String> {
    const FLUSH_PACKET_LENGTH: usize = 0;

    while !body.is_empty() {
        let (header, remaining) =
            body.split_first_chunk::<PKT_LENGTH_BYTES>().context(
                "Truncated pkt-line length in git ref advertisement",
            )?;
        let mut packet_length = 0_usize;
        for &byte in header {
            let digit = (byte as char).to_digit(16).context(
                "Invalid hex pkt-line length in git ref advertisement",
            )?;
            packet_length = packet_length * 16 + digit as usize;
        }
        let payload_length = match packet_length {
            FLUSH_PACKET_LENGTH => {
                body = remaining;
                continue;
            }
            PKT_LENGTH_BYTES.. => packet_length - PKT_LENGTH_BYTES,
            1..PKT_LENGTH_BYTES => {
                bail!("Invalid pkt-line length {packet_length}");
            }
        };
        let (payload, remaining) = remaining
            .split_at_checked(payload_length)
            .context("Truncated pkt-line body in git ref advertisement")?;
        body = remaining;
        if payload.starts_with(b"#") {
            continue;
        }
        let ref_entry = payload
            .split_once(|&byte| byte == b'\0')
            .map_or(payload, |(entry, _)| entry)
            .trim_ascii_end();
        let Some((commit, b"HEAD")) =
            ref_entry.split_once(|&byte| byte == b' ')
        else {
            continue;
        };
        ensure!(
            commit.len() == GIT_SHA1_HEX_LENGTH
                && commit.iter().all(u8::is_ascii_hexdigit),
            "Invalid HEAD commit OID {:?}",
            String::from_utf8_lossy(commit)
        );
        return Ok(str::from_utf8(commit)?.to_owned());
    }
    bail!("HEAD ref missing from advertisement")
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::PKT_LENGTH_BYTES;
    use super::compare_url;
    use super::parse_head_ref;
    use crate::pin::Source;
    use crate::pin::SriHash;

    fn pkt_line(line: &[u8]) -> Vec<u8> {
        let mut packet =
            format!("{:04x}", line.len() + PKT_LENGTH_BYTES).into_bytes();
        packet.extend_from_slice(line);
        packet
    }

    #[test]
    fn parses_git_smart_http_head() {
        let mut advertisement = Vec::new();
        advertisement
            .extend_from_slice(&pkt_line(b"# service=git-upload-pack\n"));
        advertisement.extend_from_slice(b"0000");
        advertisement.extend_from_slice(&pkt_line(
            b"4a21819f8de19cd2900dfbaf181513f195b683f7 HEAD\0multi_ack symref=HEAD\n",
        ));
        advertisement.extend_from_slice(&pkt_line(
            b"4a21819f8de19cd2900dfbaf181513f195b683f7 refs/heads/main\n",
        ));
        advertisement.extend_from_slice(b"0000");

        assert_eq!(
            parse_head_ref(&advertisement).unwrap(),
            "4a21819f8de19cd2900dfbaf181513f195b683f7"
        );
    }

    #[test]
    fn parses_release_url_for_compare() {
        let url_source = |url: &str| Source::Url {
            url: url.to_owned(),
            hash: SriHash::ZERO,
        };

        assert_eq!(
            compare_url(
                &url_source(
                    "https://github.com/HyNetworks/hysteria/releases/download/app/v2.14.0/hysteria"
                ),
                &url_source(
                    "https://github.com/HyNetworks/hysteria/releases/download/app/v2.14.1/hysteria"
                )
            )
            .as_deref(),
            Some(
                "https://github.com/HyNetworks/hysteria/compare/app/v2.14.0...app/v2.14.1"
            )
        );
        assert_eq!(
            compare_url(
                &url_source(
                    "https://github.com/owner/repo/extra/releases/download/v1/asset"
                ),
                &url_source(
                    "https://github.com/owner/repo/extra/releases/download/v2/asset"
                )
            ),
            None
        );
        assert_eq!(
            compare_url(
                &url_source(
                    "https://example.com/owner/repo/releases/download/v1/asset"
                ),
                &url_source(
                    "https://example.com/owner/repo/releases/download/v2/asset"
                )
            ),
            None
        );
    }
}
