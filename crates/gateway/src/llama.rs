//! `llama.cpp` startup coordination, CLI install subcommand, multi-model state
//! table (`models`), idle eviction / slot saves (`loads`), release management
//! (`manage`), and OpenAPI routes (`routes`), backed by [`gateway_llama`].

pub(crate) mod load;
pub(crate) mod loads;
pub(crate) mod manage;
pub(crate) mod models;
mod routes;
#[cfg(test)]
pub(crate) mod scratch;
pub(crate) mod words;

pub(crate) mod links {
    pub(crate) use gateway_library::{
        ollama_links_folder as folder, prepare_ollama_links as prepare,
    };
}

pub(crate) use gateway_llama::InstallEnv as Environment;

pub(crate) mod children {
    pub(crate) use gateway_llama::ChildrenRecord as Record;
}

pub(crate) mod extra_args {
    pub(crate) use gateway_llama::{
        MANAGED_FLAGS as MANAGED, WINDOWS_COMMAND_BUDGET, max_extra_args_bytes as max_bytes,
    };
}

pub(crate) mod fallback {
    pub(crate) use gateway_llama::{
        Fallback, FallbackReason as Reason, SharedSource, remove_leftover_copies as remove,
    };
}

pub(crate) mod find {
    pub(crate) use gateway_llama::{
        AUTO_BACKEND as AUTO, BACKENDS, Platform, ProgramSource as Source, Record,
        automatic_backend, automatic_release_backend, find_binary as find,
        read_install_record as read, utc_seconds, write_install_record as write,
    };

    pub(crate) fn check_name(value: &str) -> Result<String, String> {
        gateway_llama::check_backend_name(value).map_err(|error| error.to_string())
    }
}

pub(crate) mod github {
    pub(crate) use gateway_llama::{
        GitHub, LLAMA_GITHUB_REPO as REPO, Release, is_build_tag, tag_allowed,
    };
}

pub(crate) mod help {
    pub(crate) use gateway_llama::{
        HELP_LIMIT, Help, HelpCache as Cache, default_parallel_slots, probe_help as read,
        slots_folder,
    };
}

pub(crate) mod install {
    pub(crate) use gateway_llama::{
        InstallRequest as Request, check_switch_release_build, github_for,
        install_release_blocking as blocking, percent, release_backend_build, release_backend_size,
    };
}

pub(crate) mod options {
    pub(crate) use gateway_llama::{LoadOptions, OptionInputs as Inputs};
}

pub(crate) mod place {
    pub(crate) use gateway_llama::{Folders, repair_install as repair};
}

pub(crate) mod server {
    pub(crate) use gateway_llama::{
        CANCELLED, LaunchSpec as Launch, LoadLimits as Limits, Ports, Server, server_name,
    };
}

pub(crate) mod speed {
    pub(crate) use gateway_llama::Speed;
}

pub(crate) mod template_check {
    pub(crate) use gateway_llama::{
        THINKING_LEVELS as LEVELS, Template, TemplateKind as Kind, Thinking, takes_tools,
    };
}

use crate::progress::Progress;
use crate::startup::cli::Install;
use crate::startup::config_file;
use crate::startup::places::Places;
use gateway_llama::{
    AUTO_BACKEND as AUTO, CONFIRM_LARGE_FLAG, Folders, Found, InstallRequest as Request, Lookup,
    NOTHING_FOUND, ProgramSource as Source,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;

/// Install folder and working folders from `places`.
pub(crate) fn folders(places: &Places) -> Folders {
    Folders {
        install: places.llama_dir.clone(),
        download: places.llama_work_dir("download"),
        staging: places.llama_work_dir("staging"),
        rollback: places.llama_work_dir("rollback"),
    }
}

/// Callback invoked once startup steps 6 and 7 finish resolving `llama-server`.
pub(crate) type Then = Box<dyn FnOnce(Result<PathBuf, String>) + Send>;

/// Spawns background startup steps 6 and 7: rollback repair, stopping
/// leftover model servers, removing leftover CPU copies,
/// locating `llama-server`, and running the automatic install when needed.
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
    let repair_failed = match self::place::repair(folders) {
        Ok(false) => false,
        Ok(true) => {
            restored(folders);
            false
        }
        Err(error) => {
            not_restored(folders, &error.to_string());
            true
        }
    };
    let stopped = record.stop_leftovers();
    self::fallback::remove(runtime, stopped > 0);
    self::loads::saves::remove_leftovers(&runtime.join("llama-slots"));
    let found = look(folders, setting, environment);
    manage.found(source_of(&found, setting));
    if found != Found::Nothing {
        manage.look_ended();
        return program(found);
    }
    if let Some(refusal) = automatic_install_refusal(folders, repair_failed) {
        tracing::warn!("{refusal}; not installing llama.cpp automatically");
        manage.look_ended();
        return program(found);
    }
    tracing::info!("installing llama.cpp automatically: no llama-server found");
    let installed = automatic_install(folders, environment, progress, manage);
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

fn source_of(found: &Found, setting: Option<&Path>) -> Option<Source> {
    match found {
        Found::Program(_, source) => Some(*source),
        Found::Error(_) if setting.is_some() => Some(Source::ConfigFile),
        Found::Error(_) => Some(Source::Env),
        Found::Nothing => None,
    }
}

fn program(found: Found) -> Result<PathBuf, String> {
    match found {
        Found::Program(program, _) => Ok(program),
        other => Err(other.reason().unwrap_or(NOTHING_FOUND).to_owned()),
    }
}

fn automatic_install_refusal(folders: &Folders, repair_failed: bool) -> Option<String> {
    if repair_failed || self::find::read(&folders.rollback).is_some() {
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

pub(crate) fn is_empty(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Ok(mut entries) => entries.next().is_none(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

fn restored(folders: &Folders) {
    tracing::warn!(
        "put the llama.cpp install back from {} after an interrupted install",
        folders.rollback.display()
    );
}

fn not_restored(folders: &Folders, reason: &str) {
    tracing::error!(
        "cannot put the llama.cpp install back from {} after an interrupted install ({reason})",
        folders.rollback.display()
    );
}

pub(crate) const FAILED: &str = "The automatic llama.cpp install failed.";

pub(crate) fn automatic_install(
    folders: &Folders,
    environment: &Environment,
    progress: &Progress,
    manage: &self::manage::Manage,
) -> Result<PathBuf, String> {
    let start = self::manage::Start {
        operation: self::manage::Operation::Install,
        requested_backend: Some(AUTO),
        from_tag: None,
        automatic: true,
    };
    let job = &manage.job;
    let began = job.begin(start);
    manage.look_ended();
    if !began {
        return Err("llama.cpp is already being installed or updated".to_owned());
    }
    let sink = |phase: &str, message: String, fraction: f64| {
        job.step(phase, message, fraction);
    };
    let request = Request::new("")
        .with_backend(Some(AUTO))
        .with_large_allowed(true)
        .with_hold(&manage.hold)
        .with_step_sink(&sink);
    let installed = self::install::blocking(folders, environment, progress.inner(), request)
        .map_err(|error| error.to_string());
    match (&installed, self::find::read(&folders.install)) {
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

/// Runs `runvil-gateway --install-llama-cpp`.
pub(crate) fn run(places: &Places, options: &Install) -> ExitCode {
    let installed = config_file::places_without_serving(places).and_then(|places| {
        let environment = Environment::from_env(|name| std::env::var_os(name));
        let request = Request::new(CONFIRM_LARGE_FLAG)
            .with_tag(options.tag.as_deref())
            .with_backend(options.backend.as_deref())
            .with_large_allowed(options.confirm_large);
        self::install::blocking(
            &self::folders(&places),
            &environment,
            &gateway_platform::Progress::new(),
            request,
        )
        .map_err(|error| error.to_string())
    });
    match installed {
        Ok(_) => ExitCode::SUCCESS,
        Err(reason) => {
            tracing::error!("{reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "llama-tests.rs"]
mod tests;
