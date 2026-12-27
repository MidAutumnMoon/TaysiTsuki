//! The app model: what psd manages, how it matches processes, and one
//! discovered profile directory.

use std::path::Path;
use std::path::PathBuf;

use anyhow::Context as _;
use serde::Deserialize;
use strum::AsRefStr;
use strum::EnumIter;

use super::cherry_studio;
use super::chromium;
use super::firefox;
use super::telegram;

/// Supported apps.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Deserialize,
    EnumIter,
    AsRefStr
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum AppKind {
    Firefox,
    Chromium,
    Telegram,
    CherryStudio,
}

/// How procps `pgrep` can identify an application's process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessMatch {
    /// Exact `/proc/PID/stat` process name.
    Name(&'static str),
    /// Exact extended regular expression over `/proc/PID/cmdline`.
    CommandLine(&'static str),
}

impl AppKind {
    /// Process name for the running-app check.
    pub const fn process_name(self) -> &'static str {
        match self {
            Self::Firefox => "firefox",
            Self::Chromium => "chromium",
            Self::Telegram => "Telegram",
            Self::CherryStudio => "CherryStudio",
        }
    }

    /// Matcher for the running-app safety check.
    pub const fn process_match(self) -> ProcessMatch {
        match self {
            // Linux process names are limited to 15 bytes. nixpkgs wrapper
            // names therefore differ from the public Firefox and Telegram
            // executables; match their complete argv instead.
            Self::Firefox => {
                ProcessMatch::CommandLine("(^|.*/)firefox([[:space:]].*)?")
            }
            Self::Telegram => ProcessMatch::CommandLine(
                "(^|.*/)([.]Telegram-wrapped|Telegram|telegram-desktop)([[:space:]].*)?",
            ),
            Self::Chromium | Self::CherryStudio => {
                ProcessMatch::Name(self.process_name())
            }
        }
    }

    /// Flatpak app-id when this app is sandboxed, else `None` (used
    /// to grant the sandbox tmpfs access).
    pub const fn flatpak_id(self) -> Option<&'static str> {
        match self {
            Self::CherryStudio => Some("com.cherry_ai.CherryStudio"),
            Self::Firefox | Self::Chromium | Self::Telegram => None,
        }
    }
}

/// A single discovered profile directory to manage.
#[derive(Debug, Clone)]
pub struct AppProfile {
    pub kind: AppKind,
    pub user: String,
    /// Absolute path the app writes to (`DIR`).
    pub path: PathBuf,
    /// Final path component, used as a tmpfs disambiguator.
    pub suffix: String,
}

impl AppProfile {
    /// Discover all managed profiles for `kind` under `home`.
    pub fn discover(
        kind: AppKind,
        user: &str,
        home: &Path,
    ) -> anyhow::Result<Vec<Self>> {
        match kind {
            AppKind::Firefox => firefox::discover(user, home),
            AppKind::Chromium => chromium::discover(user, home),
            AppKind::Telegram => telegram::discover(user, home),
            AppKind::CherryStudio => cherry_studio::discover(user, home),
        }
    }
}

/// Helper for modules: build a profile with the final path component as suffix.
pub fn with_suffix(
    kind: AppKind,
    user: &str,
    path: PathBuf,
) -> anyhow::Result<AppProfile> {
    let suffix = path
        .file_name()
        .context("profile path has no final component")?
        .to_string_lossy()
        .into_owned();
    Ok(AppProfile {
        kind,
        user: user.to_owned(),
        path,
        suffix,
    })
}

/// Discover a single fixed profile path, including a dangling managed
/// symlink left after the runtime tmpfs disappeared.
pub fn discover_fixed(
    kind: AppKind,
    user: &str,
    path: PathBuf,
) -> anyhow::Result<Vec<AppProfile>> {
    if !path.is_dir() && !path.is_symlink() {
        return Ok(Vec::new());
    }
    Ok(vec![with_suffix(kind, user, path)?])
}
