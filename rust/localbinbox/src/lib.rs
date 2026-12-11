use fs_err::DirEntry;
use fs_err::read_dir;
use std::io::Result as IoResult;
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
