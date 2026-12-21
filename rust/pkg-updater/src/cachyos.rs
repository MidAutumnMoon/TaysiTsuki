use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;
use std::str;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use serde::Deserialize;
use serde::Serialize;

use crate::STALE_EXIT_CODE;
use crate::change_description;
use crate::curl;
use crate::package_dir;
use crate::read_json;
use crate::sha256_hex_to_sri;
use crate::write_json_if_changed;

const PACKAGE_NAME: &str = "linux-cachyos";
pub const DEFAULT_PACKAGE_DIR: &str = "packages/cachyos";
const RELEASE_FILE: &str = "release.json";
const REPOSITORY: &str = "cachyos-v3";
const ARCHITECTURE: &str = "x86_64_v3";
const MIRROR_ORIGIN: &str = "https://cdn77.cachyos.org";
const MAX_METADATA_BYTES: u64 = 16 * 1024 * 1024;

pub fn check(package_dir_arg: Option<&Path>) -> Result<ExitCode> {
    let directory = package_dir(package_dir_arg, DEFAULT_PACKAGE_DIR)?;
    let pinned: Release = read_json(&directory.join(RELEASE_FILE))?;
    let upstream = fetch_upstream()?;

    if pinned == upstream {
        println!("{} is up to date.", upstream.label());
        Ok(ExitCode::SUCCESS)
    } else {
        println!(
            "{}",
            change_description(
                &pinned.label(),
                &upstream.label(),
                "package",
            )
        );
        Ok(ExitCode::from(STALE_EXIT_CODE))
    }
}

pub fn update(package_dir_arg: Option<&Path>, force: bool) -> Result<()> {
    let directory = package_dir(package_dir_arg, DEFAULT_PACKAGE_DIR)?;
    let release_path = directory.join(RELEASE_FILE);
    let pinned: Release = read_json(&release_path)?;

    eprintln!("Checking the {REPOSITORY} repository...");
    let upstream = fetch_upstream()?;

    if !force && pinned == upstream {
        eprintln!("{} is already up to date.", upstream.label());
        return Ok(());
    }

    let change_summary =
        change_description(&pinned.label(), &upstream.label(), "package");

    if write_json_if_changed(&release_path, &upstream)? {
        eprintln!(
            "Pinned {} (module directory {}).",
            upstream.label(),
            upstream.mod_dir_version,
        );
        println!("## CachyOS kernel\n\n{change_summary}");
    } else {
        eprintln!(
            "Regenerated files are unchanged for {}.",
            upstream.label()
        );
    }

    Ok(())
}

fn fetch_upstream() -> Result<Release> {
    let url = format!(
        "{MIRROR_ORIGIN}/repo/{ARCHITECTURE}/{REPOSITORY}/{REPOSITORY}.files"
    );
    let bytes = curl::get(&url)?;
    select_kernel(&bytes, &url)
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Release {
    package_version: String,
    mod_dir_version: String,
    filename: String,
    hash: String,
}

impl Release {
    fn label(&self) -> String {
        format!("{PACKAGE_NAME} {}", self.package_version)
    }
}

#[derive(Debug, Eq, PartialEq)]
struct PackageDescription {
    name: String,
    version: String,
    architecture: String,
    filename: String,
    hash: String,
}

enum RepositoryEntry<'path> {
    Description(&'path str),
    Files(&'path str),
}

fn classify_repository_entry(path: &Path) -> Option<RepositoryEntry<'_>> {
    let path_text = path.to_str()?;
    let relative_path = path_text.strip_prefix("./").unwrap_or(path_text);
    let (directory, entry_name) = relative_path.split_once('/')?;
    if directory.is_empty() || directory == "." || directory == ".." {
        return None;
    }
    match entry_name {
        "desc" => Some(RepositoryEntry::Description(directory)),
        "files" => Some(RepositoryEntry::Files(directory)),
        _ => None,
    }
}

/// Select and validate the pinned kernel from a pacman `.files` archive.
///
/// `<dir>/files` typically precedes `<dir>/desc`, so candidate `files` entries are
/// buffered by directory name and parsed once `PACKAGE_NAME` is matched.
fn select_kernel(bytes: &[u8], url: &str) -> Result<Release> {
    let tar_bytes = decompress_zstd(bytes)
        .with_context(|| format!("Failed to decompress {url}"))?;
    let mut archive = tar::Archive::new(tar_bytes.as_slice());
    let mut kernel_entry: Option<(String, PackageDescription)> = None;
    let mut files_by_directory: BTreeMap<String, Vec<u8>> =
        BTreeMap::new();

    for entry in archive.entries().with_context(|| {
        format!("Failed to read archive index from {url}")
    })? {
        let mut entry = entry.with_context(|| {
            format!("Failed to read an entry from {url}")
        })?;
        let entry_path = entry
            .path()
            .with_context(|| format!("Invalid path in {url}"))?
            .into_owned();
        match classify_repository_entry(&entry_path) {
            Some(RepositoryEntry::Description(directory)) => {
                let metadata_bytes =
                    read_archive_metadata(&mut entry, &entry_path)?;
                let description =
                    parse_package_description(&metadata_bytes)
                        .with_context(|| {
                            format!("Invalid {}", entry_path.display())
                        })?;
                if description.name == PACKAGE_NAME {
                    ensure!(
                        kernel_entry.is_none(),
                        "Duplicate {PACKAGE_NAME} in {url}"
                    );
                    ensure!(
                        description.architecture == ARCHITECTURE,
                        "The {REPOSITORY} repository lists architecture {} for {}, expected {ARCHITECTURE}",
                        description.architecture,
                        description.name
                    );
                    kernel_entry =
                        Some((directory.to_owned(), description));
                }
            }
            Some(RepositoryEntry::Files(directory))
                if directory.starts_with(PACKAGE_NAME) =>
            {
                let metadata_bytes =
                    read_archive_metadata(&mut entry, &entry_path)?;
                let previous = files_by_directory
                    .insert(directory.to_owned(), metadata_bytes);
                ensure!(
                    previous.is_none(),
                    "Duplicate {} in {url}",
                    entry_path.display()
                );
            }
            _ => (),
        }
    }

    let (kernel_directory, description) = kernel_entry.with_context(|| {
        format!(
            "{PACKAGE_NAME} is missing from the {REPOSITORY} repository database"
        )
    })?;
    let files_bytes =
        files_by_directory.remove(&kernel_directory).with_context(
            || format!("Missing {kernel_directory}/files in {url}"),
        )?;
    let mod_dir_version = parse_module_directory(&files_bytes)
        .with_context(|| {
            format!("Invalid {kernel_directory}/files in {url}")
        })?;

    Ok(Release {
        package_version: description.version,
        mod_dir_version,
        filename: description.filename,
        hash: description.hash,
    })
}

fn decompress_zstd(mut remaining: &[u8]) -> Result<Vec<u8>> {
    use ruzstd::decoding::StreamingDecoder;

    let mut decompressed = Vec::new();
    while !remaining.is_empty() {
        let mut decoder = StreamingDecoder::new(remaining)?;
        decoder.read_to_end(&mut decompressed)?;
        remaining = decoder.into_inner();
    }
    Ok(decompressed)
}

fn parse_package_description(bytes: &[u8]) -> Result<PackageDescription> {
    let content = str::from_utf8(bytes)
        .context("Repository desc is not valid UTF-8")?
        .trim_end_matches('\n');
    let mut name = None;
    let mut version = None;
    let mut architecture = None;
    let mut filename = None;
    let mut checksum = None;

    for block in content.split("\n\n") {
        let Some((header, value)) = block.split_once('\n') else {
            continue;
        };
        let Some(field) = header
            .strip_prefix('%')
            .and_then(|field| field.strip_suffix('%'))
        else {
            bail!("Malformed field header {header:?} in repository desc");
        };
        let target_field = match field {
            "ARCH" => &mut architecture,
            "FILENAME" => &mut filename,
            "NAME" => &mut name,
            "SHA256SUM" => &mut checksum,
            "VERSION" => &mut version,
            _ => continue,
        };
        assign_description_field(target_field, field, value)?;
    }

    let name = name.context("Repository desc has no %NAME%")?;
    let checksum_hex =
        checksum.context("Repository desc has no %SHA256SUM%")?;
    let hash = sha256_hex_to_sri(&checksum_hex)
        .with_context(|| format!("Invalid %SHA256SUM% for {name}"))?;
    Ok(PackageDescription {
        name,
        hash,
        version: version.context("Repository desc has no %VERSION%")?,
        architecture: architecture
            .context("Repository desc has no %ARCH%")?,
        filename: filename.context("Repository desc has no %FILENAME%")?,
    })
}

fn parse_module_directory(bytes: &[u8]) -> Result<String> {
    let content = str::from_utf8(bytes)
        .context("Repository files list is not valid UTF-8")?;
    let mut module_directories = content.lines().filter_map(|line| {
        let module_directory = line
            .strip_prefix("usr/lib/modules/")?
            .strip_suffix("/vmlinuz")?;
        (!module_directory.is_empty() && !module_directory.contains('/'))
            .then_some(module_directory)
    });
    let module_directory = module_directories.next().context(
        "No usr/lib/modules/<ver>/vmlinuz in repository files list",
    )?;
    ensure!(
        module_directories.next().is_none(),
        "Multiple vmlinuz entries in repository files list"
    );
    Ok(module_directory.to_owned())
}

fn assign_description_field(
    slot: &mut Option<String>,
    field: &str,
    value: &str,
) -> Result<()> {
    ensure!(
        !value.is_empty() && !value.contains('\n'),
        "Invalid %{field}% value in repository desc"
    );
    ensure!(slot.is_none(), "Duplicate %{field}% in repository desc");
    *slot = Some(value.to_owned());
    Ok(())
}

fn read_archive_metadata<Reader>(
    entry: &mut tar::Entry<'_, Reader>,
    path: &Path,
) -> Result<Vec<u8>>
where
    Reader: Read,
{
    ensure!(
        entry.size() <= MAX_METADATA_BYTES,
        "Archive metadata {} is unexpectedly large ({} bytes)",
        path.display(),
        entry.size()
    );
    let capacity = usize::try_from(entry.size())
        .context("Archive metadata size does not fit in memory")?;
    let mut bytes = Vec::with_capacity(capacity);
    entry.read_to_end(&mut bytes).with_context(|| {
        format!("Failed to read {} from archive", path.display())
    })?;
    Ok(bytes)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::Release;
    use super::select_kernel;

    const KERNEL_SHA256: &str =
        "30752798fc22ea3674be9acde965f63153a739bd93653998b29c90598931db7e";
    const KERNEL_SRI: &str =
        "sha256-MHUnmPwi6jZ0vprN6WX2MVOnOb2TZTmYspyQWYkx234=";

    fn package_description(
        name: &str,
        version: &str,
        filename: &str,
    ) -> String {
        format!(
            "%FILENAME%\n{filename}\n\n\
             %NAME%\n{name}\n\n\
             %VERSION%\n{version}\n\n\
             %PROVIDES%\nWIREGUARD-MODULE\nKSMBD-MODULE\n\n\
             %SHA256SUM%\n{KERNEL_SHA256}\n\n\
             %ARCH%\nx86_64_v3\n"
        )
    }

    fn repository_archive(entries: &[(&str, &str)]) -> Vec<u8> {
        use ruzstd::encoding;
        use ruzstd::encoding::CompressionLevel;

        let mut builder = tar::Builder::new(Vec::new());
        for (path, content) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(u64::try_from(content.len()).unwrap());
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, path, content.as_bytes())
                .unwrap();
        }
        let tar_bytes = builder.into_inner().unwrap();
        encoding::compress_to_vec(
            tar_bytes.as_slice(),
            CompressionLevel::Fastest,
        )
    }

    #[test]
    fn selects_kernel_from_files_archive() {
        // Real pacman .files archives list `<dir>/files` before `<dir>/desc`.
        let other_desc = package_description(
            "some-other-pkg",
            "1-1",
            "some-other-pkg-1-1-x86_64_v3.pkg.tar.zst",
        );
        let headers_desc = package_description(
            "linux-cachyos-headers",
            "7.3.8-1",
            "linux-cachyos-headers-7.3.8-1-x86_64_v3.pkg.tar.zst",
        );
        let kernel_desc = package_description(
            "linux-cachyos",
            "7.3.8-1",
            "linux-cachyos-7.3.8-1-x86_64_v3.pkg.tar.zst",
        );
        let headers_files = "%FILES%\n\
             usr/lib/modules/7.3.8-1-cachyos/build/.config\n";
        let kernel_files = "%FILES%\n\
             usr/\n\
             usr/lib/modules/7.3.8-1-cachyos/modules.order\n\
             usr/lib/modules/7.3.8-1-cachyos/vmlinuz\n";

        let bytes = repository_archive(&[
            ("some-other-pkg-1-1/desc", &other_desc),
            ("linux-cachyos-headers-7.3.8-1/files", headers_files),
            ("linux-cachyos-headers-7.3.8-1/desc", &headers_desc),
            ("linux-cachyos-7.3.8-1/files", kernel_files),
            ("linux-cachyos-7.3.8-1/desc", &kernel_desc),
        ]);

        assert_eq!(
            select_kernel(&bytes, "test://files").unwrap(),
            Release {
                package_version: "7.3.8-1".to_owned(),
                mod_dir_version: "7.3.8-1-cachyos".to_owned(),
                filename: "linux-cachyos-7.3.8-1-x86_64_v3.pkg.tar.zst"
                    .to_owned(),
                hash: KERNEL_SRI.to_owned(),
            }
        );

        let mut with_trailing_byte = bytes;
        with_trailing_byte.push(0);
        select_kernel(&with_trailing_byte, "test://trailing").unwrap_err();
    }
}
