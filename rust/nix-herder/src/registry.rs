use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use anyhow::Context as _;
use anyhow::ensure;
use rayon::ThreadPoolBuilder;
use rayon::iter::IntoParallelRefIterator as _;
use rayon::iter::ParallelIterator as _;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::debug;
use tracing::error;
use tracing::info;
use tracing::info_span;

use crate::github;
use crate::github::Asset;
use crate::github::Release;
use crate::nix;
use crate::pin;
use crate::pin::Pin;
use crate::pin::PinFile;

pub const TSUKI_ATTR_PREFIX: &str = "tsuki.";
const WORKER_THREADS: usize = 16;
const MAX_CONCURRENT_NIX_CALLS: usize = 2;
const SHORT_COMMIT_LENGTH: usize = 7;

#[derive(Clone, Copy, Debug)]
#[expect(dead_code, reason = "not used for now")]
pub enum BuildCost {
    Trivial,
    Light,
    Medium,
    Heavy,
    Huge,
}

impl BuildCost {
    pub const fn seconds(self) -> u64 {
        match self {
            Self::Trivial => 15,
            Self::Light => 60,
            Self::Medium => 3 * 60,
            Self::Heavy => 8 * 60,
            Self::Huge => 25 * 60,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Trivial => "Trivial",
            Self::Light => "Light",
            Self::Medium => "Medium",
            Self::Heavy => "Heavy",
            Self::Huge => "Huge",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    Check,
    Update,
}

pub type UpdateHandler = fn(&Update<'_>) -> anyhow::Result<Outcome>;

#[derive(Default)]
pub struct Registry {
    pub builds: BTreeMap<&'static str, BuildCost>,
    pub updates: BTreeMap<&'static str, UpdateHandler>,
}

impl Registry {
    pub fn build(&mut self, attr_path: &'static str, cost: BuildCost) {
        let previous = self.builds.insert(attr_path, cost);
        assert!(
            previous.is_none(),
            "Duplicate build registered for {attr_path}"
        );
    }

    pub fn update(
        &mut self,
        package_name: &'static str,
        handler: UpdateHandler,
    ) {
        let previous = self.updates.insert(package_name, handler);
        assert!(
            previous.is_none(),
            "Duplicate updater registered for {package_name}"
        );
    }
}

pub struct CheckReport {
    pub lines: Vec<String>,
    pub has_stale: bool,
}

pub struct Outcome(OutcomeKind);

impl Outcome {
    pub fn up_to_date(version: impl Into<String>) -> Self {
        Self(OutcomeKind::UpToDate {
            version: version.into(),
        })
    }

    pub fn stale(
        current: impl Into<String>,
        latest: impl Into<String>,
    ) -> Self {
        Self(OutcomeKind::Stale {
            current: current.into(),
            latest: latest.into(),
        })
    }

    pub fn write_json<T>(
        relative_path: &'static str,
        value: &T,
        summary_markdown: String,
    ) -> anyhow::Result<Self>
    where
        T: Serialize,
    {
        let bytes = pin::to_pretty_json_bytes(value)?;
        Ok(Self(OutcomeKind::WriteFile {
            relative_path,
            bytes,
            summary_markdown,
        }))
    }
}

enum OutcomeKind {
    UpToDate {
        version: String,
    },
    Stale {
        current: String,
        latest: String,
    },
    UpdatePin {
        package_name: &'static str,
        pin: Pin,
        summary_markdown: String,
    },
    WriteFile {
        relative_path: &'static str,
        bytes: Vec<u8>,
        summary_markdown: String,
    },
}

struct Semaphore {
    available: Mutex<usize>,
    ready: Condvar,
}

impl Semaphore {
    fn new(permits: usize) -> Self {
        Self {
            available: Mutex::new(permits),
            ready: Condvar::new(),
        }
    }

    fn acquire(&self) -> Permit<'_> {
        let mut guard = self
            .available
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *guard == 0 {
            guard = self
                .ready
                .wait(guard)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *guard -= 1;
        drop(guard);
        Permit(self)
    }
}

struct Permit<'semaphore>(&'semaphore Semaphore);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut guard = self
            .0
            .available
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard += 1;
        drop(guard);
        self.0.ready.notify_one();
    }
}

struct RunContext<'run> {
    root: &'run Path,
    pins: &'run BTreeMap<String, Pin>,
    force: bool,
    mode: Mode,
    nix_semaphore: Semaphore,
    cancelled: AtomicBool,
}

impl RunContext<'_> {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn ensure_not_cancelled(&self) -> anyhow::Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Relaxed),
            "Cancelled because another package failed"
        );
        Ok(())
    }

    fn with_nix<T>(
        &self,
        run: impl FnOnce() -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        self.ensure_not_cancelled()?;
        let _permit = self.nix_semaphore.acquire();
        self.ensure_not_cancelled()?;
        run()
    }
}

pub struct Update<'run> {
    package_name: &'static str,
    current_pin: Option<&'run Pin>,
    run: &'run RunContext<'run>,
}

impl Update<'_> {
    pub fn force(&self) -> bool {
        self.run.force
    }

    pub fn is_check(&self) -> bool {
        self.run.mode == Mode::Check
    }

    pub fn check_version(&self, latest_version: &str) -> Option<Outcome> {
        let current =
            self.current_pin.map_or("", |pin| pin.version.as_str());
        if !self.run.force && current == latest_version {
            return Some(Outcome::up_to_date(latest_version));
        }
        if self.run.mode == Mode::Check {
            return Some(Outcome::stale(current, latest_version));
        }
        info!(
            current,
            latest = latest_version,
            force = self.run.force,
            "Update needed"
        );
        None
    }

    pub fn check_commit(&self, latest_commit: &str) -> Option<Outcome> {
        let current_commit =
            self.current_pin.and_then(Pin::commit).unwrap_or("");
        if !self.run.force && current_commit == latest_commit {
            let version = self.current_pin.map_or_else(
                || short_commit(latest_commit).to_owned(),
                |pin| pin.version.clone(),
            );
            return Some(Outcome::up_to_date(version));
        }
        if self.run.mode == Mode::Check {
            return Some(Outcome::stale(
                short_commit(current_commit),
                short_commit(latest_commit),
            ));
        }
        info!(
            current = short_commit(current_commit),
            latest = short_commit(latest_commit),
            force = self.run.force,
            "Update needed"
        );
        None
    }

    pub fn read_json<T>(&self, relative_path: &str) -> anyhow::Result<T>
    where
        T: DeserializeOwned,
    {
        pin::read_json(&self.run.root.join(relative_path))
    }

    pub fn pin_asset(
        &self,
        version: &str,
        asset: &Asset,
    ) -> anyhow::Result<Pin> {
        let hash = match asset.digest_sri()? {
            Some(hash) => hash,
            None => self.run.with_nix(|| nix::prefetch_url(&asset.url))?,
        };
        Ok(Pin::url(version, &asset.url, hash))
    }

    pub fn pin_github_tag(
        &self,
        version: &str,
        release: &Release,
    ) -> anyhow::Result<Pin> {
        let hash = self.run.with_nix(|| {
            nix::prefetch_github_tag(
                &release.owner,
                &release.repo,
                &release.tag,
            )
        })?;
        Ok(Pin::github_tag(
            version,
            &release.owner,
            &release.repo,
            &release.tag,
            hash,
        ))
    }

    pub fn pin_github_commit(
        &self,
        owner: &str,
        repo: &str,
        commit: &str,
    ) -> anyhow::Result<Pin> {
        let date = github::commit_date(owner, repo, commit)?;
        let version = format!("0-unstable-{date}");
        let hash = self.run.with_nix(|| {
            nix::prefetch_github_commit(owner, repo, commit)
        })?;
        Ok(Pin::github_commit(&version, owner, repo, commit, hash))
    }

    pub fn resolve_fixed_output_hash(
        &self,
        pin: &mut Pin,
        hash_name: &str,
        derivation_subpath: &str,
    ) -> anyhow::Result<()> {
        let attr_path =
            format!("{TSUKI_ATTR_PREFIX}{}", self.package_name);
        let hash = self.run.with_nix(|| {
            nix::compute_fixed_output_hash(
                self.run.root,
                &attr_path,
                hash_name,
                derivation_subpath,
                pin,
            )
        })?;
        pin.hashes.insert(hash_name.to_owned(), hash);
        Ok(())
    }

    pub fn write_pin(
        &self,
        pin: Pin,
        release_notes_url: Option<&str>,
    ) -> Outcome {
        let summary_markdown = format_pin_summary(
            self.package_name,
            self.current_pin,
            &pin,
            release_notes_url,
        );
        Outcome(OutcomeKind::UpdatePin {
            package_name: self.package_name,
            pin,
            summary_markdown,
        })
    }
}

pub fn run_check(
    registry: &Registry,
    root: &Path,
    pin_file: &PinFile,
    selected_packages: &[String],
) -> anyhow::Result<CheckReport> {
    let outcomes = execute(
        registry,
        root,
        &pin_file.packages,
        false,
        Mode::Check,
        selected_packages,
    )?;
    let mut lines = Vec::with_capacity(outcomes.len());
    let mut has_stale = false;
    for (package_name, outcome) in outcomes {
        match outcome.0 {
            OutcomeKind::UpToDate { version } => {
                lines.push(format!(
                    "{package_name}: up to date ({version})"
                ));
            }
            OutcomeKind::Stale { current, latest } => {
                has_stale = true;
                lines.push(format!(
                    "{package_name}: stale ({current} -> {latest})"
                ));
            }
            OutcomeKind::UpdatePin { .. }
            | OutcomeKind::WriteFile { .. } => (),
        }
    }
    Ok(CheckReport { lines, has_stale })
}

pub fn run_update(
    registry: &Registry,
    root: &Path,
    pin_file: &mut PinFile,
    force: bool,
    selected_packages: &[String],
) -> anyhow::Result<String> {
    let outcomes = execute(
        registry,
        root,
        &pin_file.packages,
        force,
        Mode::Update,
        selected_packages,
    )?;
    apply_writes(root, pin_file, outcomes)
}

fn execute(
    registry: &Registry,
    root: &Path,
    pins: &BTreeMap<String, Pin>,
    force: bool,
    mode: Mode,
    selected_packages: &[String],
) -> anyhow::Result<Vec<(&'static str, Outcome)>> {
    let unknown_packages: Vec<&str> = selected_packages
        .iter()
        .map(String::as_str)
        .filter(|name| !registry.updates.contains_key(name))
        .collect();
    ensure!(
        unknown_packages.is_empty(),
        "Unknown package target(s): {}",
        unknown_packages.join(", ")
    );

    let scheduled_updates: Vec<(&'static str, UpdateHandler)> = registry
        .updates
        .iter()
        .map(|(&package_name, &handler)| (package_name, handler))
        .filter(|&(package_name, _)| {
            selected_packages.is_empty()
                || selected_packages
                    .iter()
                    .any(|selected| selected == package_name)
        })
        .collect();

    let run = RunContext {
        root,
        pins,
        force,
        mode,
        nix_semaphore: Semaphore::new(MAX_CONCURRENT_NIX_CALLS),
        cancelled: AtomicBool::new(false),
    };

    let pool = ThreadPoolBuilder::new()
        .num_threads(WORKER_THREADS)
        .build()
        .context("Failed to build worker thread pool")?;

    info!(count = scheduled_updates.len(), ?mode, "Run package tasks");

    let results: Vec<(&'static str, anyhow::Result<Outcome>)> = pool
        .install(|| {
            scheduled_updates
                .par_iter()
                .map(|&(package_name, handler)| {
                    debug!(
                        package = package_name,
                        ?mode,
                        "Run package task"
                    );
                    let result = info_span!(
                        "package",
                        package = package_name
                    )
                    .in_scope(|| {
                        let update = Update {
                            package_name,
                            current_pin: run.pins.get(package_name),
                            run: &run,
                        };
                        let result = handler(&update);
                        match &result {
                            Ok(outcome) => match &outcome.0 {
                                OutcomeKind::UpToDate { version } => {
                                    debug!(%version, "Up to date");
                                }
                                OutcomeKind::Stale { current, latest } => {
                                    info!(%current, %latest, "Stale");
                                }
                                OutcomeKind::UpdatePin { pin, .. } => {
                                    info!(
                                        version = %pin.version,
                                        "Prepared pin update"
                                    );
                                }
                                OutcomeKind::WriteFile {
                                    relative_path,
                                    ..
                                } => {
                                    info!(
                                        path = relative_path,
                                        "Prepared file update"
                                    );
                                }
                            },
                            Err(error) => {
                                error!(
                                    error = %format_args!("{error:#}"),
                                    "Package failed"
                                );
                            }
                        }
                        result
                    })
                    .with_context(|| {
                        format!("Failed to process {package_name}")
                    });
                    if result.is_err() {
                        run.cancel();
                    }
                    (package_name, result)
                })
                .collect()
        });

    let mut outcomes = Vec::new();
    let mut errors = Vec::new();
    for (package_name, result) in results {
        match result {
            Ok(outcome) => outcomes.push((package_name, outcome)),
            Err(error) => errors.push((package_name, error)),
        }
    }
    ensure!(
        errors.is_empty(),
        "Failed on {} package(s):\n{}",
        errors.len(),
        errors
            .iter()
            .map(|(package_name, error)| format!(
                "- {package_name}: {error:#}"
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(outcomes)
}

fn apply_writes(
    root: &Path,
    pin_file: &mut PinFile,
    outcomes: Vec<(&'static str, Outcome)>,
) -> anyhow::Result<String> {
    let mut pins_dirty = false;
    let mut file_writes = Vec::new();
    let mut summaries = Vec::new();

    for (_package_name, outcome) in outcomes {
        match outcome.0 {
            OutcomeKind::UpdatePin {
                package_name,
                pin,
                summary_markdown,
            } => {
                if pin_file.packages.get(package_name) != Some(&pin) {
                    pin_file.packages.insert(package_name.to_owned(), pin);
                    pins_dirty = true;
                    summaries.push(summary_markdown);
                }
            }
            OutcomeKind::WriteFile {
                relative_path,
                bytes,
                summary_markdown,
            } => {
                file_writes.push((relative_path, bytes, summary_markdown));
            }
            OutcomeKind::UpToDate { .. } | OutcomeKind::Stale { .. } => (),
        }
    }

    if pins_dirty {
        let content = pin::to_pretty_json_bytes(pin_file)?;
        pin::write_atomic(&root.join(pin::PINS_RELATIVE_PATH), &content)?;
        info!(path = pin::PINS_RELATIVE_PATH, "Wrote pins file");
    }

    for (relative_path, bytes, summary_markdown) in file_writes {
        if pin::write_atomic(&root.join(relative_path), &bytes)? {
            info!(path = relative_path, "Wrote file");
            summaries.push(summary_markdown);
        }
    }

    Ok(summaries.join("\n\n"))
}

fn format_pin_label(pin: &Pin) -> String {
    pin.commit().map_or_else(
        || format!("`{}`", pin.version),
        |commit| format!("`{}` (`{}`)", pin.version, short_commit(commit)),
    )
}

fn format_pin_change(old_pin: Option<&Pin>, new_pin: &Pin) -> String {
    let Some(old) = old_pin else {
        return format!("Added {}.", format_pin_label(new_pin));
    };
    if old.version == new_pin.version {
        if let (Some(old_commit), Some(new_commit)) =
            (old.commit(), new_pin.commit())
            && old_commit != new_commit
        {
            return format!(
                "Updated `{}` to `{}` (`{}`).",
                short_commit(old_commit),
                short_commit(new_commit),
                new_pin.version
            );
        }
        return format!("Refreshed {}.", format_pin_label(new_pin));
    }
    format!(
        "Updated {} to {}.",
        format_pin_label(old),
        format_pin_label(new_pin)
    )
}

fn format_pin_summary(
    package_name: &str,
    old_pin: Option<&Pin>,
    new_pin: &Pin,
    release_notes_url: Option<&str>,
) -> String {
    let headline = format_pin_change(old_pin, new_pin);
    let diff_url = old_pin
        .and_then(|old| github::compare_url(&old.source, &new_pin.source));
    let links = [
        diff_url.as_deref().map(|url| format!("- Diff: {url}")),
        release_notes_url.map(|url| format!("- Release notes: {url}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n");
    if links.is_empty() {
        format!("## {package_name}\n\n{headline}")
    } else {
        format!("## {package_name}\n\n{headline}\n\n{links}")
    }
}

fn short_commit(commit: &str) -> &str {
    commit.get(..SHORT_COMMIT_LENGTH).unwrap_or(commit)
}
