//! Updating while running: `POST /admin/llama/update`.
//!
//! The body is checked first (other keys, values of the wrong kind, an
//! unknown backend: 400). Once start-up has looked for the program,
//! in order: not the Gateway's own
//! install (409 `llama_update_unsupported`, S-13.22's reason), a llama.cpp
//! job running (409 `llama_update_running`), requests in progress on a
//! local model without `force` (409 `model_busy`). Then the job is taken
//! (operation `update`), new loads are refused and every local
//! model is unloaded, with `force` cutting off replies; a request that goes
//! away meanwhile ends the job. The route answers once the models
//! are unloaded; in the background the latest release is installed (S-13.4
//! to S-13.15) with `backend` (left out: the remembered choice, S-13.19) and
//! `confirm_large`, its lookups starting the rate-limit hold.
//! On success the program is looked for again. Either
//! way loads are allowed again and the kept latest release is dropped.

use crate::http::error::ApiError;
use crate::llama::find as record;
use crate::llama::install;
use crate::llama::install::Request;
use crate::llama::loads::Loads;
use crate::llama::manage as body;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::manage::View;
use crate::llama::manage::conflict;
use crate::llama::manage::install_route::CONFIRM_LARGE;
use crate::llama::manage::install_route::STILL_LOOKING;
use crate::llama::manage::unsupported_reason;
use crate::progress::Progress;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::path::PathBuf;
/// The refusal while a llama.cpp job runs.
pub(in crate::llama) const RUNNING: &str = "llama.cpp is already being updated";

/// The job's message when the update fails.
pub(in crate::llama) const FAILED: &str = "The update failed; the installed build was kept.";

/// The body's keys.
const KEYS: [&str; 3] = ["backend", "force", "confirm_large"];

/// Request body for `POST /admin/llama/update`. The body may be empty.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(rename = "LlamaUpdateRequest")]
#[serde(deny_unknown_fields)]
pub(in crate::llama) struct UpdateRequest {
    /// `auto`, `cpu`, `cuda`, `rocm`, `vulkan` or `metal`; left out, the
    /// build chosen before.
    pub(in crate::llama) backend: Option<String>,
    /// Update even while a local model answers requests, cutting them off.
    pub(in crate::llama) force: Option<bool>,
    /// Download a build over 1 GB.
    pub(in crate::llama) confirm_large: Option<bool>,
}

/// `POST /admin/llama/update`'s answer.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LlamaUpdateStarted")]
pub(in crate::llama) struct Started {
    /// Always true.
    pub(in crate::llama) started: bool,
    /// The llama.cpp job, now running.
    pub(in crate::llama) job: View,
}

/// What the body asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::llama) struct Asked {
    /// The backend, or `auto`; `None` for the remembered choice.
    pub(in crate::llama) backend: Option<String>,
    /// Whether replies in progress may be cut off.
    pub(in crate::llama) force: bool,
    /// Whether a download over 1 GB is confirmed.
    pub(in crate::llama) confirm_large: bool,
}

/// The body: empty, or a JSON object with only [`KEYS`].
pub(in crate::llama) fn parse(bytes: &[u8]) -> Result<Asked, ApiError> {
    let object = body::read(bytes, &KEYS)?;
    Ok(Asked {
        force: body::flag(&object, "force")?,
        confirm_large: body::flag(&object, "confirm_large")?,
        backend: body::backend(&object)?,
    })
}

/// The refusal while `count` requests are answered and `force` is not
/// given.
pub(in crate::llama) fn busy(count: usize) -> ApiError {
    conflict(
        crate::http::error::ErrorCode::ModelBusy,
        format!(
            "{count} request(s) are being answered; wait, or update with force (which cuts them off)"
        ),
    )
}

/// The job's message when the update from `from` to `to` (`backend`)
/// succeeded.
pub(in crate::llama) fn updated(from: &str, to: &str, backend: &str) -> String {
    format!("Updated llama.cpp from {from} to {to} ({backend}). Reload your model to use it.")
}

impl Manage {
    /// S-13.25's refusals after the body's, in order; then the job is
    /// taken, new loads are refused and every local model of
    /// `loads` is unloaded, cutting off replies when `force` is given. A
    /// request that ends while models are unloaded ends the job.
    /// The job, running.
    pub(in crate::llama) async fn begin_update(
        &self,
        asked: &Asked,
        loads: &Loads,
    ) -> Result<View, ApiError> {
        if !self.wait_for_look().await {
            return Err(conflict(
                crate::http::error::ErrorCode::LlamaUpdateRunning,
                STILL_LOOKING,
            ));
        }
        if let Some(reason) = unsupported_reason(self.source()) {
            return Err(conflict(
                crate::http::error::ErrorCode::LlamaUpdateUnsupported,
                reason,
            ));
        }
        let running = || conflict(crate::http::error::ErrorCode::LlamaUpdateRunning, RUNNING);
        if self.job.view().state == JobState::Running {
            return Err(running());
        }
        let answering = loads.answering();
        if answering > 0 && !asked.force {
            return Err(busy(answering));
        }
        let installed = record::read(&self.folders.install);
        let start = Start {
            operation: Operation::Update,
            requested_backend: asked.backend.as_deref(),
            from_tag: installed.as_ref().map(|record| record.tag.as_str()),
            automatic: false,
        };
        if !self.job.begin(start) {
            return Err(running());
        }
        self.job.refuse_loads();
        let armed = self.job.end_if_dropped();
        let unloaded = loads.unload_all(asked.force).await;
        armed.disarm();
        if unloaded.is_err() {
            // A request began on a model after the check, and the update
            // was not forced: refused as before the job, which ends.
            let refusal = busy(loads.answering().max(1));
            let reason = refusal.object()["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            self.job.fail(FAILED, &reason);
            return Err(refusal);
        }
        Ok(self.job.view())
    }

    /// Runs the update [`Manage::begin_update`] began, showing its progress
    /// in `progress`; on a thread that may block. On success the program
    /// is looked for again and handed to `found` before the job
    /// ends. Either way the kept latest release is dropped and,
    /// with the job's end, loads are allowed again.
    pub(in crate::llama) fn run_update(
        &self,
        asked: &Asked,
        progress: &Progress,
        found: impl FnOnce(Result<PathBuf, String>),
    ) {
        let from = self.job.view().from_tag.unwrap_or_default();
        let sink = |phase: &str, message: String, fraction: f64| {
            self.job.step(phase, message, fraction);
        };
        let request = Request::new(CONFIRM_LARGE)
            .with_backend(asked.backend.as_deref())
            .with_large_allowed(asked.confirm_large)
            .with_hold(&self.hold)
            .with_step_sink(&sink);
        let installed =
            install::blocking(&self.folders, &self.environment, progress.inner(), request);
        self.latest.forget();
        match (installed, record::read(&self.folders.install)) {
            (Ok(_), Some(record)) => {
                self.look_again(found);
                let message = updated(&from, &record.tag, record.backend.as_str());
                self.job.succeed(&record.tag, true, message);
            }
            (Ok(_), None) => self.job.fail(FAILED, "the new install has no record"),
            (Err(error), _) => self.job.fail(FAILED, &error.to_string()),
        }
    }
}

#[cfg(test)]
#[path = "update-tests.rs"]
mod tests;
