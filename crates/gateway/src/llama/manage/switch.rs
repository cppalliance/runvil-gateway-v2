//! Switching builds (S-13.32): `POST /admin/llama/backend`.
//!
//! The body is checked first (400 with `param`, nothing else happens).
//! Then the answer is always 200 `{"started", "reason", "message", "job"}`,
//! by S-13.32's steps in order: (1) a job running: not started, the job
//! unchanged; (2) the job is taken (operation `switch`); (3) the program
//! not the Gateway's own; (4) the latest release looked up again, forced
//! (a kept success is used during a rate-limit hold, S-13.9), within the
//! update check's overall limit (OVERNIGHT-DECISIONS.md 186); (5) no build
//! for the backend asked for against it (S-13.7); (6) the remembered
//! choice already that backend and applied (S-13.31): `success`; (7)
//! started. Each refusal from (3) ends the job; a request that goes away
//! between (2) and (7) ends it too (S-13.34). The background step is in
//! `switch_run` (S-13.33).

use crate::http::error::ApiError;
use crate::llama as size;
use crate::llama as remember;
use crate::llama::find as record;
use crate::llama::find as choose;
use crate::llama::find::Platform;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::find::pick;
use crate::llama::github::Release;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::manage::View;
use crate::llama::manage::applied;
use crate::llama::manage::install_route::STILL_LOOKING;
use crate::llama::manage::remembered;
use crate::system::hardware;
use crate::system::hardware::Hardware;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
/// The backends a switch may ask for, exact text (S-13.32).
const CHOICES: [&str; 5] = ["auto", "cpu", "cuda", "rocm", "vulkan"];

/// Step (1)'s message.
pub(crate) const RUNNING: &str = "Another llama.cpp install is already running.";

/// Step (3)'s message for `[local] llama_server_path`.
pub(crate) const CONFIG_FILE: &str = "llama_server_path in gateway.toml names the llama-server to use; the Gateway won't replace it. Switch that build yourself, or remove the setting to use the Gateway's own install.";

/// Step (3)'s message for `RUNVIL_LLAMA_SERVER`.
pub(crate) const ENV: &str = "RUNVIL_LLAMA_SERVER names the llama-server to use; the Gateway won't replace it. Switch that build yourself, or unset it to use the Gateway's own install.";

/// Step (3)'s message for a program that is not the Gateway's own.
pub(crate) const NOT_MANAGED: &str = "This llama.cpp was not installed by the Gateway, so its backend cannot be switched from here. Install the Gateway's own copy with runvil-gateway --install-llama-cpp.";

/// Step (4)'s message.
pub(crate) const RELEASE_UNAVAILABLE: &str =
    "Could not verify the available llama.cpp backends. Try again online.";

/// `POST /admin/llama/backend`'s body (S-13.32), for the OpenAPI document
/// only: [`parse`] reads the body itself, so its refusals keep the spec's
/// words. Other keys are ignored.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(rename = "LlamaSwitchRequest")]
pub(crate) struct SwitchRequest {
    /// `auto`, `cpu`, `cuda`, `rocm` or `vulkan`.
    pub(crate) backend: String,
    /// Download a build over 1 GB.
    pub(crate) confirm_large: Option<bool>,
}

/// `POST /admin/llama/backend`'s answer (S-13.32).
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LlamaSwitch")]
pub(crate) struct Switched {
    /// Whether the switch started.
    pub(crate) started: bool,
    /// Why not, as a code (`llama_switch_running`, `llama_path_configured`,
    /// `llama_not_managed`, `llama_release_unavailable`,
    /// `llama_backend_unavailable`, `llama_backend_selected`); null when
    /// started.
    pub(crate) reason: Option<&'static str>,
    /// Why not, in words for people; null when started.
    pub(crate) message: Option<String>,
    /// The llama.cpp job.
    pub(crate) job: View,
}

/// What the body asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    /// `auto`, `cpu`, `cuda`, `rocm` or `vulkan`.
    pub(crate) backend: String,
    /// Whether a download over 1 GB is confirmed.
    pub(crate) confirm_large: bool,
}

/// The body (S-13.32): a JSON object with `backend` and, optionally,
/// `confirm_large` (a boolean or null); other keys are ignored.
pub(crate) fn parse(bytes: &[u8]) -> Result<Asked, ApiError> {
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
pub(crate) struct Refusal {
    /// The code.
    pub(crate) reason: &'static str,
    /// The words.
    pub(crate) message: String,
    /// Whether the build asked for is already the one in use.
    pub(crate) selected: bool,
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
pub(crate) fn source_refusal(source: Option<Source>) -> Option<Refusal> {
    match source {
        Some(Source::Own) => None,
        Some(Source::ConfigFile) => Some(Refusal::error("llama_path_configured", CONFIG_FILE)),
        Some(Source::Env) => Some(Refusal::error("llama_path_configured", ENV)),
        Some(Source::Path) | None => Some(Refusal::error("llama_not_managed", NOT_MANAGED)),
    }
}

/// Steps (5) and (6) for `backend` against `release`, with the install
/// `record`.
pub(crate) fn build_refusal(
    backend: &str,
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
    record: Option<&Record>,
) -> Option<Refusal> {
    let picked = choose::choose(Some(backend), None, hardware, platform)
        .and_then(|choice| pick(release, choice, hardware, platform));
    if picked.is_err() {
        return Some(Refusal::error(
            "llama_backend_unavailable",
            format!("No {backend} llama.cpp build is available for this machine."),
        ));
    }
    let automatic = choose::automatic(hardware, platform);
    let automatic_build = pick(release, automatic, hardware, platform)
        .ok()
        .map(|picked| picked.backend);
    let chosen = record.is_some_and(|_| remembered(record) == backend);
    (chosen && applied(record, automatic_build)).then(|| Refusal {
        reason: "llama_backend_selected",
        message: format!("llama.cpp is already set to {backend}."),
        selected: true,
    })
}

impl Manage {
    /// S-13.32's steps (1) to (7), once start-up has looked for the program
    /// (OVERNIGHT-DECISIONS.md 191's wait). When the answer says `started`,
    /// the caller runs [`Manage::run_switch`] at once.
    pub(crate) async fn start_switch(&self, asked: &Asked) -> Switched {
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
            let hardware = tokio::task::spawn_blocking(move || hardware::once(&tools))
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

use crate::llama::find::AUTO;
use crate::llama::install;
use crate::llama::install::Request;
use crate::llama::loads::Loads;
use crate::llama::manage::install_route::CONFIRM_LARGE;
use crate::progress::Progress;
use std::path::PathBuf;
/// The job's message when a check fails before any model is stopped.
pub(crate) fn not_stopped(backend: &str) -> String {
    format!("Could not switch llama.cpp to {backend}; no model was stopped.")
}

/// The job's message when the switch fails after models were stopped.
pub(crate) fn failed(backend: &str) -> String {
    format!("Could not switch llama.cpp to {backend}.")
}

/// The job's message when the switch to `backend` succeeded; `reload`
/// when a model had been loaded.
pub(crate) fn now_running(backend: &str, reload: bool) -> String {
    let reload = if reload {
        " Reload your model to use it."
    } else {
        ""
    };
    format!("llama.cpp is now running on {backend}.{reload}")
}

/// `record` with the choice `backend` remembered and available (S-13.33).
pub(crate) fn rechosen(record: &Record, backend: &str) -> Record {
    Record {
        backend_choice: Some(backend.to_owned()),
        backend_choice_unavailable: false,
        ..record.clone()
    }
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
    /// looked for again (S-13.1) and handed to `found` before the job ends.
    pub(crate) fn run_switch(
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
        let hardware = hardware::once(&self.environment.tools);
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
            let request = Request {
                tag: Some(&checked.record.tag),
                backend: Some(backend),
                large_allowed: asked.confirm_large,
                confirm_with: CONFIRM_LARGE,
                job: Some(&self.job),
                hold: Some(&self.hold),
            };
            let installed = install::blocking(&self.folders, &self.environment, progress, request);
            installed.map(|_| ())
        };
        self.latest.forget();
        match (switched, record::read(&self.folders.install)) {
            (Ok(()), Some(record)) => {
                self.look_again(found);
                let message = now_running(&record.backend, stopped);
                self.job.succeed(&record.tag, stopped, message);
            }
            (Ok(()), None) => self
                .job
                .fail(&failed(backend), "the new install has no record"),
            (Err(reason), _) => self.job.fail(&failed(backend), &reason),
        }
    }

    /// The checks before any model is stopped (S-13.33).
    async fn switch_checked(&self, asked: &Asked, hardware: &Hardware) -> Result<Checked, String> {
        let backend = asked.backend.as_str();
        let platform = Platform::this();
        let installed = record::read(&self.folders.install)
            .ok_or("the Gateway's llama.cpp install has no record")?;
        let lookups = Request {
            hold: Some(&self.hold),
            ..Request::default()
        };
        let github = install::github(&self.environment, &lookups)?;
        let release = github.chosen_release(Some(&installed.tag)).await?;
        let decided = remember::decide(Some(backend), Some(&installed), hardware, platform)?;
        let (picked, unavailable) = remember::pick(&release, &decided, hardware, platform)?;
        if unavailable
            || decided.backend_choice != backend
            || (backend != AUTO && picked.backend != backend)
        {
            return Err(format!(
                "No {backend} llama.cpp build is available for this machine."
            ));
        }
        let same = picked.build.name == installed.asset && release.tag_name == installed.tag;
        if !same {
            size::check(&picked, asked.confirm_large, CONFIRM_LARGE)?;
        }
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
