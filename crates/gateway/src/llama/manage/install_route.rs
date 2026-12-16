//! Installing from the Settings page: `POST /admin/llama/install`.
//!
//! The body is checked first (other keys, values of the wrong kind, an
//! unknown backend: 400), then, in order: a program named by the setting
//! or `RUNVIL_LLAMA_SERVER` (409 `llama_update_unsupported`), the
//! Gateway's own install already in use (409 `llama_already_installed`),
//! a llama.cpp job running (409 `llama_update_running`), and the install
//! folder holding files but no install record without `replace` (409
//! `llama_folder_not_empty`). Then the job is taken (operation `install`)
//! and the install runs in the background with the backend asked for
//! (`auto` when left out) and `confirm_large` (S-13.10, named so in its
//! refusal), its lookups starting the
//! rate-limit hold without checking it. Nothing is unloaded. On
//! success the program is looked for again; either way the kept
//! latest release is dropped.

use crate::http::error::ApiError;
use crate::llama::find as record;
use crate::llama::find::AUTO;
use crate::llama::find::Source;
use crate::llama::install;
use crate::llama::install::Request;
use crate::llama::manage as body;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::manage::View;
use crate::llama::manage::conflict;
use crate::progress::Progress;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::path::PathBuf;
/// The job's message when the install fails.
pub(in crate::llama) const FAILED: &str =
    "The install failed; the llama.cpp folder was left as it was.";

/// The refusal while the Gateway's own install is in use.
pub(in crate::llama) const ALREADY_INSTALLED: &str =
    "llama.cpp is already installed; update it or switch its build instead";

/// The refusal while a llama.cpp job runs.
pub(in crate::llama) const RUNNING: &str = "llama.cpp is already being installed or updated";

/// The refusal while start-up is still looking for the program past the
/// overall limit.
pub(in crate::llama) const STILL_LOOKING: &str =
    "the Gateway is still looking for llama.cpp after starting; try again shortly";

/// The confirmation the route's large-download refusal names.
pub(in crate::llama) const CONFIRM_LARGE: &str = "confirm_large";

/// The body's keys.
const KEYS: [&str; 3] = ["backend", "confirm_large", "replace"];

/// Request body for `POST /admin/llama/install`. The body may be empty.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(rename = "LlamaInstallRequest")]
#[serde(deny_unknown_fields)]
pub(in crate::llama) struct InstallRequest {
    /// `auto` (when left out), `cpu`, `cuda`, `rocm`, `vulkan` or `metal`.
    pub(in crate::llama) backend: Option<String>,
    /// Download a build over 1 GB.
    pub(in crate::llama) confirm_large: Option<bool>,
    /// Replace the files in the llama.cpp folder when it holds files but no
    /// install of the Gateway's own.
    pub(in crate::llama) replace: Option<bool>,
}

/// `POST /admin/llama/install`'s answer.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LlamaInstallStarted")]
pub(in crate::llama) struct Started {
    /// Always true.
    pub(in crate::llama) started: bool,
    /// The llama.cpp job, now running.
    pub(in crate::llama) job: View,
}

/// What the body asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::llama) struct Asked {
    /// The backend, or `auto`.
    pub(in crate::llama) backend: String,
    /// Whether a download over 1 GB is confirmed.
    pub(in crate::llama) confirm_large: bool,
    /// Whether files that are not an install may be replaced.
    pub(in crate::llama) replace: bool,
}

/// The body: empty, or a JSON object with only [`KEYS`].
pub(in crate::llama) fn parse(bytes: &[u8]) -> Result<Asked, ApiError> {
    let object = body::read(bytes, &KEYS)?;
    Ok(Asked {
        confirm_large: body::flag(&object, "confirm_large")?,
        replace: body::flag(&object, "replace")?,
        backend: body::backend(&object)?.unwrap_or_else(|| AUTO.to_owned()),
    })
}

impl Manage {
    /// S-13.42's refusals after the body's, in order, once start-up has
    /// looked for the program (waited for within the overall limit,
    /// OVERNIGHT-DECISIONS.md 191); then the job is taken. The job, running.
    pub(in crate::llama) async fn start_install(&self, asked: &Asked) -> Result<View, ApiError> {
        use crate::http::error::ErrorCode;
        if !self.wait_for_look().await {
            return Err(conflict(ErrorCode::LlamaUpdateRunning, STILL_LOOKING));
        }
        let source = self.source();
        match source {
            Some(Source::ConfigFile | Source::Env) => {
                let reason = crate::llama::manage::unsupported_reason(source).unwrap_or_default();
                return Err(conflict(ErrorCode::LlamaUpdateUnsupported, reason));
            }
            Some(Source::Own) => {
                return Err(conflict(
                    ErrorCode::LlamaAlreadyInstalled,
                    ALREADY_INSTALLED,
                ));
            }
            Some(Source::Path) | None => {}
        }
        let running = || conflict(ErrorCode::LlamaUpdateRunning, RUNNING);
        if self.job.view().state == JobState::Running {
            return Err(running());
        }
        let folder = &self.folders.install;
        let installed = record::read(folder);
        if !asked.replace && installed.is_none() && !crate::llama::is_empty(folder) {
            return Err(conflict(
                ErrorCode::LlamaFolderNotEmpty,
                format!(
                    "{} holds files that are not the Gateway's own llama.cpp install; install again with replace to replace them",
                    folder.display()
                ),
            ));
        }
        let start = Start {
            operation: Operation::Install,
            requested_backend: Some(&asked.backend),
            from_tag: installed.as_ref().map(|record| record.tag.as_str()),
            automatic: false,
        };
        if !self.job.begin(start) {
            return Err(running());
        }
        Ok(self.job.view())
    }

    /// Runs the install [`Manage::start_install`] started, showing its
    /// progress in `progress`; on a thread that may block. On success the
    /// program is looked for again and handed to `found` before
    /// the job ends; `loaded` says whether a local model is loaded now, and
    /// the job needs loading again when one was when the install started
    /// or is when it ends. Either way the kept
    /// latest release is dropped.
    pub(in crate::llama) fn run_install(
        &self,
        asked: &Asked,
        progress: &Progress,
        loaded: impl Fn() -> bool,
        found: impl FnOnce(Result<PathBuf, String>),
    ) {
        let loaded_at_start = loaded();
        let sink = |phase: &str, message: String, fraction: f64| {
            self.job.step(phase, message, fraction);
        };
        let request = Request::new(CONFIRM_LARGE)
            .with_backend(Some(&asked.backend))
            .with_large_allowed(asked.confirm_large)
            .with_hold(&self.hold)
            .with_step_sink(&sink);
        let installed =
            install::blocking(&self.folders, &self.environment, progress.inner(), request);
        self.latest.forget();
        match (installed, record::read(&self.folders.install)) {
            (Ok(_), Some(record)) => {
                self.look_again(found);
                self.job.succeed(
                    &record.tag,
                    loaded_at_start || loaded(),
                    format!("Installed llama.cpp {} ({}).", record.tag, record.backend),
                );
            }
            (Ok(_), None) => self.job.fail(FAILED, "the new install has no record"),
            (Err(error), _) if error.is_large_unconfirmed() => {
                let reason = error.to_string();
                self.job.fail(&reason, &reason);
            }
            (Err(error), _) => self.job.fail(FAILED, &error.to_string()),
        }
    }
}

#[cfg(test)]
#[path = "install_route-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "install_route-wait-tests.rs"]
mod wait_tests;

#[cfg(test)]
#[path = "install_route-run-tests.rs"]
mod run_tests;
