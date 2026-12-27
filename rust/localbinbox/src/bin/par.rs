use std::env;
use std::env::current_dir;
use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anstyle::AnsiColor;
use anstyle::Style;
use anyhow::Context as _;
use anyhow::bail;
use anyhow::ensure;
use ino_iter::InoIter as _;
use itertools::Itertools as _;
use localbinbox::collect_read_dir;
use localbinbox::has_par2_wildcard;

const CFG_PAR2: Option<&str> = option_env!("CFG_PAR2");
const INFO_STYLE: Style = AnsiColor::Blue.on_default();
const WARN_STYLE: Style = AnsiColor::Yellow.on_default();

fn main() -> anyhow::Result<()> {
    let cwd = current_dir().context("Failed to get CWD")?;
    let args = env::args().skip(1).collect_vec();

    let paths = if args.is_empty() {
        anstream::eprintln!(
            "{WARN_STYLE}No files, read current dir{WARN_STYLE:#}"
        );
        collect_read_dir(&cwd)?
    } else {
        args.iter()
            .map(|arg| {
                let path = Path::new(arg);
                if path.is_absolute() {
                    path.to_owned()
                } else {
                    cwd.join(path)
                }
            })
            .collect_vec()
    };

    // Resolve all inputs before creating any volumes, so a bad one
    // leaves no partial output.
    let inputs = paths
        .into_iter()
        .map(Input::parse)
        .collect::<anyhow::Result<Vec<_>>>()?;

    for input in &inputs {
        par2(input).with_context(|| {
            format!("Error while processing {}", input.path.display())
        })?;
    }

    Ok(())
}

struct Input {
    path: PathBuf,
    source_files: Vec<SourceFile>,
}

impl Input {
    fn parse(path: PathBuf) -> anyhow::Result<Self> {
        ensure!(path.is_absolute(), "{} is not absolute", path.display());
        let source_files = if path.is_file() {
            anstream::eprintln!("{WARN_STYLE}File mode{WARN_STYLE:#}");
            // Explicit inputs are protected even when named `.par2`.
            vec![SourceFile::new(&path)?]
        } else if path.is_dir() {
            anstream::eprintln!(
                "{WARN_STYLE}Directory mode{WARN_STYLE:#}"
            );
            // Non-recursive, skipping our own `*.par2` outputs on reruns.
            collect_read_dir(&path)?
                .into_iter()
                .select(|path| path.is_file() && !is_par2_name(path))
                .map(|path| SourceFile::new(&path))
                .collect::<anyhow::Result<Vec<_>>>()?
        } else {
            bail!("{} is neither file nor dir", path.display());
        };
        Ok(Self { path, source_files })
    }
}

/// A regular file to protect, addressed the way par2 handles it:
/// by basename, inside its own parent directory.
struct SourceFile {
    parent: PathBuf,
    name: String,
}

impl SourceFile {
    fn new(path: &Path) -> anyhow::Result<Self> {
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .with_context(|| {
                format!("{} has no UTF-8 basename", path.display())
            })?
            .to_owned();
        ensure!(
            !has_par2_wildcard(OsStr::new(&name)),
            "{} contains '*' or '?', which par2 cannot handle; rename \
             it or use `,archive --escape-archive-name`",
            path.display(),
        );
        let parent = path
            .parent()
            .with_context(|| format!("{} has no parent", path.display()))?
            .to_owned();
        Ok(Self { parent, name })
    }
}

/// Generate one `<name>.par2` recovery volume per source file.
fn par2(input: &Input) -> anyhow::Result<()> {
    anstream::eprintln!(
        "{WARN_STYLE}Par2archive for {}{WARN_STYLE:#}",
        input.path.display()
    );
    for source_file in &input.source_files {
        create_par2_volume(source_file)?;
    }
    Ok(())
}

fn create_par2_volume(source_file: &SourceFile) -> anyhow::Result<()> {
    let SourceFile { parent, name } = source_file;
    anstream::eprintln!(
        "{INFO_STYLE}Par2archive file {name}{INFO_STYLE:#}"
    );
    let index_name = format!("{name}.par2");
    let index = parent.join(&index_name);

    // Clear old outputs first: par2 refuses to create over an
    // existing `<name>.par2`, and a stale volume (its `volNNN+MMM`
    // suffix tracks the source size) would make the scan below find
    // two. Everything removed is regenerable from the source.
    if index.exists() {
        fs_err::remove_file(&index)?;
    }
    for stale in volume_files(parent, name)? {
        fs_err::remove_file(&stale)?;
    }

    runner(
        par2_cmd_template("create", parent)
            // one volume file
            .arg("-n1")
            // 5% redundancy
            .arg("-r5")
            .arg("--")
            .arg(name),
        "par2 create",
    )?;

    // par2 wrote the index `<name>.par2` (it carries no recovery
    // data) and one volume. Keep only the volume: a single rename
    // over the index, which it replaces atomically.
    let volumes = volume_files(parent, name)?;
    let volume = match &*volumes {
        [volume] => volume,
        [_, ..] => bail!("[BUG] Expected exactly one par2 volume"),
        [] => bail!("[BUG] No par2 volume found"),
    };
    fs_err::rename(volume, &index)?;

    // Verify while the source still exists: a failure now is
    // recoverable by rerunning — once the source is gone, a bad
    // volume only surfaces at restore time.
    runner(
        par2_cmd_template("verify", parent)
            .arg("--")
            .arg(&index_name),
        "par2 verify",
    )?;

    Ok(())
}

fn par2_cmd_template(subcommand: &str, parent: &Path) -> Command {
    let mut cmd = Command::new(CFG_PAR2.unwrap_or("par2"));
    cmd.current_dir(parent).arg(subcommand).arg("-q");
    cmd
}

/// Run `cmd` and require a successful exit.
fn runner(cmd: &mut Command, what: &str) -> anyhow::Result<()> {
    let status = cmd
        .spawn()
        .with_context(|| format!("Failed to spawn {what}"))?
        .wait()?;
    ensure!(status.success(), "{what} exited with error");
    Ok(())
}

/// Volume files for `name` in `parent`: `<name>.volNNN+MMM.par2`,
/// where par2 picks `NNN`/`MMM` from the source size.
fn volume_files(
    parent: &Path,
    name: &str,
) -> anyhow::Result<Vec<PathBuf>> {
    let prefix = format!("{name}.vol");
    Ok(collect_read_dir(parent)?
        .into_iter()
        .filter(|file| is_volume_name(file.file_name(), &prefix))
        .collect())
}

/// `<prefix>NNN+MMM.par2` — par2's volume naming: `NNN` is the
/// first recovery block, `MMM` the slice count. The digit check
/// keeps lookalikes (`name.volume2.par2`) out: everything matched
/// here is deletable.
fn is_volume_name(file_name: Option<&OsStr>, prefix: &str) -> bool {
    file_name
        .and_then(OsStr::to_str)
        .and_then(|basename| basename.strip_circumfix(prefix, ".par2"))
        .is_some_and(|blocks| {
            blocks.split_once('+').is_some_and(|(first, count)| {
                !first.is_empty()
                    && first.bytes().all(|byte| byte.is_ascii_digit())
                    && !count.is_empty()
                    && count.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
}

fn is_par2_name(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "par2")
}
