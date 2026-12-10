use std::fmt;
use std::fs::File;
use std::io;
use std::io::Write;
use std::str::FromStr;

use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use sha2::Digest as _;
use sha2::Sha256;

/// Hashes everything written while forwarding it to the file.
pub struct HashingWriter {
    output: File,
    hasher: Sha256,
}

impl HashingWriter {
    pub fn new(output: File) -> Self {
        Self {
            output,
            hasher: Sha256::new(),
        }
    }

    pub fn finish(self) -> Checksum {
        Checksum(self.hasher.finalize().into())
    }
}

impl Write for HashingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.hasher.update(buf);
        self.output.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Checksum([u8; 32]);

impl Checksum {
    pub fn digest(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    pub fn sri(self) -> String {
        format!("sha256-{}", BASE64.encode(self.0))
    }
}

impl FromStr for Checksum {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        ensure!(
            value.len() == 64,
            "Expected 64 hexadecimal characters, got {}",
            value.len()
        );
        let mut bytes = [0_u8; 32];
        let (pairs, _) = value.as_bytes().as_chunks::<2>();
        for (byte, &[high, low]) in bytes.iter_mut().zip(pairs) {
            *byte =
                (hex_nibble(high, value)? << 4) | hex_nibble(low, value)?;
        }
        Ok(Self(bytes))
    }
}

fn hex_nibble(byte: u8, checksum: &str) -> Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => bail!("Invalid hexadecimal checksum {checksum:?}"),
    }
}

impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use std::io::Write as _;
    use std::str::FromStr as _;

    use super::Checksum;
    use super::HashingWriter;

    #[test]
    fn hashing_writer_digests_what_it_writes() {
        let mut writer = HashingWriter::new(tempfile::tempfile().unwrap());
        writer.write_all(b"linux-").unwrap();
        writer.write_all(b"cachyos").unwrap();

        assert_eq!(writer.finish(), Checksum::digest(b"linux-cachyos"));
    }

    #[test]
    fn converts_hex_checksum_to_nix_sri() {
        let checksum = Checksum::from_str(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        )
        .unwrap();

        assert_eq!(
            checksum.sri(),
            "sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
        );
    }
}
