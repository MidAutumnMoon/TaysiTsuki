//! Last-applied blueprint persistence.
//!
//! Only a fully successful run atomically supersedes the state file, so an
//! interrupted run retries against the previous generation and converges.

use std::fs::DirBuilder;
use std::fs::File;
use std::io::ErrorKind;
use std::io::Write as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr as _;

use rand::RngExt as _;
use rootcause::Result;
use rootcause::bail;
use rootcause::prelude::ResultExt as _;
use rootcause::report;
use tap::Tap as _;
use tracing::debug;
use tracing::trace;

use crate::blueprint::Blueprint;
use crate::blueprint::Symlink;

/// A missing state file indicates a first run; any unreadable or invalid
/// file is a hard error so damaged state never orphans managed symlinks.
#[tracing::instrument]
pub fn load_old(path: &Path) -> Result<Vec<Symlink>> {
    match path.symlink_metadata() {
        Ok(metadata) => {
            if !metadata.is_file() {
                bail!(
                    r#"State path "{}" is not a regular file"#,
                    path.display()
                );
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            debug!("state file absent, first run");
            return Ok(Vec::new());
        }
        Err(err) => {
            return Err(report!(err)
                .context(format!(
                    r#"Failed to inspect the state file "{}""#,
                    path.display()
                ))
                .into());
        }
    }

    let raw = std::fs::read_to_string(path).context_with(|| {
        format!(r#"Failed to read the state file "{}""#, path.display())
    })?;

    let blueprint = Blueprint::from_str(&raw)
        .context_with(|| {
            format!(
                r#"The state file "{}" is not a valid blueprint"#,
                path.display()
            )
        })?
        .tap(|blueprint| trace!(?blueprint));

    Ok(blueprint.into_symlinks())
}

pub struct PendingState {
    path: PathBuf,
    content: String,
}

impl PendingState {
    #[tracing::instrument(skip_all)]
    pub fn new(
        path: PathBuf,
        new_blueprint: &Blueprint,
    ) -> Result<Self> {
        // Serialize upfront so failures surface before filesystem mutation.
        let content = serde_json::to_string_pretty(new_blueprint)
            .context("Failed to serialize the blueprint for the state")?;
        trace!(%content);
        Ok(Self { path, content })
    }

    #[tracing::instrument(skip_all)]
    pub fn write(self) -> Result<()> {
        let Self { path, content } = self;

        let Some(parent) = path.parent() else {
            bail!(
                r#"State path "{}" has no parent directory"#,
                path.display()
            );
        };
        // 0o700 matches StateDirectoryMode in the systemd service unit.
        DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(parent)
            .context_with(|| {
                format!(
                    r#"Failed to create the state directory "{}""#,
                    parent.display()
                )
            })?;

        let tmp_path = {
            use rand::distr::Alphanumeric;

            let suffix = rand::rng()
                .sample_iter(&Alphanumeric)
                .take(6)
                .map(char::from)
                .collect::<String>();
            let mut tmp_name = path.as_os_str().to_owned();
            tmp_name.push(format!(".tmp-{suffix}"));
            let tmp_path = PathBuf::from(tmp_name);
            trace!(?tmp_path, "temporary state file");
            tmp_path
        };

        if let Err(err) = Self::install(&tmp_path, &path, &content) {
            debug!("state installation failed, remove the temporary file");
            if let Err(cleanup_err) = std::fs::remove_file(&tmp_path)
                && cleanup_err.kind() != ErrorKind::NotFound
            {
                return Err(report!(cleanup_err)
                    .context(format!(
                        r#"Failed to remove the intermediate state file \
                            "{}", filesystem might be cooked"#,
                        tmp_path.display(),
                    ))
                    .into());
            }
            return Err(err);
        }

        Ok(())
    }

    fn install(tmp_path: &Path, path: &Path, content: &str) -> Result<()> {
        let mut file = File::create(tmp_path).context_with(|| {
            format!(
                r#"Failed to create the temporary state file "{}""#,
                tmp_path.display()
            )
        })?;
        file.write_all(content.as_bytes()).context_with(|| {
            format!(
                r#"Failed to write the temporary state file "{}""#,
                tmp_path.display()
            )
        })?;
        file.sync_all().context_with(|| {
            format!(
                r#"Failed to sync the temporary state file "{}""#,
                tmp_path.display()
            )
        })?;
        std::fs::rename(tmp_path, path).context_with(|| {
            format!(
                r#"Failed to install the state file "{}""#,
                path.display()
            )
        })?;
        Ok(())
    }
}
