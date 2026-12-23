use fs_err::DirEntry;
use fs_err::read_dir;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io::Result as IoResult;
use std::os::unix::ffi::OsStringExt as _;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
use itertools::Itertools as _;
use tap::Pipe as _;

#[expect(clippy::missing_errors_doc, reason = "Don't care")]
pub fn collect_read_dir(toplevel: &Path) -> Result<Vec<PathBuf>> {
    read_dir(toplevel)?
        .collect::<IoResult<Vec<_>>>()?
        .iter()
        .map(DirEntry::path)
        // TODO: ensure relative before join?
        .map(|path| toplevel.join(path))
        .sorted()
        .collect_vec()
        .pipe(Ok)
}

/// Whether `name` contains a par2cmdline wildcard (`*` or `?`).
pub fn has_par2_wildcard(name: &OsStr) -> bool {
    name.as_encoded_bytes()
        .iter()
        .copied()
        .any(|byte| matches!(byte, b'*' | b'?'))
}

/// Percent-escapes `%`, `*` and `?` for par2cmdline.
pub fn escape_par2_name(name: &OsStr) -> OsString {
    let mut escaped = Vec::with_capacity(name.as_encoded_bytes().len());
    for &byte in name.as_encoded_bytes() {
        match byte {
            b'%' => escaped.extend_from_slice(b"%25"),
            b'*' => escaped.extend_from_slice(b"%2A"),
            b'?' => escaped.extend_from_slice(b"%3F"),
            _ => escaped.push(byte),
        }
    }
    OsString::from_vec(escaped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_wildcards_and_percent() {
        assert_eq!(
            escape_par2_name(OsStr::new("hello?*%.7z")),
            OsString::from("hello%3F%2A%25.7z"),
        );
    }
}
