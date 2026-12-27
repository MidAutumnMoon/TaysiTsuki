//! Last-applied blueprint persistence.
//!
//! Only a fully successful run atomically supersedes the state file, so an
//! interrupted run retries against the previous generation and converges.

use fs_err::File;
use std::fs::DirBuilder;
use std::io::ErrorKind;
use std::io::Write as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr as _;

use anyhow::Context as _;
use anyhow::bail;
use anyhow::ensure;
use rand::RngExt as _;
use tracing::debug;
use tracing::trace;

use crate::blueprint::Blueprint;
use crate::blueprint::Symlink;

/// A missing state file indicates a first run; any unreadable or invalid
/// file is a hard error so damaged state never orphans managed symlinks.
#[tracing::instrument]
pub fn load_old(path: &Path) -> anyhow::Result<Vec<Symlink>> {
    match fs_err::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file(),
                r#"State path "{}" is not a regular file"#,
                path.display()
            );
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            debug!("state file absent, first run");
            return Ok(Vec::new());
        }
        Err(err) => return Err(err.into()),
    }

    let raw = fs_err::read_to_string(path)?;

    let blueprint = Blueprint::from_str(&raw).with_context(|| {
        format!(
            r#"The state file "{}" is not a valid blueprint"#,
            path.display()
        )
    })?;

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
    ) -> anyhow::Result<Self> {
        // Serialize upfront so failures surface before filesystem mutation.
        let content = serde_json::to_string_pretty(new_blueprint)
            .context("Failed to serialize the blueprint for the state")?;
        trace!(%content);
        Ok(Self { path, content })
    }

    #[tracing::instrument(skip_all)]
    pub fn write(self) -> anyhow::Result<()> {
        let Self { path, content } = self;

        let Some(parent) = path.parent() else {
            bail!(
                r#"State path "{}" has no parent directory"#,
                path.display()
            );
        };
        // 0o700 matches StateDirectoryMode in the systemd service unit.
        const STATE_DIR_MODE: u32 = 0o700;
        DirBuilder::new()
            .mode(STATE_DIR_MODE)
            .recursive(true)
            .create(parent)
            .with_context(|| {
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

        if let Err(install_error) =
            Self::install(&tmp_path, &path, &content)
        {
            debug!("state installation failed, remove the temporary file");
            if let Err(cleanup_error) = fs_err::remove_file(&tmp_path)
                && cleanup_error.kind() != ErrorKind::NotFound
            {
                return Err(cleanup_error).context(format!(
                    "filesystem might be cooked; original error: {install_error:#}"
                ));
            }
            return Err(install_error);
        }

        Ok(())
    }

    fn install(
        tmp_path: &Path,
        path: &Path,
        content: &str,
    ) -> anyhow::Result<()> {
        let mut file = File::create(tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs_err::rename(tmp_path, path)?;
        Ok(())
    }
}
