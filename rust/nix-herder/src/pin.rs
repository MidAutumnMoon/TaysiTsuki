use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use anyhow::ensure;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;

pub const PINS_SCHEMA_VERSION: u32 = 1;
pub const PINS_RELATIVE_PATH: &str = "packages/pins.json";
const SHA256_DIGEST_BYTES: usize = 32;
const SHA256_HEX_LENGTH: usize = SHA256_DIGEST_BYTES * 2;
const SRI_PREFIX: &str = "sha256-";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct SriHash([u8; SHA256_DIGEST_BYTES]);

impl SriHash {
    pub const ZERO: Self = Self([0; SHA256_DIGEST_BYTES]);

    pub fn parse(raw: &str) -> Result<Self> {
        let encoded = raw.strip_prefix(SRI_PREFIX).with_context(|| {
            format!("Expected SRI hash starting with {SRI_PREFIX:?}, got {raw:?}")
        })?;
        let digest = BASE64.decode(encoded).with_context(|| {
            format!("Invalid base64 in SRI hash {raw:?}")
        })?;
        let bytes: [u8; SHA256_DIGEST_BYTES] =
            digest.try_into().map_err(|bad: Vec<u8>| {
                anyhow!(
                    "Expected {SHA256_DIGEST_BYTES}-byte SHA-256 digest in {raw:?}, got {} bytes",
                    bad.len()
                )
            })?;
        Ok(Self(bytes))
    }

    pub fn from_hex(hex: &str) -> Result<Self> {
        ensure!(
            hex.len() == SHA256_HEX_LENGTH,
            "Expected {SHA256_HEX_LENGTH} hexadecimal characters, got {}",
            hex.len()
        );
        let mut digest = [0_u8; SHA256_DIGEST_BYTES];
        let (hex_pairs, _) = hex.as_bytes().as_chunks::<2>();
        for (byte, &[high_nibble, low_nibble]) in
            digest.iter_mut().zip(hex_pairs)
        {
            *byte = (hex_nibble_value(high_nibble, hex)? << 4)
                | hex_nibble_value(low_nibble, hex)?;
        }
        Ok(Self(digest))
    }
}

impl TryFrom<String> for SriHash {
    type Error = String;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        Self::parse(&value).map_err(|error| format!("{error:#}"))
    }
}

impl From<SriHash> for String {
    fn from(hash: SriHash) -> Self {
        format!("{SRI_PREFIX}{}", BASE64.encode(hash.0))
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinFile {
    pub schema_version: u32,
    pub packages: BTreeMap<String, Pin>,
}

impl PinFile {
    pub fn load(path: &Path) -> Result<Self> {
        let file: Self = read_json(path)?;
        ensure!(
            file.schema_version == PINS_SCHEMA_VERSION,
            "Unsupported pins schemaVersion {} in {}, expected {PINS_SCHEMA_VERSION}",
            file.schema_version,
            path.display()
        );
        Ok(file)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub version: String,
    #[serde(rename = "src")]
    pub source: Source,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hashes: BTreeMap<String, SriHash>,
}

impl Pin {
    pub fn url(version: &str, url: &str, hash: SriHash) -> Self {
        Self {
            version: version.to_owned(),
            source: Source::Url {
                url: url.to_owned(),
                hash,
            },
            hashes: BTreeMap::new(),
        }
    }

    pub fn github_tag(
        version: &str,
        owner: &str,
        repo: &str,
        tag: &str,
        hash: SriHash,
    ) -> Self {
        Self {
            version: version.to_owned(),
            source: Source::Github {
                owner: owner.to_owned(),
                repo: repo.to_owned(),
                rev: None,
                tag: Some(tag.to_owned()),
                hash,
            },
            hashes: BTreeMap::new(),
        }
    }

    pub fn github_commit(
        version: &str,
        owner: &str,
        repo: &str,
        commit: &str,
        hash: SriHash,
    ) -> Self {
        Self {
            version: version.to_owned(),
            source: Source::Github {
                owner: owner.to_owned(),
                repo: repo.to_owned(),
                rev: Some(commit.to_owned()),
                tag: None,
                hash,
            },
            hashes: BTreeMap::new(),
        }
    }

    pub fn commit(&self) -> Option<&str> {
        match &self.source {
            Source::Github { rev, .. } => rev.as_deref(),
            Source::Url { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "fetcher", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Source {
    Url {
        url: String,
        hash: SriHash,
    },
    Github {
        owner: String,
        repo: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tag: Option<String>,
        hash: SriHash,
    },
}

pub fn read_json<T>(path: &Path) -> Result<T>
where
    T: DeserializeOwned,
{
    let raw = fs_err::read(path)?;
    serde_json::from_slice(&raw)
        .with_context(|| format!("Failed to parse {}", path.display()))
}

pub fn to_pretty_json_bytes<T>(value: &T) -> Result<Vec<u8>>
where
    T: Serialize,
{
    let mut bytes = serde_json::to_vec_pretty(value)
        .context("Failed to serialize JSON")?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub fn write_atomic(path: &Path, content: &[u8]) -> Result<bool> {
    if fs_err::read(path).is_ok_and(|current| current == content) {
        return Ok(false);
    }
    let parent = path
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temp_file =
        NamedTempFile::new_in(parent).with_context(|| {
            format!("Failed to create temp file in {}", parent.display())
        })?;
    temp_file.write_all(content).with_context(|| {
        format!("Failed to write temp file for {}", path.display())
    })?;
    temp_file.as_file().sync_all().with_context(|| {
        format!("Failed to sync temp file for {}", path.display())
    })?;
    temp_file
        .persist(path)
        .map_err(|persist_error| persist_error.error)
        .with_context(|| {
            format!("Failed to persist {}", path.display())
        })?;
    Ok(true)
}

fn hex_nibble_value(ascii_hex: u8, hex: &str) -> Result<u8> {
    match ascii_hex {
        b'0'..=b'9' => Ok(ascii_hex - b'0'),
        b'a'..=b'f' => Ok(ascii_hex - b'a' + 10),
        b'A'..=b'F' => Ok(ascii_hex - b'A' + 10),
        _ => bail!("Invalid hexadecimal checksum {hex:?}"),
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::SriHash;

    #[test]
    fn converts_hex_checksum_to_nix_sri() {
        let hash = SriHash::from_hex(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        )
        .unwrap();
        let sri = "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
        assert_eq!(String::from(hash), sri);
        assert_eq!(SriHash::parse(sri).unwrap(), hash);
    }
}
