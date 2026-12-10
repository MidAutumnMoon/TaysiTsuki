use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Read;
use std::io::Write as _;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::bail;
use anyhow::ensure;
use serde::Deserialize;
use serde::Serialize;
use tempfile::NamedTempFile;

use crate::STALE_EXIT_CODE;
use crate::change_description;
use crate::checksum::Checksum;
use crate::curl;
use crate::package_dir;
use crate::read_json;
use crate::render_json;
use crate::write_json_if_changed;

const PACKAGE_NAME: &str = "linux-cachyos";
const DEFAULT_PACKAGE_DIR: &str = "packages/cachyos";
const REPOSITORY: &str = "cachyos-v3";
const ARCHITECTURE: &str = "x86_64_v3";
const MIRROR_ORIGIN: &str = "https://cdn77.cachyos.org";
const MAX_ARCHIVE_METADATA_SIZE: u64 = 4 * 1024 * 1024;

#[derive(clap::Args)]
#[derive(Debug)]
pub struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
#[derive(Debug)]
#[expect(
    clippy::doc_markdown,
    reason = "Clap renders these comments as plain text"
)]
enum Command {
    /// Check whether the pinned CachyOS kernel is current.
    ///
    /// Exits 3 when the pinned release is stale.
    Check {
        /// Package directory. Defaults to packages/cachyos in this worktree.
        #[arg(long, value_name = "DIR")]
        package_dir: Option<PathBuf>,
    },

    /// Download and pin the current CachyOS kernel and headers.
    Update {
        /// Package directory. Defaults to packages/cachyos in this worktree.
        #[arg(long, value_name = "DIR")]
        package_dir: Option<PathBuf>,

        /// Regenerate the pin even when upstream metadata is unchanged.
        #[arg(long)]
        force: bool,
    },

    /// Convert a Linux kernel `.config` to a JSON object.
    GenConfig {
        /// Kernel .config path, or - for standard input.
        #[arg(value_name = "CONFIG")]
        input: PathBuf,

        /// Output path, or - for standard output.
        #[arg(long, short, default_value = "-", value_name = "OUTPUT")]
        output: PathBuf,
    },
}

pub fn run(args: Args) -> Result<ExitCode> {
    match args.command {
        Command::Check { package_dir } => check(package_dir.as_deref()),
        Command::Update { package_dir, force } => {
            update(package_dir.as_deref(), force)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::GenConfig { input, output } => {
            generate_config(&input, &output)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn check(package_dir_arg: Option<&Path>) -> Result<ExitCode> {
    let directory = package_dir(package_dir_arg, DEFAULT_PACKAGE_DIR)?;
    let pinned: Release = read_json(&directory.join("release.json"))?;
    let upstream = fetch_upstream()?;

    if pinned.matches_upstream(&upstream) {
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

fn update(package_dir_arg: Option<&Path>, force: bool) -> Result<()> {
    let directory = package_dir(package_dir_arg, DEFAULT_PACKAGE_DIR)?;
    let release_path = directory.join("release.json");
    let config_path = directory.join("config.json");
    let pinned: Release = read_json(&release_path)?;

    eprintln!("Checking the {REPOSITORY} repository database...");
    let upstream = fetch_upstream()?;
    if !force && pinned.matches_upstream(&upstream) {
        eprintln!("{} is already up to date.", upstream.label());
        return Ok(());
    }

    let description =
        change_description(&pinned.label(), &upstream.label(), "package");
    let (release, config) = resolve_release(upstream)?;

    let config_changed = write_json_if_changed(&config_path, &config)?;
    let release_changed = write_json_if_changed(&release_path, &release)?;

    if config_changed || release_changed {
        eprintln!(
            "Pinned {} ({} config options, module directory {}).",
            release.label(),
            config.len(),
            release.mod_dir_version,
        );
        println!("## CachyOS kernel\n\n{description}");
    } else {
        eprintln!(
            "Regenerated files are unchanged for {}.",
            release.label()
        );
    }

    Ok(())
}

fn generate_config(input: &Path, output: &Path) -> Result<()> {
    let raw = if input == Path::new("-") {
        let mut raw = Vec::new();
        io::stdin()
            .lock()
            .read_to_end(&mut raw)
            .context("Failed to read kernel config from standard input")?;
        raw
    } else {
        fs::read(input).with_context(|| {
            format!("Failed to read {}", input.display())
        })?
    };
    let config = parse_kernel_config(&raw)?;
    let rendered = render_json(&config)?;

    let output_name = if output == Path::new("-") {
        io::stdout().lock().write_all(rendered.as_bytes()).context(
            "Failed to write generated config to standard output",
        )?;
        "stdout".to_owned()
    } else {
        fs::write(output, rendered).with_context(|| {
            format!("Failed to write {}", output.display())
        })?;
        output.display().to_string()
    };

    eprintln!("Generated {} options -> {output_name}", config.len());
    eprintln!("Input .config sha256: {}", Checksum::digest(&raw));
    Ok(())
}

struct UpstreamRelease {
    version: String,
    package_version: String,
    kernel: Package,
    headers: Package,
}

impl UpstreamRelease {
    fn label(&self) -> String {
        format!("{PACKAGE_NAME} {}", self.package_version)
    }
}

/// Download the pacman repository database of the mirror, which describes
/// exactly the packages the mirror currently serves, and select the pinned
/// kernel and its headers from it.
fn fetch_upstream() -> Result<UpstreamRelease> {
    let url = format!(
        "{MIRROR_ORIGIN}/repo/{ARCHITECTURE}/{REPOSITORY}/{REPOSITORY}.db"
    );
    let bytes = curl::get(&url)?;
    let (kernel, headers) = select_kernel_and_headers(&bytes, &url)?;
    ensure!(
        kernel.version == headers.version,
        "CachyOS kernel and headers versions differ: {} vs {}",
        kernel.version,
        headers.version
    );

    let package_version = kernel.version.clone();
    let version = kernel_version(&package_version)?.to_owned();
    let kernel = kernel.into_package()?;
    let headers = headers.into_package()?;
    Ok(UpstreamRelease {
        version,
        package_version,
        kernel,
        headers,
    })
}

/// A package entry of the mirror's pacman repository database.
#[derive(Debug)]
struct RepoPackage {
    name: String,
    version: String,
    architecture: String,
    file_name: String,
    checksum: Checksum,
}

impl RepoPackage {
    fn into_package(self) -> Result<Package> {
        ensure!(
            self.architecture == ARCHITECTURE,
            "The {REPOSITORY} repository lists architecture {} for {}, expected {ARCHITECTURE}",
            self.architecture,
            self.name
        );
        Ok(Package {
            name: self.name,
            url: format!(
                "{MIRROR_ORIGIN}/repo/{ARCHITECTURE}/{REPOSITORY}/{}",
                self.file_name
            ),
            hash: self.checksum.sri(),
        })
    }
}

/// Select the pinned kernel and its headers from a pacman repository
/// database.
fn select_kernel_and_headers(
    bytes: &[u8],
    url: &str,
) -> Result<(RepoPackage, RepoPackage)> {
    let headers_name = format!("{PACKAGE_NAME}-headers");
    let decoder = zstd::stream::read::Decoder::new(bytes)
        .with_context(|| format!("Failed to decompress {url}"))?;
    let mut archive = tar::Archive::new(decoder);
    let mut kernel = None;
    let mut headers = None;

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
        let parts = archive_components(&entry_path)?;
        if !matches!(parts.as_slice(), [_, name] if *name == "desc") {
            continue;
        }
        let raw = read_archive_metadata(&mut entry, &entry_path)?;
        let package = parse_repo_desc(&raw).with_context(|| {
            format!("Invalid {}", entry_path.display())
        })?;
        match package.name.as_str() {
            PACKAGE_NAME => {
                ensure!(
                    kernel.is_none(),
                    "Duplicate {PACKAGE_NAME} in {url}"
                );
                kernel = Some(package);
            }
            name if name == headers_name => {
                ensure!(
                    headers.is_none(),
                    "Duplicate {headers_name} in {url}"
                );
                headers = Some(package);
            }
            _ => (),
        }
    }

    Ok((
        kernel.with_context(|| {
            format!(
                "{PACKAGE_NAME} is missing from the {REPOSITORY} repository database"
            )
        })?,
        headers.with_context(|| {
            format!(
                "{headers_name} is missing from the {REPOSITORY} repository database"
            )
        })?,
    ))
}

fn parse_repo_desc(raw: &[u8]) -> Result<RepoPackage> {
    let text = str::from_utf8(raw)
        .context("Repository desc is not valid UTF-8")?
        .trim_end_matches('\n');
    let mut name = None;
    let mut version = None;
    let mut architecture = None;
    let mut file_name = None;
    let mut checksum = None;

    for block in text.split("\n\n") {
        let Some((header, value)) = block.split_once('\n') else {
            continue;
        };
        let Some(field) = header
            .strip_prefix('%')
            .and_then(|field| field.strip_suffix('%'))
        else {
            bail!("Malformed field header {header:?} in repository desc");
        };
        match field {
            "ARCH" => assign_desc_field(&mut architecture, field, value)?,
            "FILENAME" => assign_desc_field(&mut file_name, field, value)?,
            "NAME" => assign_desc_field(&mut name, field, value)?,
            "SHA256SUM" => assign_desc_field(&mut checksum, field, value)?,
            "VERSION" => assign_desc_field(&mut version, field, value)?,
            _ => (),
        }
    }

    let name = name.context("Repository desc has no %NAME%")?;
    let checksum = checksum
        .context("Repository desc has no %SHA256SUM%")?
        .parse()
        .with_context(|| format!("Invalid %SHA256SUM% for {name}"))?;
    Ok(RepoPackage {
        name,
        checksum,
        version: version.context("Repository desc has no %VERSION%")?,
        architecture: architecture
            .context("Repository desc has no %ARCH%")?,
        file_name: file_name
            .context("Repository desc has no %FILENAME%")?,
    })
}

fn assign_desc_field(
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

fn kernel_version(package_version: &str) -> Result<&str> {
    let Some((version, _)) = package_version.split_once('-') else {
        bail!("Invalid CachyOS package version {package_version:?}");
    };
    let mut parts = version.split('.');
    for _ in 0..3 {
        let part = parts.next().with_context(|| {
            format!("Invalid CachyOS package version {package_version:?}")
        })?;
        ensure!(
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit()),
            "Invalid CachyOS package version {package_version:?}"
        );
    }
    ensure!(
        parts.next().is_none(),
        "Invalid CachyOS package version {package_version:?}"
    );
    Ok(version)
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Release {
    pname: String,
    version: String,
    package_version: String,
    architecture: String,
    mod_dir_version: String,
    kernel: Package,
    headers: Package,
    config_hash: String,
    #[serde(rename = "isLTS")]
    is_lts: bool,
    is_zen: bool,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Package {
    #[serde(rename = "packageName")]
    name: String,
    url: String,
    hash: String,
}

impl Release {
    fn matches_upstream(&self, upstream: &UpstreamRelease) -> bool {
        self.pname == PACKAGE_NAME
            && self.version == upstream.version
            && self.package_version == upstream.package_version
            && self.architecture == ARCHITECTURE
            && self.kernel == upstream.kernel
            && self.headers == upstream.headers
            && !self.is_lts
            && !self.is_zen
    }

    fn label(&self) -> String {
        format!("{} {}", self.pname, self.package_version)
    }
}

struct ArchiveContents {
    module_dir: String,
    config: Option<Vec<u8>>,
    build_version: Option<String>,
}

fn resolve_release(
    upstream: UpstreamRelease,
) -> Result<(Release, BTreeMap<String, String>)> {
    let kernel =
        fetch_and_inspect(&upstream.kernel, &upstream.package_version)?;
    let headers =
        fetch_and_inspect(&upstream.headers, &upstream.package_version)?;

    ensure!(
        kernel.module_dir == headers.module_dir,
        "Kernel and headers module directories differ: {:?} vs {:?}",
        kernel.module_dir,
        headers.module_dir
    );
    let build_version = headers
        .build_version
        .context("Headers package has no build/version")?;
    ensure!(
        build_version == kernel.module_dir,
        "Headers build/version {build_version:?} does not match module directory {:?}",
        kernel.module_dir
    );

    let raw_config = headers
        .config
        .context("Headers package has no build/.config")?;
    let config = parse_kernel_config(&raw_config)
        .context("Failed to parse the headers package .config")?;
    let release = Release {
        pname: PACKAGE_NAME.to_owned(),
        version: upstream.version,
        package_version: upstream.package_version,
        architecture: ARCHITECTURE.to_owned(),
        mod_dir_version: kernel.module_dir,
        kernel: upstream.kernel,
        headers: upstream.headers,
        config_hash: Checksum::digest(&raw_config).to_string(),
        is_lts: false,
        is_zen: false,
    };

    Ok((release, config))
}

fn fetch_and_inspect(
    package: &Package,
    expected_version: &str,
) -> Result<ArchiveContents> {
    let temporary =
        NamedTempFile::new().context("Failed to create download file")?;
    eprintln!("Downloading {}", package.url);
    curl::download(&package.url, temporary.path())?;

    let actual = Checksum::digest_file(temporary.path())?;
    let actual_sri = actual.sri();
    ensure!(
        actual_sri == package.hash,
        "Checksum mismatch for {}: expected {}, got {actual_sri}",
        package.url,
        package.hash
    );
    eprintln!("Verified {actual}.");

    inspect_archive(temporary.path(), &package.name, expected_version)
        .with_context(|| format!("Invalid {} package", package.name))
}

fn inspect_archive(
    path: &Path,
    expected_name: &str,
    expected_version: &str,
) -> Result<ArchiveContents> {
    let file = File::open(path)
        .with_context(|| format!("Failed to open {expected_name}"))?;
    let decoder =
        zstd::stream::read::Decoder::new(file).with_context(|| {
            format!("Failed to decompress {expected_name}")
        })?;
    let mut archive = tar::Archive::new(decoder);
    let mut package_info = None;
    let mut module_dir = None;
    let mut config = None;
    let mut build_version = None;

    for entry in archive.entries().with_context(|| {
        format!("Failed to read archive index from {expected_name}")
    })? {
        let mut entry = entry.with_context(|| {
            format!("Failed to read an entry from {expected_name}")
        })?;
        let entry_path = entry
            .path()
            .with_context(|| format!("Invalid path in {expected_name}"))?
            .into_owned();
        let parts = archive_components(&entry_path)?;

        match parts.as_slice() {
            [name] if *name == ".PKGINFO" => {
                ensure!(
                    package_info.is_none(),
                    "Duplicate .PKGINFO in {expected_name}"
                );
                package_info =
                    Some(read_archive_metadata(&mut entry, &entry_path)?);
            }
            [usr, lib, modules, dir, rest @ ..]
                if *usr == "usr"
                    && *lib == "lib"
                    && *modules == "modules"
                    && !rest.is_empty() =>
            {
                let candidate_module_dir =
                    dir.to_str().with_context(|| {
                        format!(
                            "Non-UTF-8 module directory in {expected_name}"
                        )
                    })?;
                if let Some(module_dir) = &module_dir {
                    ensure!(
                        module_dir == candidate_module_dir,
                        "Expected one module directory in {expected_name}, found {module_dir:?} and {candidate_module_dir:?}",
                    );
                } else {
                    module_dir = Some(candidate_module_dir.to_owned());
                }

                if !entry.header().entry_type().is_file() {
                    continue;
                }
                match rest {
                    [build, name]
                        if *build == "build" && *name == ".config" =>
                    {
                        ensure!(
                            config.is_none(),
                            "Duplicate headers .config in {expected_name}"
                        );
                        config = Some(read_archive_metadata(
                            &mut entry,
                            &entry_path,
                        )?);
                    }
                    [build, name]
                        if *build == "build" && *name == "version" =>
                    {
                        ensure!(
                            build_version.is_none(),
                            "Duplicate headers build/version in {expected_name}"
                        );
                        let raw = read_archive_metadata(
                            &mut entry,
                            &entry_path,
                        )?;
                        build_version = Some(
                            String::from_utf8(raw)
                                .with_context(|| {
                                    format!(
                                        "Non-UTF-8 {}",
                                        entry_path.display()
                                    )
                                })?
                                .trim()
                                .to_owned(),
                        );
                    }
                    _ => (),
                }
            }
            _ => (),
        }
    }

    let package_info = package_info
        .with_context(|| format!("Missing .PKGINFO in {expected_name}"))?;
    let (name, version) = parse_package_info(&package_info)?;
    ensure!(
        name == expected_name,
        "Archive package is {name}, expected {expected_name}"
    );
    ensure!(
        version == expected_version,
        "Archive version is {version}, expected {expected_version}"
    );

    Ok(ArchiveContents {
        module_dir: module_dir.with_context(|| {
            format!("No module directory in {expected_name}")
        })?,
        config,
        build_version,
    })
}

fn read_archive_metadata<R>(
    entry: &mut tar::Entry<'_, R>,
    path: &Path,
) -> Result<Vec<u8>>
where
    R: Read,
{
    ensure!(
        entry.size() <= MAX_ARCHIVE_METADATA_SIZE,
        "Archive metadata {} is unexpectedly large ({} bytes)",
        path.display(),
        entry.size()
    );
    let capacity = usize::try_from(entry.size())
        .context("Archive metadata size does not fit in memory")?;
    let mut raw = Vec::with_capacity(capacity);
    entry.read_to_end(&mut raw).with_context(|| {
        format!("Failed to read {} from archive", path.display())
    })?;
    Ok(raw)
}

fn archive_components(path: &Path) -> Result<Vec<&OsStr>> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => (),
            other @ (Component::Prefix(_)
            | Component::RootDir
            | Component::ParentDir) => {
                bail!("Unsupported archive path component {other:?}")
            }
        }
    }
    Ok(parts)
}

fn parse_package_info(package_info: &[u8]) -> Result<(String, String)> {
    let package_info = str::from_utf8(package_info)
        .context("Package .PKGINFO is not valid UTF-8")?;
    let mut name = None;
    let mut version = None;

    for line in package_info.lines() {
        if let Some(value) = line.strip_prefix("pkgname = ") {
            ensure!(name.is_none(), "Duplicate pkgname in .PKGINFO");
            name = Some(value.to_owned());
        }
        if let Some(value) = line.strip_prefix("pkgver = ") {
            ensure!(version.is_none(), "Duplicate pkgver in .PKGINFO");
            version = Some(value.to_owned());
        }
    }

    Ok((
        name.context("Missing pkgname in .PKGINFO")?,
        version.context("Missing pkgver in .PKGINFO")?,
    ))
}

/// Extract enabled and explicitly-valued entries from a Linux kernel `.config`.
///
/// Disabled comment entries are deliberately absent: that matches the
/// semantics of nixpkgs' `kernel.config.isDisabled` helper.
fn parse_kernel_config(raw: &[u8]) -> Result<BTreeMap<String, String>> {
    let text =
        str::from_utf8(raw).context("Kernel config is not valid UTF-8")?;
    let mut entries = BTreeMap::new();

    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let (name, value) = line.split_once('=').with_context(|| {
            format!(
                "Unrecognized kernel config line {line_number}: {line:?}"
            )
        })?;
        ensure!(
            name.strip_prefix("CONFIG_").is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || byte == b'_'
                    })
            }),
            "Invalid kernel option on line {line_number}: {name:?}"
        );
        let previous = entries.insert(name.to_owned(), value.to_owned());
        ensure!(
            previous.is_none(),
            "Duplicate kernel option on line {line_number}: {name}"
        );
    }

    Ok(entries)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "Tests")]
mod tests {
    use super::kernel_version;
    use super::parse_kernel_config;
    use super::parse_repo_desc;
    use super::select_kernel_and_headers;
    use crate::render_json;

    const KERNEL_SHA256: &str =
        "30752798fc22ea3674be9acde965f63153a739bd93653998b29c90598931db7e";

    fn repo_desc(
        name: &str,
        file_name: &str,
        arch: Option<&str>,
    ) -> String {
        let mut desc = format!(
            "%FILENAME%\n{file_name}\n\n\
             %NAME%\n{name}\n\n\
             %VERSION%\n7.2.3-1\n\n\
             %PROVIDES%\nWIREGUARD-MODULE\nKSMBD-MODULE\n\n\
             %SHA256SUM%\n{KERNEL_SHA256}\n\n"
        );
        if let Some(arch) = arch {
            desc.push_str("%ARCH%\n");
            desc.push_str(arch);
            desc.push('\n');
        }
        desc
    }

    fn kernel_desc() -> String {
        repo_desc(
            "linux-cachyos",
            "linux-cachyos-7.2.3-1-x86_64_v3.pkg.tar.zst",
            Some("x86_64_v3"),
        )
    }

    fn headers_desc() -> String {
        repo_desc(
            "linux-cachyos-headers",
            "linux-cachyos-headers-7.2.3-1-x86_64_v3.pkg.tar.zst",
            Some("x86_64_v3"),
        )
    }

    fn database_bytes(entries: &[(&str, String)]) -> Vec<u8> {
        let encoder =
            zstd::stream::write::Encoder::new(Vec::new(), 0).unwrap();
        let mut builder = tar::Builder::new(encoder);
        for (directory, desc) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(u64::try_from(desc.len()).unwrap());
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    format!("{directory}/desc"),
                    desc.as_bytes(),
                )
                .unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn parses_repository_desc_fields() {
        let package = parse_repo_desc(kernel_desc().as_bytes()).unwrap();

        assert_eq!(package.name, "linux-cachyos");
        assert_eq!(package.version, "7.2.3-1");
        assert_eq!(package.architecture, "x86_64_v3");
        assert_eq!(
            package.file_name,
            "linux-cachyos-7.2.3-1-x86_64_v3.pkg.tar.zst"
        );
        assert_eq!(package.checksum.to_string(), KERNEL_SHA256);
    }

    #[test]
    fn rejects_invalid_repository_descs() {
        let multi_line_file_name = repo_desc(
            "linux-cachyos",
            "a.pkg.tar.zst\nb.pkg.tar.zst",
            Some("x86_64_v3"),
        );
        parse_repo_desc(multi_line_file_name.as_bytes()).unwrap_err();

        let missing_arch =
            repo_desc("linux-cachyos", "a.pkg.tar.zst", None);
        parse_repo_desc(missing_arch.as_bytes()).unwrap_err();
    }

    #[test]
    fn selects_kernel_and_headers_from_database() {
        let bytes = database_bytes(&[
            (
                "some-other-pkg-1-1",
                repo_desc(
                    "some-other-pkg",
                    "some-other-pkg-1-1-x86_64_v3.pkg.tar.zst",
                    Some("x86_64_v3"),
                ),
            ),
            ("linux-cachyos-7.2.3-1", kernel_desc()),
            ("linux-cachyos-headers-7.2.3-1", headers_desc()),
        ]);

        let (kernel, headers) =
            select_kernel_and_headers(&bytes, "test://database").unwrap();

        assert_eq!(kernel.name, "linux-cachyos");
        assert_eq!(kernel.version, "7.2.3-1");
        assert_eq!(
            kernel.file_name,
            "linux-cachyos-7.2.3-1-x86_64_v3.pkg.tar.zst"
        );
        assert_eq!(headers.name, "linux-cachyos-headers");
        assert_eq!(headers.version, "7.2.3-1");
        assert_eq!(
            headers.file_name,
            "linux-cachyos-headers-7.2.3-1-x86_64_v3.pkg.tar.zst"
        );
    }

    #[test]
    fn rejects_duplicate_kernel_in_database() {
        let bytes = database_bytes(&[
            ("linux-cachyos-7.2.3-1", kernel_desc()),
            ("linux-cachyos-7.2.4-1", kernel_desc()),
            ("linux-cachyos-headers-7.2.3-1", headers_desc()),
        ]);

        select_kernel_and_headers(&bytes, "test://database").unwrap_err();
    }

    #[test]
    fn rejects_missing_headers_in_database() {
        let bytes =
            database_bytes(&[("linux-cachyos-7.2.3-1", kernel_desc())]);

        let error = select_kernel_and_headers(&bytes, "test://database")
            .unwrap_err()
            .to_string();
        assert!(error.contains("linux-cachyos-headers"));
    }

    #[test]
    fn derives_kernel_version_from_package_version() {
        assert_eq!(kernel_version("7.2.3-1").unwrap(), "7.2.3");
        kernel_version("7.2-1").unwrap_err();
        kernel_version("7.2.3").unwrap_err();
        kernel_version("7.2.3rc1-1").unwrap_err();
    }

    #[test]
    fn parses_kernel_config_semantics() {
        let config = parse_kernel_config(
            b"# generated\n\
              CONFIG_MODULES=y\n\
              # CONFIG_UNUSED is not set\n\
              CONFIG_EXPLICITLY_DISABLED=n\n\
              CONFIG_COMMAND=\"echo ${HOME} \\\\ ok\"\n",
        )
        .unwrap();

        assert_eq!(config.len(), 3);
        assert_eq!(
            render_json(&config).unwrap(),
            concat!(
                "{\n",
                "  \"CONFIG_COMMAND\": \"\\\"echo ${HOME} \\\\\\\\ ok\\\"\",\n",
                "  \"CONFIG_EXPLICITLY_DISABLED\": \"n\",\n",
                "  \"CONFIG_MODULES\": \"y\"\n",
                "}\n",
            )
        );
    }

    #[test]
    fn rejects_duplicate_options() {
        let error =
            parse_kernel_config(b"CONFIG_MODULES=y\nCONFIG_MODULES=m\n")
                .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("Duplicate kernel option on line 2")
        );
    }

    #[test]
    fn rejects_malformed_lines() {
        let error =
            parse_kernel_config(b"CONFIG_MODULES y\n").unwrap_err();

        assert!(
            error
                .to_string()
                .contains("Unrecognized kernel config line 1")
        );
    }
}
