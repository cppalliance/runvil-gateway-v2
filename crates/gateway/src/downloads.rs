//! The download manager (S-18.15 to S-18.21, S-18.29, S-1.25): downloads
//! of one version each, started by `POST /admin/downloads`, listed by
//! `GET /admin/downloads` and cancelled by `DELETE /admin/downloads/{id}`.
//! Its routes are in [`routes`]; its jobs in [`job`]; what a job does in
//! [`run`], which reuses the first-run download's parts
//! ([`crate::download`]: the hub client, the file list, the picking, the
//! fetching with resume and checksums, the record and the mark).
//!
//! A job runs by itself, not tied to a load, on a thread of its own, into
//! the models folder (a chosen folder, S-18.22, is on the later list). A
//! finished job's version is a model found on disk (S-18.18), so
//! `GET /admin/library` lists it. A job for a `source` already running is
//! joined, and a download for a repo one of whose models is loading is
//! refused (S-18.21). The list also shows a row for each load fetching
//! files (`started_by` `load`), which an unload cancels (S-10.9). The list
//! lives only while the Gateway runs; when it stops, every running job is
//! cancelled and given up to [`STOP_WAIT`] to write its mark (S-1.25).

mod job;
mod routes;
pub(crate) mod run;

use self::job::Counts;
use self::job::Job;
pub(crate) use self::job::Jobs;
pub(crate) use self::job::Row;
use self::run::Work;
use crate::download::list::Advice;
use crate::download::pick::HfSource;
use crate::download::pick::parse_source;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::library::Library;
use crate::library::hide::hide_paths;
use crate::llama::models::Models;
use crate::progress::Kind;
use crate::progress::Queue;
use axum::http::StatusCode;
use std::fmt;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
/// How long a cancel, and the stop sequence, wait for a job to write its
/// mark (S-1.25).
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(5);

/// The download manager; one per Gateway.
#[derive(Debug)]
pub(crate) struct Downloads {
    /// The jobs, shared with the loads (S-18.21).
    jobs: Jobs,
    /// What every job needs: the models folder, `[hf] base_url` and the
    /// `[[local_model]]` entries.
    work: Work,
    /// The local models' states, for the loads of S-18.21 and the loads'
    /// rows.
    models: Models,
    /// The library, which shows names to key holders (S-3.9).
    library: Arc<Library>,
    /// The command queue, where each job takes a place (S-18.36).
    queue: Queue,
}

/// What `POST /admin/downloads` asks for (S-18.15). Its `Debug` never
/// shows the token (S-3.15).
#[derive(Clone)]
pub(crate) struct Asked {
    /// `source` as sent.
    pub(crate) source: String,
    /// `source`, read.
    pub(crate) parsed: HfSource,
    /// `mmproj` (S-18.19).
    pub(crate) mmproj: Option<bool>,
    /// `target_dir`, checked after S-18.21's refusal.
    pub(crate) target_dir: Result<(), ApiError>,
    /// The token the download uses (S-18.13).
    pub(crate) token: Option<String>,
    /// The advice ending a refusal of access: the header's for a caller's
    /// own token (S-18.4).
    pub(crate) advice: Advice,
}

impl fmt::Debug for Asked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Asked")
            .field("source", &self.source)
            .field("mmproj", &self.mmproj)
            .field("target_dir", &self.target_dir)
            .field("token", &self.token.as_ref().map(|_| "<hidden>"))
            .finish_non_exhaustive()
    }
}

/// The answer to a download asked for once the Gateway is stopping
/// (S-1.24), with S-8.7's code and wording for the stop.
fn stopping() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "gateway_stopping",
        "the Gateway is shutting down",
    )
}

/// S-18.21's 409 for a download of `repo` while one of its models loads.
fn load_in_progress(repo: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        "model_load_in_progress",
        format!(
            "A model load for '{repo}' is in progress and may be downloading it. Wait for the load to finish (or cancel it), then start the download."
        ),
    )
}

impl Downloads {
    /// The manager of `jobs`, downloading into `work`'s models folder, with
    /// the loads' states in `models`.
    pub(crate) fn new(
        jobs: Jobs,
        work: Work,
        models: Models,
        library: Arc<Library>,
        queue: Queue,
    ) -> Self {
        Self {
            jobs,
            work,
            models,
            library,
            queue,
        }
    }

    /// A manager with no `[[local_model]]` entries, downloading into
    /// `models_dir` from an address nobody answers, for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests(models: Models, library: Arc<Library>, models_dir: PathBuf) -> Self {
        let work = Work {
            models_dir,
            base_url: "http://127.0.0.1:9".to_owned(),
            token: None,
            advice: Advice::Settings,
            mmproj: None,
            local_models: Arc::new(Vec::new()),
            library: None,
        };
        Self::new(Jobs::default(), work, models, library, Queue::default())
    }

    /// The `source` a known model downloads from: its `[[local_model]]`
    /// entry's, else its own name (a version found on disk is named by it).
    fn source_of<'a>(&'a self, name: &'a str) -> &'a str {
        self.work
            .local_models
            .iter()
            .find(|model| model.name == name)
            .map_or(name, |model| model.source.as_str())
    }

    /// Whether a model of `repo` (letter case ignored) is loading: fetching
    /// files or starting its model server (S-18.21).
    fn repo_loading(&self, repo: &str) -> bool {
        self.models.loading_names().iter().any(|name| {
            parse_source(self.source_of(name))
                .is_ok_and(|source| source.repo_name().eq_ignore_ascii_case(repo))
        })
    }

    /// Starts the download `asked` names (S-18.15), or joins the running
    /// job of the same `source`: the job, and whether it is new.
    pub(crate) fn start(&self, asked: Asked) -> Result<(Arc<Job>, bool), ApiError> {
        let repo = asked.parsed.repo_name();
        let job = {
            // A load begins (its state) before it looks at the jobs, and a
            // job begins here, under the table's lock, after looking at the
            // loads: so one of the two always sees the other (S-18.21).
            let mut table = self.jobs.table();
            if table.is_stopping() {
                return Err(stopping());
            }
            if self.repo_loading(&repo) {
                return Err(load_in_progress(&repo));
            }
            if table.removing.contains(&repo.to_ascii_lowercase()) || table.clearing > 0 {
                return Err(self::being_removed(&repo));
            }
            asked.target_dir?;
            if let Some(job) = table.running(&asked.source) {
                return Ok((job, false));
            }
            let job = table.add(asked.source, asked.parsed);
            job.queued(
                self.queue
                    .add(job.source.clone(), Kind::Download(job.id), true),
            );
            job
        };
        tracing::info!("download {} of {} started", job.id, job.source);
        let work = Work {
            token: asked.token,
            advice: asked.advice,
            mmproj: asked.mmproj,
            library: Some(Arc::clone(&self.library)),
            ..self.work.clone()
        };
        self::run::spawn(&job, work, self.jobs.clone());
        Ok((job, true))
    }

    /// `job`'s row as a caller sees it; `paths` says whether it may see
    /// paths (the sign-in cookie may, the key may not, S-3.9, S-3.10).
    pub(crate) fn row(&self, job: &Job, paths: bool) -> Row {
        self.shown(job.row(), paths)
    }

    /// `row` as a caller sees it.
    fn shown(&self, row: Row, paths: bool) -> Row {
        if paths {
            return row;
        }
        row.shown(|name| self.library.shown(name, false), hide_paths)
    }

    /// The list (S-18.16): every running job and the newest finished ones,
    /// then a row for each load fetching files.
    pub(crate) fn rows(&self, paths: bool) -> Vec<Row> {
        let jobs = self.jobs.listed().into_iter().map(|job| job.row());
        let loads = self.models.fetching().into_iter().map(|load| {
            Row::new(
                None,
                self.source_of(&load.name).to_owned(),
                "running",
                None,
                Counts {
                    done: load.done,
                    total: load.total,
                    running_for: Some(load.since.elapsed()),
                },
                Some(load.name),
                "load",
            )
        });
        jobs.chain(loads)
            .map(|row| self.shown(row, paths))
            .collect()
    }

    /// Cancels job `id` (S-18.17), waiting up to [`STOP_WAIT`] for it to
    /// write its mark; `None` when there is no such job. A job that has
    /// ended is left as it is.
    pub(crate) async fn cancel(&self, id: u64) -> Option<()> {
        let job = self.jobs.find(id)?;
        if job.cancel() {
            job.wait_ended(STOP_WAIT).await;
        }
        Some(())
    }

    /// Cancels job `id` if it is running and not past its commit point
    /// (S-18.17), waiting up to [`STOP_WAIT`] for it to write its mark, for
    /// the command queue (S-18.36): whether it was cancelled.
    pub(crate) async fn cancel_running(&self, id: u64) -> bool {
        let Some(job) = self.jobs.find(id) else {
            return false;
        };
        let cancelled = job.cancel();
        if cancelled {
            job.wait_ended(STOP_WAIT).await;
        }
        cancelled
    }

    /// The models folder, where downloads go.
    pub(crate) fn models_dir(&self) -> &std::path::Path {
        &self.work.models_dir
    }

    /// The stop sequence has begun (S-1.24): no new download starts.
    pub(crate) fn refuse_new(&self) {
        self.jobs.table().stop();
    }

    /// The stop sequence (S-1.25), once open connections are done: no new
    /// download starts, every running job is cancelled, and every job whose
    /// thread has not ended gets up to [`STOP_WAIT`] in all to write its
    /// mark. A job past its commit point finishes by itself.
    pub(crate) async fn stop_all(&self) {
        self.refuse_new();
        let active = self.jobs.active();
        for job in &active {
            job.cancel();
        }
        let waits = active.iter().map(|job| job.wait_ended(STOP_WAIT));
        futures_util::future::join_all(waits).await;
    }
}

/// A repo held against new downloads while it is removed from disk; given
/// back when dropped.
#[derive(Debug)]
pub(crate) struct Removing {
    jobs: Jobs,
    key: String,
}

impl Drop for Removing {
    fn drop(&mut self) {
        let mut table = self.jobs.table();
        if let Some(at) = table.removing.iter().position(|key| *key == self.key) {
            table.removing.remove(at);
        }
    }
}

/// The models folder held against new downloads while it is cleared
/// (S-19.38); given back when dropped.
#[derive(Debug)]
pub(crate) struct Clearing {
    jobs: Jobs,
}

impl Drop for Clearing {
    fn drop(&mut self) {
        let mut table = self.jobs.table();
        table.clearing = table.clearing.saturating_sub(1);
    }
}

/// 409 for a download of `repo` asked for while it is removed from disk.
pub(crate) fn being_removed(repo: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        "remove_in_progress",
        format!("'{repo}' is being removed from disk; start the download again when that is done"),
    )
}

/// 409 for removing `name` of `repo` while a download or load of the repo
/// runs.
fn download_in_progress(name: &str, repo: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        "download_in_progress",
        format!(
            "'{name}' was not removed: a download or load of '{repo}' is in progress; wait for it to finish (or cancel it), then try again"
        ),
    )
}

impl Downloads {
    /// Holds the models folder against new downloads while it is cleared
    /// (S-19.38): a download asked for meanwhile gets the removal's 409.
    /// The jobs already running go on; Clear keeps what they write.
    pub(crate) fn hold_clear(&self) -> Clearing {
        self.jobs.table().clearing += 1;
        Clearing {
            jobs: self.jobs.clone(),
        }
    }

    /// Whether a model of `repo` other than `except` is downloading or
    /// loading.
    fn repo_loading_except(&self, repo: &str, except: &str) -> bool {
        self.models.loading_names().iter().any(|name| {
            name != except
                && parse_source(self.source_of(name))
                    .is_ok_and(|source| source.repo_name().eq_ignore_ascii_case(repo))
        })
    }

    /// Checks, before the model `name` of `repo` is unloaded, that nothing
    /// else writes `repo`; `shown` is `name` as the caller sees it.
    pub(crate) fn check_removal(
        &self,
        repo: &str,
        name: &str,
        shown: &str,
    ) -> Result<(), ApiError> {
        let table = self.jobs.table();
        if table.writes_repo(repo) || self.repo_loading_except(repo, name) {
            return Err(download_in_progress(shown, repo));
        }
        Ok(())
    }

    /// Holds `repo` against new downloads while the model `name` is removed
    /// (no load begins meanwhile: the caller holds the loads back), unless
    /// a download or another load of it runs.
    pub(crate) fn hold_removal(
        &self,
        repo: &str,
        name: &str,
        shown: &str,
    ) -> Result<Removing, ApiError> {
        let mut table = self.jobs.table();
        if table.writes_repo(repo) || self.repo_loading_except(repo, name) {
            return Err(download_in_progress(shown, repo));
        }
        let key = repo.to_ascii_lowercase();
        table.removing.push(key.clone());
        Ok(Removing {
            jobs: self.jobs.clone(),
            key,
        })
    }
}

#[cfg(test)]
#[path = "downloads-tests.rs"]
mod tests;
