//! Digest-verified `llama.cpp` GitHub release installation with remembered
//! backend fallback, >1 GB confirmation gating, CUDA runtime extraction, and
//! staged rollback.

use crate::error::LlamaError;
use crate::find::{self as record, AUTO, BACKENDS, Choice, Picked, Platform, Record, RecordFields};
use crate::github::{GitHub, Release};
use crate::hold::Hold;
use crate::place::{self, Folders};
use gateway_platform::{
    GitHubAsset as Asset, Hardware, HardwareTools, Progress, Task, download_github_asset,
};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const RUNTIME_FOLDER: &str = "cudart";
pub(crate) const LIMIT: u64 = 1_000_000_000;

/// CLI flag name used in `--install-llama-cpp` >1 GB confirmation prompts.
pub const COMMAND_OPTION: &str = "--confirm-large";

const UNPACKING: f64 = 0.9;
const TRYING: f64 = 0.95;
const PLACING: f64 = 0.98;

/// Environment variables and GPU probe tools inspected during `llama.cpp`
/// discovery and installation. `Debug` redacts `token`.
#[derive(Clone, Default)]
pub struct Environment {
    /// `RUNVIL_LLAMA_SERVER`.
    pub llama_server: Option<OsString>,
    /// `PATH`.
    pub path: Option<OsString>,
    /// `RUNVIL_GITHUB_API_URL`.
    pub github_api: Option<String>,
    /// `GH_TOKEN`, else `GITHUB_TOKEN`.
    pub token: Option<String>,
    /// GPU/hardware probe tool overrides.
    pub tools: HardwareTools,
}

impl fmt::Debug for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Environment")
            .field("llama_server", &self.llama_server)
            .field("path", &self.path)
            .field("github_api", &self.github_api)
            .field("token", &self.token.as_ref().map(|_| "<hidden>"))
            .field("tools", &self.tools)
            .finish()
    }
}

impl Environment {
    /// Reads `Environment` through `var` (empty values count as unset).
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let text = |name: &str| set(name).and_then(|value| value.into_string().ok());
        Self {
            llama_server: set("RUNVIL_LLAMA_SERVER"),
            path: set("PATH"),
            github_api: text("RUNVIL_GITHUB_API_URL"),
            token: text("GH_TOKEN").or_else(|| text("GITHUB_TOKEN")),
            tools: HardwareTools::from_env(&var),
        }
    }
}

pub(crate) type StepSink<'a> = &'a dyn Fn(&str, String, f64);

/// Parameters for one `llama.cpp` installation run.
#[derive(Clone, Copy, Default)]
pub struct Request<'a> {
    /// Specific release tag (`b12503`), or `None` for latest.
    pub tag: Option<&'a str>,
    /// Requested backend (`auto` or backend name), or `None` for remembered.
    pub backend: Option<&'a str>,
    /// Whether downloads over 1 GB are permitted without refusing.
    pub large_allowed: bool,
    /// Flag/parameter name cited in >1 GB refusal messages.
    pub confirm_with: &'a str,
    on_step: Option<StepSink<'a>>,
    /// Optional shared GitHub rate-limit hold.
    pub hold: Option<&'a Hold>,
}

impl<'a> Request<'a> {
    /// Creates an install request citing `confirm_with` on >1 GB unconfirmed
    /// downloads.
    #[must_use]
    pub const fn new(confirm_with: &'a str) -> Self {
        Self {
            tag: None,
            backend: None,
            large_allowed: false,
            confirm_with,
            on_step: None,
            hold: None,
        }
    }

    /// Sets the target release tag (`b12503`), or `None` for latest.
    #[must_use]
    pub const fn with_tag(mut self, tag: Option<&'a str>) -> Self {
        self.tag = tag;
        self
    }

    /// Sets the requested backend (`auto` or backend name), or `None` for remembered.
    #[must_use]
    pub const fn with_backend(mut self, backend: Option<&'a str>) -> Self {
        self.backend = backend;
        self
    }

    /// Sets whether downloads over 1 GB are permitted without refusing.
    #[must_use]
    pub const fn with_large_allowed(mut self, large_allowed: bool) -> Self {
        self.large_allowed = large_allowed;
        self
    }

    /// Attaches a shared GitHub rate-limit [`Hold`].
    #[must_use]
    pub const fn with_hold(mut self, hold: &'a Hold) -> Self {
        self.hold = Some(hold);
        self
    }

    /// Attaches a step-progress callback (`phase`, `message`, `progress_0_to_1`).
    #[must_use]
    pub fn with_step_sink(mut self, sink: &'a impl Fn(&str, String, f64)) -> Self {
        self.on_step = Some(sink);
        self
    }
}

impl fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("tag", &self.tag)
            .field("backend", &self.backend)
            .field("large_allowed", &self.large_allowed)
            .field("confirm_with", &self.confirm_with)
            .field("has_step_sink", &self.on_step.is_some())
            .field("hold", &self.hold)
            .finish()
    }
}

pub(crate) struct Plan<'a> {
    pub(crate) github: &'a GitHub,
    pub(crate) folders: &'a Folders,
    pub(crate) request: Request<'a>,
    pub(crate) hardware: &'a Hardware,
    pub(crate) platform: Platform,
    pub(crate) progress: &'a Progress,
    pub(crate) version_limit: Duration,
}

/// Runs a full `llama.cpp` hardware probe and release installation on a
/// dedicated single-threaded Tokio runtime.
///
/// # Errors
/// Returns [`LlamaError`] if probing, downloading, verifying, or switching fails.
pub fn blocking(
    folders: &Folders,
    environment: &Environment,
    progress: &Progress,
    request: Request<'_>,
) -> Result<PathBuf, LlamaError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| LlamaError::Setup {
            message: format!("cannot start the download's async runtime ({error})"),
        })?;
    let github = github_for(environment, &request)?;
    let looking = "looking at this computer's graphics hardware...";
    tracing::info!("{looking}");
    step(request.on_step, "hardware", looking.to_owned(), 0.0);
    let hardware = environment.tools.probe_once();
    tracing::debug!("graphics hardware: {hardware:?}");
    let plan = Plan {
        github: &github,
        folders,
        request,
        hardware: &hardware,
        platform: Platform::this(),
        progress,
        version_limit: place::VERSION_LIMIT,
    };
    runtime.block_on(install_plan(&plan))
}

/// Builds a [`GitHub`] client configured from `environment` and optional rate-limit
/// `hold` (`request.hold`).
///
/// # Errors
/// Returns [`LlamaError::Setup`] if the HTTP client cannot be constructed.
pub fn github_for(environment: &Environment, request: &Request<'_>) -> Result<GitHub, LlamaError> {
    let github = GitHub::new(
        environment.github_api.as_deref(),
        environment.token.as_deref(),
    )?;
    Ok(match request.hold {
        Some(hold) => github.with_hold(hold.clone()),
        None => github,
    })
}

pub(crate) async fn install_plan(plan: &Plan<'_>) -> Result<PathBuf, LlamaError> {
    let mut downloading = false;
    let installed = steps(plan, &mut downloading).await;
    if installed.is_err() && downloading {
        let _ = fs::remove_dir_all(&plan.folders.download);
        let _ = fs::remove_dir_all(&plan.folders.staging);
    }
    installed
}

pub(crate) fn megabytes(bytes: u64) -> String {
    let tenths = (bytes + 50_000) / 100_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

pub(crate) fn downloading_text(tag: &str, backend: &str, percent: u64) -> String {
    format!("Installing llama.cpp {tag} ({backend} build): {percent}%")
}

pub(crate) fn phase_text(tag: &str, phase: &str) -> String {
    format!("Installing llama.cpp {tag}: {phase}")
}

/// Computes whole-number percentage `done * 100 / total` (`0..=100`).
#[must_use]
pub fn percent(done: u64, total: u64) -> u64 {
    if total == 0 {
        0
    } else {
        u64::try_from(u128::from(done) * 100 / u128::from(total))
            .unwrap_or(100)
            .min(100)
    }
}

/// Maps download progress `(done, total)` onto the `[0.0, 0.9]` job progress
/// band.
#[must_use]
pub fn downloading_progress(done: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let permille = u128::from(done.min(total)) * 900 / u128::from(total);
    f64::from(u32::try_from(permille).unwrap_or(900)) / 1000.0
}

fn step(sink: Option<StepSink<'_>>, phase: &str, message: String, progress: f64) {
    if let Some(sink) = sink {
        sink(phase, message, progress);
    }
}

fn announce(plan: &Plan<'_>, tag: &str, picked: &Picked<'_>) {
    let chosen = format!(
        "llama.cpp {tag} ({} build, {}, {} MB) into {}",
        picked.backend,
        picked.build.name,
        megabytes(picked.build.size),
        plan.folders.install.display()
    );
    tracing::info!("{chosen}");
    step(plan.request.on_step, "release", chosen, 0.0);
}

fn published_sha256(asset: &Asset) -> Result<String, LlamaError> {
    asset.sha256().ok_or_else(|| LlamaError::Install {
        message: format!(
            "no published SHA-256 for {}; not installing an unchecked build",
            asset.name
        ),
    })
}

fn from_github(plan: &Plan<'_>, tag: &str, file: &Asset) -> Result<(), LlamaError> {
    if plan.github.trusts_file(&file.browser_download_url) {
        Ok(())
    } else {
        Err(LlamaError::Install {
            message: format!(
                "release {tag} lists {} at {}, which is not one of GitHub's addresses",
                file.name, file.browser_download_url
            ),
        })
    }
}

fn repair_first(folders: &Folders) -> Result<(), LlamaError> {
    match place::repair(folders) {
        place::Repair::Nothing => Ok(()),
        place::Repair::Restored => {
            tracing::warn!(
                "put back the earlier llama.cpp install from {}",
                folders.rollback.display()
            );
            Ok(())
        }
        place::Repair::Failed(reason) => {
            tracing::error!(
                "cannot put back the earlier llama.cpp install from {}: {reason}",
                folders.rollback.display()
            );
            Err(LlamaError::Install {
                message: format!(
                    "an earlier llama.cpp install in {} could not be put back ({reason}); not installing",
                    folders.rollback.display()
                ),
            })
        }
    }
}

fn write_record(staging: &Path, record: &Record) -> Result<(), LlamaError> {
    record::write(staging, record).map_err(|error| LlamaError::Install {
        message: format!(
            "cannot write the install record in {} ({error})",
            staging.display()
        ),
    })
}

async fn steps(plan: &Plan<'_>, downloading: &mut bool) -> Result<PathBuf, LlamaError> {
    let folders = plan.folders;
    repair_first(folders)?;
    let decided = decide(
        plan.request.backend,
        record::read(&folders.install).as_ref(),
        plan.hardware,
        plan.platform,
    )
    .map_err(|message| LlamaError::Install { message })?;
    if let Some(why) = &decided.unavailable {
        tracing::info!("{why}");
        tracing::info!("{}", unavailable_text(&decided.backend_choice));
    }
    let release = plan.github.chosen_release(plan.request.tag).await?;
    let (picked, unavailable) = pick_decided(&release, &decided, plan.hardware, plan.platform)
        .map_err(|message| LlamaError::Install { message })?;
    if let Some(why) = &picked.step_down {
        tracing::info!("{why}");
    }
    let (tag, backend) = (release.tag_name.as_str(), picked.backend);
    let sha256 = published_sha256(picked.build)?;
    let runtime_sha256 = picked.runtime.map(published_sha256).transpose()?;
    for file in std::iter::once(picked.build).chain(picked.runtime) {
        from_github(plan, tag, file)?;
    }
    announce(plan, tag, &picked);
    check_size(
        &picked,
        plan.request.large_allowed,
        plan.request.confirm_with,
    )?;
    *downloading = true;
    let task = plan
        .progress
        .begin(downloading_text(tag, backend.as_str(), 0));
    let total = download_bytes(&picked);
    let archive = download(
        plan,
        (tag, backend.as_str()),
        (picked.build, &sha256),
        (&folders.download, 0, total),
        &task,
    )
    .await?;
    let runtime_archive = match (picked.runtime, &runtime_sha256) {
        (Some(runtime), Some(runtime_sha256)) => Some(
            download(
                plan,
                (tag, backend.as_str()),
                (runtime, runtime_sha256),
                (
                    &folders.download.join(RUNTIME_FOLDER),
                    picked.build.size,
                    total,
                ),
                &task,
            )
            .await?,
        ),
        _ => None,
    };
    let phase = |name: &str, short: &str, progress: f64| {
        tracing::info!("{name}");
        task.say(phase_text(tag, name));
        step(plan.request.on_step, short, name.to_owned(), progress);
    };
    phase("unpacking", "unpacking", UNPACKING);
    let relative = stage_build(plan, tag, &task, &archive, runtime_archive.as_deref())?;
    let binary = record::with_slashes(&relative);
    let record = Record::new(RecordFields {
        tag: tag.to_owned(),
        backend,
        asset: picked.build.name.clone(),
        sha256,
        size_bytes: picked.build.size,
        binary,
        installed_at: record::utc_seconds(SystemTime::now())?,
        backend_choice: Some(decided.backend_choice),
        backend_choice_unavailable: unavailable,
        runtime_asset: picked.runtime.map(|runtime| runtime.name.clone()),
        runtime_sha256,
    })
    .ok_or_else(|| LlamaError::Install {
        message: "the build's llama-server path is not a safe relative path".to_owned(),
    })?;
    write_record(&folders.staging, &record)?;
    phase("switching to the new build", "switching", PLACING);
    place::put_in_place(folders).map_err(|message| LlamaError::Install { message })?;
    let installed = folders.install.join(relative);
    tracing::info!("installed llama.cpp {tag} ({backend})");
    tracing::info!("installed: {}", installed.display());
    Ok(installed)
}

fn stage_build(
    plan: &Plan<'_>,
    tag: &str,
    task: &Task,
    archive: &Path,
    runtime_archive: Option<&Path>,
) -> Result<PathBuf, LlamaError> {
    let folders = plan.folders;
    gateway_platform::unpack(archive, &folders.staging).map_err(|error| LlamaError::Install {
        message: error.to_string(),
    })?;
    let program = place::program_in(&folders.staging).ok_or_else(|| LlamaError::Install {
        message: "the build has no llama-server".to_owned(),
    })?;
    if let Some(runtime_archive) = runtime_archive {
        let beside = program.parent().unwrap_or(&folders.staging);
        gateway_platform::unpack_beside(runtime_archive, beside).map_err(|error| {
            LlamaError::Install {
                message: error.to_string(),
            }
        })?;
    }
    let _ = fs::remove_dir_all(&folders.download);
    let trying = "trying the new llama-server";
    tracing::info!("{trying}");
    task.say(phase_text(tag, trying));
    step(plan.request.on_step, "trying", trying.to_owned(), TRYING);
    place::try_version(&program, plan.version_limit)
        .map_err(|message| LlamaError::Install { message })?;
    program
        .strip_prefix(&folders.staging)
        .map(Path::to_path_buf)
        .map_err(|error| LlamaError::Install {
            message: error.to_string(),
        })
}

async fn download(
    plan: &Plan<'_>,
    (tag, backend): (&str, &str),
    (file, sha256): (&Asset, &str),
    (folder, done, total): (&Path, u64, u64),
    task: &Task,
) -> Result<PathBuf, LlamaError> {
    let message = format!("downloading {} ({} MB)", file.name, megabytes(file.size));
    tracing::info!("{message}");
    let mut logged = percent(done, total) / 10;
    let mut on_progress = |now: u64, _: u64| {
        let pct = percent(done + now, total);
        let fraction = downloading_progress(done + now, total);
        step(
            plan.request.on_step,
            "downloading",
            message.clone(),
            fraction,
        );
        task.say(downloading_text(tag, backend, pct));
        if pct / 10 > logged {
            logged = pct / 10;
            tracing::info!("downloading: {}%", logged * 10);
        }
    };
    download_github_asset(
        plan.github.client(),
        tag,
        file,
        sha256,
        folder,
        &mut on_progress,
    )
    .await
    .map_err(|error| LlamaError::Install {
        message: error.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decided {
    pub(crate) choice: Choice,
    pub(crate) fallback: Option<Choice>,
    pub(crate) backend_choice: String,
    pub(crate) unavailable: Option<String>,
}

pub(crate) fn decide(
    asked: Option<&str>,
    record: Option<&Record>,
    hardware: &Hardware,
    platform: Platform,
) -> Result<Decided, String> {
    if let Some(asked) = asked {
        return Ok(Decided {
            choice: record::choose(Some(asked), None, hardware, platform)?,
            fallback: None,
            backend_choice: asked.to_owned(),
            unavailable: None,
        });
    }
    let automatic = record::automatic(hardware, platform);
    let remembered = record.map(|record| {
        record
            .backend_choice
            .clone()
            .unwrap_or_else(|| record.backend.as_str().to_owned())
    });
    let Some(remembered) = remembered.filter(|choice| choice != AUTO) else {
        return Ok(Decided {
            choice: automatic,
            fallback: None,
            backend_choice: AUTO.to_owned(),
            unavailable: None,
        });
    };
    if !BACKENDS.contains(&remembered.as_str()) {
        return Err(record::unsupported(&remembered));
    }
    Ok(
        match record::choose(None, Some(&remembered), hardware, platform) {
            Ok(choice) => Decided {
                choice,
                fallback: Some(automatic),
                backend_choice: remembered,
                unavailable: None,
            },
            Err(why) => Decided {
                choice: automatic,
                fallback: None,
                backend_choice: remembered,
                unavailable: Some(why),
            },
        },
    )
}

pub(crate) fn pick_decided<'a>(
    release: &'a Release,
    decided: &Decided,
    hardware: &Hardware,
    platform: Platform,
) -> Result<(Picked<'a>, bool), String> {
    match record::pick(release, decided.choice, hardware, platform) {
        Ok(picked) => Ok((picked, decided.unavailable.is_some())),
        Err(reason) => {
            let Some(automatic) = decided.fallback else {
                return Err(reason);
            };
            tracing::info!("{reason}");
            tracing::info!("{}", unavailable_text(&decided.backend_choice));
            Ok((record::pick(release, automatic, hardware, platform)?, true))
        }
    }
}

pub(crate) fn unavailable_text(backend: &str) -> String {
    format!(
        "the {backend} backend chosen earlier isn't available here; installing the automatic choice"
    )
}

pub(crate) fn download_bytes(picked: &Picked<'_>) -> u64 {
    picked
        .build
        .size
        .saturating_add(picked.runtime.map_or(0, |runtime| runtime.size))
}

pub(crate) fn check_size(
    picked: &Picked<'_>,
    confirmed: bool,
    confirm_with: &str,
) -> Result<(), LlamaError> {
    let bytes = download_bytes(picked);
    if bytes > LIMIT && !confirmed {
        Err(LlamaError::LargeDownloadUnconfirmed {
            message: too_large(picked.backend.as_str(), bytes, confirm_with),
        })
    } else {
        Ok(())
    }
}

/// Resolves the `(asset_name, total_download_bytes)` for `backend` (`"auto"` or
/// one of [`BACKENDS`]) in `release`.
///
/// # Errors
/// Returns [`LlamaError::Install`] if `backend` is unavailable on `hardware` /
/// `platform` or missing from `release`.
pub fn release_backend_build(
    backend: &str,
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
) -> Result<(String, u64), LlamaError> {
    let choice = record::choose(Some(backend), None, hardware, platform)
        .map_err(|message| LlamaError::Install { message })?;
    let picked = record::pick(release, choice, hardware, platform)
        .map_err(|message| LlamaError::Install { message })?;
    Ok((picked.build.name.clone(), download_bytes(&picked)))
}

/// Download size in bytes of `installed.backend`'s asset in `release`, when
/// present.
#[must_use]
pub fn release_backend_size(
    backend: record::Backend,
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
) -> Option<u64> {
    let choice = record::Choice {
        backend,
        automatic: false,
    };
    record::pick(release, choice, hardware, platform)
        .ok()
        .map(|picked| download_bytes(&picked))
}

/// Verifies pre-stop backend switch checks, returning `Ok(true)` if
/// the selected build asset is already the installed asset, or `Ok(false)` if a
/// new archive must be downloaded.
///
/// # Errors
/// Returns [`LlamaError::Install`] or [`LlamaError::LargeDownloadUnconfirmed`].
pub fn check_switch_release_build(
    backend: &str,
    installed: &Record,
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
    confirm_large: bool,
    confirm_with: &str,
) -> Result<bool, LlamaError> {
    let decided = decide(Some(backend), Some(installed), hardware, platform)
        .map_err(|message| LlamaError::Install { message })?;
    let (picked, unavailable) = pick_decided(release, &decided, hardware, platform)
        .map_err(|message| LlamaError::Install { message })?;
    if unavailable
        || decided.backend_choice != backend
        || (backend != AUTO && picked.backend.as_str() != backend)
    {
        return Err(LlamaError::Install {
            message: format!("No {backend} llama.cpp build is available for this machine."),
        });
    }
    let same = picked.build.name == installed.asset && release.tag_name == installed.tag;
    if !same {
        check_size(&picked, confirm_large, confirm_with)?;
    }
    Ok(same)
}

pub(crate) fn too_large(backend: &str, bytes: u64, confirm_with: &str) -> String {
    format!(
        "the {backend} build is {} GB, over the 1 GB limit; ask again with {confirm_with} to download it",
        gigabytes(bytes)
    )
}

fn gigabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_add(50_000_000) / 100_000_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

#[cfg(test)]
#[path = "install-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "remember-tests.rs"]
mod remember_tests;

#[cfg(test)]
#[path = "size-tests.rs"]
mod size_tests;
