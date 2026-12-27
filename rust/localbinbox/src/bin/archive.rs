use std::env;
use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anstyle::AnsiColor;
use anstyle::Style;
use anyhow::Context as _;
use anyhow::ensure;
use ino_iter::InoIter as _;
use localbinbox::collect_read_dir;
use localbinbox::escape_par2_name;
use localbinbox::has_par2_wildcard;

const SEVEN_ZIP: &str = match option_env!("CFG_7Z_PATH") {
    Some(path) => path,
    None => "7zz",
};
const BACKUP_DIR_NAME: &str = ".backup";
const WARN_STYLE: Style = AnsiColor::Yellow.on_default();

#[derive(Debug)]
struct CliOpts {
    no_par: bool,
    keep_source: bool,
    quick: bool,
    escape_archive_name: bool,
    inputs: Vec<PathBuf>,
}

fn cli() -> ino_cli::Command<CliOpts> {
    ino_cli::Command::new("archive").about("7z wrapper").parser(
        ino_cli::fields!(CliOpts {
            no_par: ino_cli::flag(('N', "no-par")).help(
                "Disable generating par2archive for the created archive"
            ),
            keep_source: ino_cli::flag(('K', "keep-source"))
                .help("Don't remove source directories after archiving"),
            quick: ino_cli::flag(('Q', "quick"))
                .help("Store files without compression (-mx0)"),
            escape_archive_name: ino_cli::flag((
                'E',
                "escape-archive-name",
            ))
            .help("Percent-encode '%', '*' and '?' in archive filenames",),
            inputs: ino_cli::positional::<PathBuf>("INPUTS").many().help(
                "Directories to archive. If not supplied, glob current \
                 directory automatically for directories",
            ),
        }),
    )
}

/// A validated source directory and its sibling `<name>.7z` output.
struct Target {
    dir: PathBuf,
    archive: PathBuf,
}

impl Target {
    fn from_dir(
        dir: PathBuf,
        escape_archive_name: bool,
    ) -> anyhow::Result<Self> {
        let dir_name = dir.file_name().with_context(|| {
            format!("Directory {} has no valid basename", dir.display())
        })?;
        let parent = dir.parent().with_context(|| {
            format!("Directory {} has no valid parent", dir.display())
        })?;

        if escape_archive_name {
            let archive =
                archive_path(parent, &escape_par2_name(dir_name));
            return Ok(Self { dir, archive });
        }

        let archive = archive_path(parent, dir_name);
        ensure!(
            !has_par2_wildcard(dir_name),
            "par2 cannot handle wildcards in {}.\n\
             Re-run with --escape-archive-name to write {}",
            archive.display(),
            archive_path(parent, &escape_par2_name(dir_name)).display(),
        );
        Ok(Self { dir, archive })
    }
}

fn archive_path(parent: &Path, dir_name: &OsStr) -> PathBuf {
    let mut archive_name = dir_name.to_os_string();
    archive_name.push(".7z");
    parent.join(archive_name)
}

fn main() -> anyhow::Result<()> {
    let CliOpts {
        no_par,
        keep_source,
        quick,
        escape_archive_name,
        inputs,
    } = cli().parse_or_exit();

    let cwd = env::current_dir().context("Failed to get CWD")?;
    let targets = resolve_targets(&cwd, &inputs, escape_archive_name)?;

    for target in &targets {
        create_verified_archive(target, quick).with_context(|| {
            format!("Failed to archive {}", target.dir.display())
        })?;

        if no_par {
            anstream::eprintln!(
                "{WARN_STYLE}Skipping par2archive{WARN_STYLE:#}"
            );
        } else {
            anstream::eprintln!(
                "{WARN_STYLE},par {}{WARN_STYLE:#}",
                target.archive.display()
            );
            run(Command::new(",par").arg(&target.archive), ",par")?;
        }
    }

    // Only delete sources after every archive has passed its test.
    if !keep_source {
        for target in &targets {
            anstream::eprintln!(
                "{WARN_STYLE}Deleting source dir {}{WARN_STYLE:#}",
                target.dir.display()
            );
            fs_err::remove_dir_all(&target.dir)?;
        }
    }

    Ok(())
}

fn resolve_targets(
    cwd: &Path,
    inputs: &[PathBuf],
    escape_archive_name: bool,
) -> anyhow::Result<Vec<Target>> {
    let dirs: Vec<PathBuf> = if inputs.is_empty() {
        anstream::eprintln!(
            "{WARN_STYLE}No inputs, glob CWD for directories{WARN_STYLE:#}"
        );
        collect_read_dir(cwd)?
            .into_iter()
            .select(|path| path.is_dir())
            // Skip hidden directories (including `.backup`) when
            // auto-discovering.
            .reject(|path| {
                path.file_name().is_some_and(|name| {
                    name.as_encoded_bytes().starts_with(b".")
                })
            })
            .collect()
    } else {
        let dirs: Vec<PathBuf> =
            inputs.iter().map(|input| cwd.join(input)).collect();
        ensure!(
            dirs.iter().all(|path| path.is_dir()),
            "Inputs must all be directories"
        );
        dirs.into_iter()
            .reject(|path| {
                path.file_name()
                    .is_some_and(|name| name == BACKUP_DIR_NAME)
            })
            .collect()
    };

    dirs.into_iter()
        .map(|dir| Target::from_dir(dir, escape_archive_name))
        .collect()
}

fn create_verified_archive(
    target: &Target,
    quick: bool,
) -> anyhow::Result<()> {
    let compression_args: &[&str] = if quick {
        // Store/copy mode, no compression.
        &["-mx0"]
    } else {
        &[
            // 7z lzma2
            "-m0=lzma2",
            // level of compression (x) and analysis (yx)
            "-mx9",
            "-myx9",
            // Threads, less threads can yield better compression ratio.
            "-mmt=2",
            // 16GiB solid block
            "-ms=16G",
            // Sort files in solid archive
            "-mqs=on",
            // dictionary size
            "-md=3840M",
        ]
    };

    anstream::eprintln!(
        "{WARN_STYLE}Archiving {}{WARN_STYLE:#}",
        target.dir.display()
    );
    // 7z manual somehow is really tedious to find,
    // <https://7zip.bugaco.com/7zip/MANUAL/cmdline/syntax.htm> is a more
    // complete manual
    run(
        Command::new(SEVEN_ZIP)
            // a: archive
            // -ssp: prevent changing source file's last access time
            // -sse: stop archive if can't open source file
            // -spd: disable wildcard
            // -t7z: 7z archive format
            .args(["a", "-ssp", "-sse", "-spd", "-t7z"])
            .args(compression_args)
            .arg("--")
            .arg(&target.archive)
            .arg(&target.dir),
        "7z",
    )?;

    anstream::eprintln!(
        "{WARN_STYLE}Testing {}{WARN_STYLE:#}",
        target.archive.display()
    );
    run(
        Command::new(SEVEN_ZIP)
            // t: test archive integrity
            .args(["t", "--"])
            .arg(&target.archive),
        "7z test",
    )
}

fn run(cmd: &mut Command, what: &str) -> anyhow::Result<()> {
    let status = cmd
        .spawn()
        .with_context(|| format!("Failed to spawn {what}"))?
        .wait()
        .with_context(|| format!("Failed to wait for {what}"))?;
    ensure!(status.success(), "{what} exited with error");
    Ok(())
}
