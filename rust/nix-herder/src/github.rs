use std::str;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use serde::Deserialize;

use crate::curl;
use crate::pin::Source;
use crate::pin::SriHash;

const GITHUB_API_ORIGIN: &str = "https://api.github.com";
const GITHUB_ORIGIN: &str = "https://github.com";
const ISO_DATE_LENGTH: usize = "YYYY-MM-DD".len();
const ISO_YEAR_LENGTH: usize = 4;
const ISO_MONTH_LENGTH: usize = 2;
const ISO_DAY_LENGTH: usize = 2;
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
    pub fn strip_tag(&self, prefix: &str) -> Result<&str> {
        self.tag.strip_prefix(prefix).with_context(|| {
            format!(
                "Release tag {:?} does not start with expected prefix {prefix:?}",
                self.tag
            )
        })
    }

    pub fn asset(&self, name: &str) -> Result<&Asset> {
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
    pub fn digest_sri(&self) -> Result<Option<SriHash>> {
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

pub fn latest_release(owner: &str, repo: &str) -> Result<Release> {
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

pub fn head_commit(owner: &str, repo: &str) -> Result<String> {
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
) -> Result<String> {
    #[derive(Deserialize)]
    struct CommitResponse {
        commit: CommitBody,
    }
    #[derive(Deserialize)]
    struct CommitBody {
        committer: CommitAuthor,
    }
    #[derive(Deserialize)]
    struct CommitAuthor {
        date: String,
    }

    let url = format!(
        "{GITHUB_API_ORIGIN}/repos/{owner}/{repo}/commits/{commit}"
    );
    let body = curl::get_github(&url).with_context(|| {
        format!("Failed to fetch commit {commit} for {owner}/{repo}")
    })?;
    let parsed: CommitResponse = serde_json::from_slice(&body)
        .with_context(|| {
            format!(
                "Failed to parse commit JSON for {owner}/{repo}@{commit}"
            )
        })?;
    let date = parsed
        .commit
        .committer
        .date
        .get(..ISO_DATE_LENGTH)
        .with_context(|| {
            format!(
                "Commit date {:?} is shorter than YYYY-MM-DD",
                parsed.commit.committer.date
            )
        })?;
    ensure!(
        is_iso_date(date),
        "Unexpected commit date format {date:?} for {owner}/{repo}@{commit}"
    );
    Ok(date.to_owned())
}

fn is_iso_date(date: &str) -> bool {
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    year.len() == ISO_YEAR_LENGTH
        && month.len() == ISO_MONTH_LENGTH
        && day.len() == ISO_DAY_LENGTH
        && [year, month, day]
            .into_iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Parses a Git Smart HTTP protocol v0 ref advertisement made of pkt-lines.
fn parse_head_ref(mut body: &[u8]) -> Result<String> {
    while !body.is_empty() {
        let header = body.get(..PKT_LENGTH_BYTES).context(
            "Truncated pkt-line length in git ref advertisement",
        )?;
        let header_text = str::from_utf8(header).context(
            "Non-UTF-8 pkt-line length in git ref advertisement",
        )?;
        let packet_length = usize::from_str_radix(header_text, 16)
            .context(
                "Invalid hex pkt-line length in git ref advertisement",
            )?;
        if packet_length == 0 {
            body = body.get(PKT_LENGTH_BYTES..).unwrap_or_default();
            continue;
        }
        ensure!(
            packet_length >= PKT_LENGTH_BYTES,
            "Invalid pkt-line length {packet_length}"
        );
        let line = body
            .get(PKT_LENGTH_BYTES..packet_length)
            .context("Truncated pkt-line body in git ref advertisement")?;
        body = body.get(packet_length..).unwrap_or_default();
        if line.starts_with(b"#") {
            continue;
        }
        let line =
            line.split(|&byte| byte == b'\0').next().unwrap_or_default();
        let text = str::from_utf8(line)
            .context("Non-UTF-8 ref line in git ref advertisement")?;
        let Some((commit, ref_name)) = text.trim_end().split_once(' ')
        else {
            continue;
        };
        if ref_name == "HEAD" {
            ensure!(
                commit.len() == GIT_SHA1_HEX_LENGTH
                    && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "Invalid HEAD commit OID {commit:?}"
            );
            return Ok(commit.to_owned());
        }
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

    fn pkt_line(line: &str) -> Vec<u8> {
        let mut out =
            format!("{:04x}", line.len() + PKT_LENGTH_BYTES).into_bytes();
        out.extend_from_slice(line.as_bytes());
        out
    }

    #[test]
    fn parses_git_smart_http_head() {
        let mut advertisement = Vec::new();
        advertisement
            .extend_from_slice(&pkt_line("# service=git-upload-pack\n"));
        advertisement.extend_from_slice(b"0000");
        advertisement.extend_from_slice(&pkt_line(
            "4a21819f8de19cd2900dfbaf181513f195b683f7 HEAD\0multi_ack symref=HEAD\n",
        ));
        advertisement.extend_from_slice(&pkt_line(
            "4a21819f8de19cd2900dfbaf181513f195b683f7 refs/heads/main\n",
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
