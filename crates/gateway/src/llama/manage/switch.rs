//! Switching builds: `POST /admin/llama/backend`.
//!
//! The body is checked first (400 with `param`, nothing else happens).
//! Then the answer is always 200 `{"started", "reason", "message", "job"}`,
//! by S-13.32's steps in order: (1) a job running: not started, the job
//! unchanged; (2) the job is taken (operation `switch`); (3) the program
//! not the Gateway's own; (4) the latest release looked up again, forced
//! (a kept success is used during a rate-limit hold, S-13.9), within the
//! update check's overall limit; (5) no build
//! for the backend asked for against it; (6) the remembered
//! choice already that backend and applied: `success`; (7)
//! started. Each refusal from (3) ends the job; a request that goes away
//! between (2) and (7) ends it too. The background step is in
//! `switch_run`.

use crate::http::error::ApiError;
use crate::llama::find as record;
use crate::llama::find::Platform;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::find::automatic_release_backend;
use crate::llama::github::Release;
use crate::llama::install::release_backend_build;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::manage::View;
use crate::llama::manage::applied;
use crate::llama::manage::install_route::STILL_LOOKING;
use crate::llama::manage::remembered;
use gateway_platform::Hardware;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
/// The backends a switch may ask for, exact text.
const CHOICES: [&str; 5] = ["auto", "cpu", "cuda", "rocm", "vulkan"];

/// Step (1)'s message.
pub(in crate::llama) const RUNNING: &str = "Another llama.cpp install is already running.";

/// Step (3)'s message for `[local] llama_server_path`.
pub(in crate::llama) const CONFIG_FILE: &str = "llama_server_path in gateway.toml names the llama-server to use; the Gateway won't replace it. Switch that build yourself, or remove the setting to use the Gateway's own install.";

/// Step (3)'s message for `RUNVIL_LLAMA_SERVER`.
pub(in crate::llama) const ENV: &str = "RUNVIL_LLAMA_SERVER names the llama-server to use; the Gateway won't replace it. Switch that build yourself, or unset it to use the Gateway's own install.";

/// Step (3)'s message for a program that is not the Gateway's own.
pub(in crate::llama) const NOT_MANAGED: &str = "This llama.cpp was not installed by the Gateway, so its backend cannot be switched from here. Install the Gateway's own copy with runvil-gateway --install-llama-cpp.";

/// Step (4)'s message.
pub(in crate::llama) const RELEASE_UNAVAILABLE: &str =
    "Could not verify the available llama.cpp backends. Try again online.";

/// Request body for `POST /admin/llama/backend`. Other keys are ignored.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(rename = "LlamaSwitchRequest")]
pub(in crate::llama) struct SwitchRequest {
    /// `auto`, `cpu`, `cuda`, `rocm` or `vulkan`.
    pub(in crate::llama) backend: String,
    /// Download a build over 1 GB.
    pub(in crate::llama) confirm_large: Option<bool>,
}

/// `POST /admin/llama/backend`'s answer.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LlamaSwitch")]
pub(in crate::llama) struct Switched {
    /// Whether the switch started.
    pub(in crate::llama) started: bool,
    /// Why not, as a code (`llama_switch_running`, `llama_path_configured`,
    /// `llama_not_managed`, `llama_release_unavailable`,
    /// `llama_backend_unavailable`, `llama_backend_selected`); null when
    /// started.
    pub(in crate::llama) reason: Option<&'static str>,
    /// Why not, in words for people; null when started.
    pub(in crate::llama) message: Option<String>,
    /// The llama.cpp job.
    pub(in crate::llama) job: View,
}

/// What the body asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::llama) struct Asked {
    /// `auto`, `cpu`, `cuda`, `rocm` or `vulkan`.
    pub(in crate::llama) backend: String,
    /// Whether a download over 1 GB is confirmed.
    pub(in crate::llama) confirm_large: bool,
}

/// The body: a JSON object with `backend` and, optionally,
/// `confirm_large` (a boolean or null); other keys are ignored.
pub(in crate::llama) fn parse(bytes: &[u8]) -> Result<Asked, ApiError> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| ApiError::malformed(format!("Invalid JSON in request body: {error}")))?;
    let Value::Object(object) = value else {
        return Err(ApiError::malformed(
            "Invalid JSON in request body: expected a JSON object",
        ));
    };
    let backend = match object.get("backend") {
        None => {
            return Err(
                ApiError::malformed("backend: required field is missing").with_param("backend")
            );
        }
        Some(Value::String(backend)) if CHOICES.contains(&backend.as_str()) => backend.clone(),
        Some(_) => {
            return Err(ApiError::malformed(
                "backend: must be one of auto, cpu, cuda, rocm, vulkan",
            )
            .with_param("backend"));
        }
    };
    let confirm_large = match object.get("confirm_large") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(confirm)) => *confirm,
        Some(_) => {
            return Err(ApiError::malformed("confirm_large: must be true or false")
                .with_param("confirm_large"));
        }
    };
    Ok(Asked {
        backend,
        confirm_large,
    })
}

/// A refusal from step (3) on: its reason and message, and whether it
/// ends the job as `success` (`llama_backend_selected`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::llama) struct Refusal {
    /// The code.
    pub(in crate::llama) reason: &'static str,
    /// The words.
    pub(in crate::llama) message: String,
    /// Whether the build asked for is already the one in use.
    pub(in crate::llama) selected: bool,
}

impl Refusal {
    /// A refusal that ends the job as `error`.
    fn error(reason: &'static str, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
            selected: false,
        }
    }
}

/// Step (3): the program not the Gateway's own.
pub(in crate::llama) fn source_refusal(source: Option<Source>) -> Option<Refusal> {
    match source {
        Some(Source::Own) => None,
        Some(Source::ConfigFile) => Some(Refusal::error("llama_path_configured", CONFIG_FILE)),
        Some(Source::Env) => Some(Refusal::error("llama_path_configured", ENV)),
        Some(Source::Path) | None => Some(Refusal::error("llama_not_managed", NOT_MANAGED)),
    }
}

/// Steps (5) and (6) for `backend` against `release`, with the install
/// `record`.
pub(in crate::llama) fn build_refusal(
    backend: &str,
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
    record: Option<&Record>,
) -> Option<Refusal> {
    if release_backend_build(backend, release, hardware, platform).is_err() {
        return Some(Refusal::error(
            "llama_backend_unavailable",
            format!("No {backend} llama.cpp build is available for this machine."),
        ));
    }
    let automatic_build =
        automatic_release_backend(release, hardware, platform).map(gateway_llama::Backend::as_str);
    let chosen = record.is_some_and(|_| remembered(record) == backend);
    (chosen && applied(record, automatic_build)).then(|| Refusal {
        reason: "llama_backend_selected",
        message: format!("llama.cpp is already set to {backend}."),
        selected: true,
    })
}

impl Manage {
    /// S-13.32's steps (1) to (7), once start-up has looked for the program.
    /// When the answer says `started`,
    /// the caller runs [`Manage::run_switch`] at once.
    pub(in crate::llama) async fn start_switch(&self, asked: &Asked) -> Switched {
        let refused = |reason: &'static str, message: &str| Switched {
            started: false,
            reason: Some(reason),
            message: Some(message.to_owned()),
            job: self.job.view(),
        };
        if !self.wait_for_look().await {
            return refused("llama_switch_running", STILL_LOOKING);
        }
        let start = Start {
            operation: Operation::Switch,
            requested_backend: Some(&asked.backend),
            from_tag: None,
            automatic: false,
        };
        if !self.job.begin(start) {
            return refused("llama_switch_running", RUNNING);
        }
        let armed = self.job.end_if_dropped();
        let checking = format!("Checking the {} llama.cpp build...", asked.backend);
        self.job.say(&checking, None);
        let refusal = self.switch_refusal(asked).await;
        let answer = if let Some(refusal) = refusal {
            self.job.refuse(&refusal.message, refusal.selected);
            refused(refusal.reason, &refusal.message)
        } else {
            let installed = record::read(&self.folders.install);
            let installing = format!("Installing the {} llama.cpp build...", asked.backend);
            let from = installed.as_ref().map(|record| record.tag.as_str());
            self.job.say(&installing, from);
            Switched {
                started: true,
                reason: None,
                message: None,
                job: self.job.view(),
            }
        };
        armed.disarm();
        answer
    }

    /// Steps (3) to (6): the refusal, if any.
    async fn switch_refusal(&self, asked: &Asked) -> Option<Refusal> {
        if let Some(refusal) = source_refusal(self.source()) {
            return Some(refusal);
        }
        let tools = self.environment.tools.clone();
        let mut looked_at = None;
        let looked = tokio::time::timeout(self.update_limit, async {
            let hardware = tokio::task::spawn_blocking(move || tools.probe_once())
                .await
                .unwrap_or_default();
            looked_at = Some(hardware.clone());
            let latest = self
                .latest
                .get(true, &self.hold, || self.ask_latest())
                .await;
            (hardware, latest)
        })
        .await;
        // Past the overall limit: as when GitHub cannot be reached, kept as
        // a failure only when the lookup was what ran late, so a slow
        // hardware look never replaces a kept release (OVERNIGHT-DECISIONS.md
        // 186, 193; as the build list does).
        let (hardware, latest) = looked.unwrap_or_else(|_| match looked_at {
            Some(hardware) => (hardware, self.latest.keep(Err(self.too_late()))),
            None => (Hardware::default(), Err(self.too_late())),
        });
        let release = match latest {
            Ok(release) => release,
            Err(error) => {
                tracing::warn!("switching llama.cpp: the latest release is not known: {error}");
                return Some(Refusal::error(
                    "llama_release_unavailable",
                    RELEASE_UNAVAILABLE,
                ));
            }
        };
        let installed = record::read(&self.folders.install);
        build_refusal(
            &asked.backend,
            &release,
            &hardware,
            Platform::this(),
            installed.as_ref(),
        )
    }
}

use crate::llama::install;
use crate::llama::install::Request;
use crate::llama::loads::Loads;
use crate::llama::manage::install_route::CONFIRM_LARGE;
use crate::progress::Progress;
use std::path::PathBuf;
/// The job's message when a check fails before any model is stopped.
pub(in crate::llama) fn not_stopped(backend: &str) -> String {
    format!("Could not switch llama.cpp to {backend}; no model was stopped.")
}

/// The job's message when the switch fails after models were stopped.
pub(in crate::llama) fn failed(backend: &str) -> String {
    format!("Could not switch llama.cpp to {backend}.")
}

/// The job's message when the switch to `backend` succeeded; `reload`
/// when a model had been loaded.
pub(in crate::llama) fn now_running(backend: &str, reload: bool) -> String {
    let reload = if reload {
        " Reload your model to use it."
    } else {
        ""
    };
    format!("llama.cpp is now running on {backend}.{reload}")
}

/// `record` with the choice `backend` remembered and available.
pub(in crate::llama) fn rechosen(record: &Record, backend: &str) -> Record {
    let mut updated = record.clone();
    updated.backend_choice = Some(backend.to_owned());
    updated.backend_choice_unavailable = false;
    updated
}

/// What the checks before stopping models found.
#[derive(Debug)]
struct Checked {
    /// The install record now.
    record: Record,
    /// Whether the build picked is the one installed.
    same: bool,
}

impl Manage {
    /// Runs the switch [`Manage::start_switch`] started, unloading the
    /// local models of `loads` and showing the install's progress in
    /// `progress`; on a thread that may block. On success the program is
    /// looked for again and handed to `found` before the job ends.
    pub(in crate::llama) fn run_switch(
        &self,
        asked: &Asked,
        loads: &Loads,
        progress: &Progress,
        found: impl FnOnce(Result<PathBuf, String>),
    ) {
        let backend = asked.backend.as_str();
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                let reason = format!("cannot start the switch's async runtime ({error})");
                self.job
                    .fail_before_stopping(&not_stopped(backend), &reason);
                return;
            }
        };
        let hardware = self.environment.tools.probe_once();
        let checked = match runtime.block_on(self.switch_checked(asked, &hardware)) {
            Ok(checked) => checked,
            Err(reason) => {
                self.job
                    .fail_before_stopping(&not_stopped(backend), &reason);
                return;
            }
        };
        self.job.refuse_loads();
        // Forced, so no model refuses; a failure cannot happen, and counts
        // as a model stopped.
        let stopped = runtime.block_on(loads.unload_all(true)).unwrap_or(true);
        drop(runtime);
        let switched = if checked.same {
            let rewritten = rechosen(&checked.record, backend);
            record::write(&self.folders.install, &rewritten).map_err(|error| {
                format!(
                    "cannot write the install record in {} ({error})",
                    self.folders.install.display()
                )
            })
        } else {
            let sink = |phase: &str, message: String, fraction: f64| {
                self.job.step(phase, message, fraction);
            };
            let request = Request::new(CONFIRM_LARGE)
                .with_tag(Some(&checked.record.tag))
                .with_backend(Some(backend))
                .with_large_allowed(asked.confirm_large)
                .with_hold(&self.hold)
                .with_step_sink(&sink);
            let installed =
                install::blocking(&self.folders, &self.environment, progress.inner(), request);
            installed.map(|_| ()).map_err(|error| error.to_string())
        };
        self.latest.forget();
        match (switched, record::read(&self.folders.install)) {
            (Ok(()), Some(record)) => {
                self.look_again(found);
                let message = now_running(record.backend.as_str(), stopped);
                self.job.succeed(&record.tag, stopped, message);
            }
            (Ok(()), None) => self
                .job
                .fail(&failed(backend), "the new install has no record"),
            (Err(reason), _) => self.job.fail(&failed(backend), &reason),
        }
    }

    /// The checks before any model is stopped.
    async fn switch_checked(&self, asked: &Asked, hardware: &Hardware) -> Result<Checked, String> {
        let backend = asked.backend.as_str();
        let platform = Platform::this();
        let installed = record::read(&self.folders.install)
            .ok_or("the Gateway's llama.cpp install has no record")?;
        let lookups = Request::new("").with_hold(&self.hold);
        let github =
            install::github_for(&self.environment, &lookups).map_err(|error| error.to_string())?;
        let release = github
            .chosen_release(Some(&installed.tag))
            .await
            .map_err(|error| error.to_string())?;
        let same = install::check_switch_release_build(
            backend,
            &installed,
            &release,
            hardware,
            platform,
            asked.confirm_large,
            CONFIRM_LARGE,
        )
        .map_err(|error| error.to_string())?;
        Ok(Checked {
            record: installed,
            same,
        })
    }
}

#[cfg(test)]
#[path = "switch-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "switch-switch_run-tests.rs"]
mod switch_run_tests;
