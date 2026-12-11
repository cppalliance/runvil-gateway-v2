//! llama.cpp: finding the model server program, installing the program's
//! own copy (S-13), and running model servers (S-1.7 to S-1.22).
//!
//! At start-up, after the Gateway is already answering, a background thread
//! repairs an interrupted install (S-13.15), looks for the program
//! (S-13.1) and, when nothing at all is found and the program's own
//! llama.cpp folder is missing or empty, installs llama.cpp by itself
//! (S-1.4, S-13.41).
//!
//! Once a start-up model's file is on the computer, its model server is
//! started and watched ([`load`], [`server`]): on a free loopback port
//! (`port`), with its output in its own log (`output`), tied to the
//! Gateway's lifetime ([`job`]). The models' states and the model list are
//! [`models`].
//!
//! The automatic install (`automatic`) takes the latest official
//! release (S-13.4) and the build for this computer's graphics hardware
//! (S-13.5 to S-13.7, S-13.17), checked against GitHub's published digest.
//! The install lives in the program's own llama.cpp folder (S-13.2), with
//! its working folders beside it. The install command (`--install-llama-cpp`,
//! `command`) runs the same install with the backend asked for or the
//! remembered choice (`remember`) and the large-download rule (`size`).
//! When the Gateway's own automatic Vulkan build crashes hard while a model
//! server starts, the start is replayed on the processor ([`fallback`]).
//!
//! The checks of a model's extra options ([`extra_args`], S-11.15) and of a
//! chat template given as text ([`template_check`], S-11.20) are plain
//! functions; [`crate::settings`] says when each applies.

pub(crate) mod children;
pub(crate) mod extra_args;
pub(crate) mod fallback;
pub(crate) mod fetch;
pub(crate) mod find;
pub(crate) mod github;
pub(crate) mod help;
pub(crate) mod install;
pub(crate) mod job;
pub(crate) mod links;
pub(crate) mod load;
pub(crate) mod loads;
pub(crate) mod manage;
pub(crate) mod models;
pub(crate) mod options;
pub(crate) mod output;
pub(crate) mod place;
mod routes;
#[cfg(test)]
pub(crate) mod scratch;
pub(crate) mod server;
pub(crate) mod speed;
pub(crate) mod template_check;
pub(crate) mod unpack;
pub(crate) mod words;

use self as size;
use self::find as record;
use self::find as choose;
use self::find::Found;
use self::find::Lookup;
use self::find::Source;
use self::place::Folders;
use self::place::Repair;
use crate::progress::Progress;
use crate::startup::places::Places;
use crate::system::hardware;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
/// The environment the llama.cpp side reads.
#[derive(Debug, Clone, Default)]
pub(crate) struct Environment {
    /// `RUNVIL_LLAMA_SERVER`.
    pub(crate) llama_server: Option<OsString>,
    /// `PATH`.
    pub(crate) path: Option<OsString>,
    /// `RUNVIL_GITHUB_API_URL`.
    pub(crate) github_api: Option<String>,
    /// `GH_TOKEN`, else `GITHUB_TOKEN` (S-13.8).
    pub(crate) token: Option<String>,
    /// Where the graphics tools are (S-13.5).
    pub(crate) tools: hardware::Tools,
}

impl Environment {
    /// Reads the environment through `var`; empty counts as not set.
    pub(crate) fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let text = |name: &str| set(name).and_then(|value| value.into_string().ok());
        Self {
            llama_server: set("RUNVIL_LLAMA_SERVER"),
            path: set("PATH"),
            github_api: text("RUNVIL_GITHUB_API_URL"),
            token: text("GH_TOKEN").or_else(|| text("GITHUB_TOKEN")),
            tools: hardware::Tools::from_env(&var),
        }
    }
}

impl Source {
    /// The source's name (S-13.22).
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ConfigFile => "config_file",
            Self::Env => "env",
            Self::Own => "own",
            Self::Path => "path",
        }
    }
}

/// The install folder and its working folders, from `places`.
pub(crate) fn folders(places: &Places) -> Folders {
    Folders {
        install: places.llama_dir.clone(),
        download: places.llama_work_dir("download"),
        staging: places.llama_work_dir("staging"),
        rollback: places.llama_work_dir("rollback"),
    }
}

/// What start-up step 8 (S-1.1) is handed once steps 6 and 7 have ended:
/// the model server program, or why there is none (S-1.4).
pub(crate) type Then = Box<dyn FnOnce(Result<PathBuf, String>) + Send>;

/// Starts the background work of start-up steps 6 and 7 (S-1.1): the
/// repair, the stop of leftover model servers (S-1.15), the removal of
/// leftover processor-only copies (S-1.16), the look for the
/// program and, when called for, the automatic install; then, on the same
/// thread, `then` (step 8). `setting` is `[local] llama_server_path`;
/// `record` is the record of running model servers (S-1.14); `manage`
/// learns where the program came from (S-13.22) and shows the automatic
/// install as the llama.cpp job (S-13.26).
pub(crate) fn start_up(
    places: &Places,
    setting: Option<PathBuf>,
    environment: Environment,
    (progress, record): (Progress, self::children::Record),
    manage: Arc<self::manage::Manage>,
    then: Then,
) {
    let folders = folders(places);
    let runtime = places.runtime_dir.clone();
    let started = thread::Builder::new()
        .name("start-up".to_owned())
        .spawn(move || {
            then(in_background(
                (&folders, &record, &manage, &runtime),
                setting.as_deref(),
                &environment,
                &progress,
            ));
        });
    if let Err(error) = started {
        tracing::error!("cannot start looking for llama-server: {error}");
    }
}

/// The work [`start_up`] starts: the program in use, or why there is none.
fn in_background(
    (folders, record, manage, runtime): (
        &Folders,
        &self::children::Record,
        &self::manage::Manage,
        &Path,
    ),
    setting: Option<&Path>,
    environment: &Environment,
    progress: &Progress,
) -> Result<PathBuf, String> {
    let repair = self::place::repair(folders);
    match &repair {
        Repair::Nothing => {}
        Repair::Restored => restored(folders),
        Repair::Failed(reason) => not_restored(folders, reason),
    }
    // Then step 6's stop of the model servers an earlier Gateway left
    // (S-1.15), and the removal of its processor-only copies (S-1.16).
    let stopped = record.stop_leftovers();
    self::fallback::remove(runtime, stopped > 0);
    // And the saved conversations an earlier Gateway left (S-10.18).
    self::loads::saves::remove_leftovers(&runtime.join("llama-slots"));
    let found = look(folders, setting, environment);
    manage.found(source_of(&found, setting));
    if found != Found::Nothing {
        manage.look_ended();
        return program(found);
    }
    if let Some(refusal) = automatic_install_refusal(folders, &repair) {
        tracing::warn!("{refusal}; not installing llama.cpp automatically");
        manage.look_ended();
        return program(found);
    }
    tracing::info!("installing llama.cpp automatically: no llama-server found");
    let installed = self::automatic_install(folders, environment, progress, manage);
    match installed {
        Ok(_) => {
            let found = look(folders, setting, environment);
            manage.found(source_of(&found, setting));
            program(found)
        }
        Err(reason) => {
            tracing::error!("the automatic llama.cpp install failed: {reason}");
            Err(format!(
                "llama.cpp could not be installed automatically ({reason}); install it from the Settings page or with runvil-gateway --install-llama-cpp"
            ))
        }
    }
}

/// Where the program `found` came from (S-13.22): a setting or variable
/// that names nothing still decides, so it counts as that source; `None`
/// when nothing at all was found.
fn source_of(found: &Found, setting: Option<&Path>) -> Option<Source> {
    match found {
        Found::Program(_, source) => Some(*source),
        Found::Error(_) if setting.is_some() => Some(Source::ConfigFile),
        Found::Error(_) => Some(Source::Env),
        Found::Nothing => None,
    }
}

/// The program `found`, or why there is none (S-1.4).
fn program(found: Found) -> Result<PathBuf, String> {
    match found {
        Found::Program(program, _) => Ok(program),
        other => Err(other
            .reason()
            .unwrap_or(self::find::NOTHING_FOUND)
            .to_owned()),
    }
}

/// Why the automatic install must not run, if it must not: it never
/// replaces or deletes a build (S-13.20), so it runs only into a missing or
/// empty install folder, and not while an earlier build waits in the
/// rollback folder because putting it back failed (S-13.15).
fn automatic_install_refusal(folders: &Folders, repair: &Repair) -> Option<String> {
    if matches!(repair, Repair::Failed(_)) || self::find::read(&folders.rollback).is_some() {
        return Some(format!(
            "an earlier llama.cpp install in {} could not be put back",
            folders.rollback.display()
        ));
    }
    if is_empty(&folders.install) {
        return None;
    }
    Some(if self::find::read(&folders.install).is_some() {
        format!(
            "the llama.cpp install in {} is incomplete: its record names a program that is not there",
            folders.install.display()
        )
    } else {
        format!(
            "{} holds files that are not the Gateway's own llama.cpp install",
            folders.install.display()
        )
    })
}

/// Looks for the program (S-13.1) and logs what was found (S-1.4).
fn look(folders: &Folders, setting: Option<&Path>, environment: &Environment) -> Found {
    let found = self::find::find(&Lookup {
        setting,
        variable: environment.llama_server.as_deref(),
        own_dir: &folders.install,
        path: environment.path.as_deref(),
    });
    match &found {
        Found::Program(program, source) => {
            tracing::info!("using llama-server at {}", program.display());
            tracing::debug!("llama-server source: {}", source.name());
        }
        Found::Error(_) | Found::Nothing => {
            let reason = found.reason().unwrap_or_default();
            tracing::warn!("no llama-server found ({reason}); local models are unavailable");
        }
    }
    found
}

/// Whether `folder` is missing or empty.
fn is_empty(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Logs that an interrupted install was put back (S-13.15).
fn restored(folders: &Folders) {
    tracing::warn!(
        "put the llama.cpp install back from {} after an interrupted install",
        folders.rollback.display()
    );
}

/// Logs that putting an interrupted install back failed (S-13.15).
fn not_restored(folders: &Folders, reason: &str) {
    tracing::error!(
        "cannot put the llama.cpp install back from {} after an interrupted install ({reason})",
        folders.rollback.display()
    );
}

use self::find::AUTO;
use self::install::Request;
use self::manage::Manage;
use self::manage::Operation;
use self::manage::Start;
/// The job's message when the automatic install fails (S-13.41).
pub(crate) const FAILED: &str = "The automatic llama.cpp install failed.";

/// Installs llama.cpp into `folders` as S-13.41 says, shown in `manage`'s
/// job; the installed program, or why the install failed. A rate limit to
/// its lookups starts the Gateway's hold (S-13.9).
pub(crate) fn automatic_install(
    folders: &Folders,
    environment: &Environment,
    progress: &Progress,
    manage: &Manage,
) -> Result<PathBuf, String> {
    let start = Start {
        operation: Operation::Install,
        requested_backend: Some(AUTO),
        from_tag: None,
        automatic: true,
    };
    let job = &manage.job;
    let began = job.begin(start);
    // The job is taken before the look counts as ended, so the install
    // route never races it (OVERNIGHT-DECISIONS.md 191).
    manage.look_ended();
    if !began {
        return Err("llama.cpp is already being installed or updated".to_owned());
    }
    let request = Request {
        tag: None,
        backend: Some(AUTO),
        large_allowed: true,
        confirm_with: "",
        job: Some(job),
        hold: Some(&manage.hold),
    };
    let installed = self::install::blocking(folders, environment, progress, request);
    match (&installed, record::read(&folders.install)) {
        (Ok(_), Some(record)) => job.succeed(
            &record.tag,
            false,
            format!("Installed llama.cpp {} ({}).", record.tag, record.backend),
        ),
        (Ok(_), None) => job.fail(FAILED, "the new install has no record"),
        (Err(reason), _) => job.fail(FAILED, reason),
    }
    installed
}

use crate::startup::cli::Install;
use crate::startup::config_file;
use std::process::ExitCode;
/// Runs the install command as `options` ask, in `places`.
pub(crate) fn run(places: &Places, options: &Install) -> ExitCode {
    let installed = config_file::places_without_serving(places).and_then(|places| {
        let environment = Environment::from_env(|name| std::env::var_os(name));
        let request = Request {
            tag: options.tag.as_deref(),
            backend: options.backend.as_deref(),
            large_allowed: options.confirm_large,
            confirm_with: size::COMMAND_OPTION,
            job: None,
            hold: None,
        };
        self::install::blocking(
            &self::folders(&places),
            &environment,
            &Progress::new(),
            request,
        )
    });
    match installed {
        Ok(_) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!("{reason}");
            ExitCode::FAILURE
        }
    }
}

use self::find::BACKENDS;
use self::find::Choice;
use self::find::Picked;
use self::find::Platform;
use self::find::Record;
use self::github::Release;
use crate::system::hardware::Hardware;
/// What an install installs and records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decided {
    /// The backend tried first.
    pub(crate) choice: Choice,
    /// For a remembered backend: the automatic choice, installed when the
    /// release has no build for it.
    pub(crate) fallback: Option<Choice>,
    /// What the record keeps as `backend_choice`.
    pub(crate) backend_choice: String,
    /// Why the remembered backend cannot be used on this computer, when it
    /// cannot (`choice` is then the automatic choice).
    pub(crate) unavailable: Option<String>,
}

/// What to install (S-13.6, S-13.19): `asked` (`--backend`), else the
/// choice `record` remembers, else the automatic choice.
pub(crate) fn decide(
    asked: Option<&str>,
    record: Option<&Record>,
    hardware: &Hardware,
    platform: Platform,
) -> Result<Decided, String> {
    if let Some(asked) = asked {
        return Ok(Decided {
            choice: choose::choose(Some(asked), None, hardware, platform)?,
            fallback: None,
            backend_choice: asked.to_owned(),
            unavailable: None,
        });
    }
    let automatic = choose::automatic(hardware, platform);
    let remembered = record.map(|record| {
        record
            .backend_choice
            .clone()
            .unwrap_or_else(|| record.backend.clone())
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
        return Err(choose::unsupported(&remembered));
    }
    Ok(
        match choose::choose(None, Some(&remembered), hardware, platform) {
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

/// The build of `release` for `decided` (S-13.7), and whether the record
/// marks the remembered choice unavailable: when the release has no build
/// for a remembered backend, the automatic choice's build, with the
/// reason and S-13.19's line logged.
pub(crate) fn pick<'a>(
    release: &'a Release,
    decided: &Decided,
    hardware: &Hardware,
    platform: Platform,
) -> Result<(Picked<'a>, bool), String> {
    match self::find::pick(release, decided.choice, hardware, platform) {
        Ok(picked) => Ok((picked, decided.unavailable.is_some())),
        Err(reason) => {
            let Some(automatic) = decided.fallback else {
                return Err(reason);
            };
            tracing::info!("{reason}");
            tracing::info!("{}", unavailable_text(&decided.backend_choice));
            Ok((
                self::find::pick(release, automatic, hardware, platform)?,
                true,
            ))
        }
    }
}

/// S-13.19's line when the remembered `backend` has no build here.
pub(crate) fn unavailable_text(backend: &str) -> String {
    format!(
        "the {backend} backend chosen earlier isn't available here; installing the automatic choice"
    )
}

/// The largest download allowed without a confirmation, in bytes.
pub(crate) const LIMIT: u64 = 1_000_000_000;

/// The install command's confirmation (S-1.6).
pub(crate) const COMMAND_OPTION: &str = "--confirm-large";

/// The bytes `picked` downloads: the build file and NVIDIA's libraries
/// file, as GitHub lists them.
pub(crate) fn download_bytes(picked: &Picked<'_>) -> u64 {
    picked
        .build
        .size
        .saturating_add(picked.runtime.map_or(0, |runtime| runtime.size))
}

/// S-13.10's check: `Ok` when `picked` is within the limit or `confirmed`;
/// the refusal names the confirmation `confirm_with`.
pub(crate) fn check(
    picked: &Picked<'_>,
    confirmed: bool,
    confirm_with: &str,
) -> Result<(), String> {
    let bytes = download_bytes(picked);
    if bytes > LIMIT && !confirmed {
        Err(too_large(picked.backend, bytes, confirm_with))
    } else {
        Ok(())
    }
}

/// S-13.10's refusal for a `backend` build of `bytes`, naming the
/// confirmation `confirm_with` (S-13.10's `confirm_large` on the routes).
pub(crate) fn too_large(backend: &str, bytes: u64, confirm_with: &str) -> String {
    format!(
        "the {backend} build is {} GB, over the 1 GB limit; ask again with {confirm_with} to download it",
        gigabytes(bytes)
    )
}

/// Whether `reason` is S-13.10's refusal naming the confirmation
/// `confirm_with`.
pub(crate) fn is_too_large(reason: &str, confirm_with: &str) -> bool {
    reason.starts_with("the ")
        && reason.ends_with(&format!(
            " GB, over the 1 GB limit; ask again with {confirm_with} to download it"
        ))
}

/// Bytes as decimal gigabytes with one decimal, for people.
fn gigabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_add(50_000_000) / 100_000_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

#[cfg(test)]
#[path = "llama-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "llama-remember-tests.rs"]
mod remember_tests;

#[cfg(test)]
#[path = "llama-size-tests.rs"]
mod size_tests;
