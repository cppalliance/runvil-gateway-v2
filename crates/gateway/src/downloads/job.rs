//! The jobs of the download manager (S-18.16): each job's progress, kept
//! as plain counters the job's thread sets as bytes arrive, with no lock
//! and nothing written to disk, and its end, set once; a row is worked out
//! only when the list is asked for (WHAT-TO-STEAL-CHECK.md item 8). Jobs
//! are numbered from 1 in each run; the table keeps every running job and
//! the [`KEPT_FINISHED`] newest finished ones.
//!
//! The table also answers a load that would write a version a job is
//! writing (S-18.21): it is refused while a job writes that same version,
//! or another version of its repo when this version is not complete on the
//! computer.

use crate::download::pick::HfSource;
use crate::download::pick::parse_source;
use crate::library::found;
use crate::progress::queue::Slot;
use schemars::JsonSchema;
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::watch;
/// How many finished jobs the list keeps (S-18.16).
pub(crate) const KEPT_FINISHED: usize = 50;

/// How a job stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    /// Fetching.
    Running,
    /// Past its commit point: its last file is placed and its record
    /// written, so a cancel is too late; listed as running.
    Committed,
    /// Every file fetched; the model it became (S-18.18).
    Done(String),
    /// Ended with these reasons.
    Failed(String),
    /// Cancelled (S-18.17).
    Cancelled,
}

impl Status {
    /// Its name in a row.
    fn name(&self) -> &'static str {
        match self {
            Self::Running | Self::Committed => "running",
            Self::Done(_) => "done",
            Self::Failed(_) => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// One download of one version, started by `POST /admin/downloads`.
#[derive(Debug)]
pub(crate) struct Job {
    /// Its number.
    pub(crate) id: u64,
    /// `source` as sent.
    pub(crate) source: String,
    /// `source`, read.
    pub(crate) parsed: HfSource,
    /// When it started.
    started: Instant,
    /// Bytes on the computer so far, those already there included.
    done: AtomicU64,
    /// All its bytes, once the file list is read.
    total: AtomicU64,
    /// How it stands; changed only when it ends.
    status: Mutex<Status>,
    /// Set by a cancel.
    cancel: watch::Sender<bool>,
    /// Set once its thread has ended, its mark written.
    ended: watch::Sender<bool>,
    /// Its place in the command queue (S-18.36), left when it ends.
    slot: Mutex<Option<Slot>>,
}

impl Job {
    /// Job `id` for `source`, running.
    pub(crate) fn new(id: u64, source: String, parsed: HfSource) -> Self {
        Self {
            id,
            source,
            parsed,
            started: Instant::now(),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            status: Mutex::new(Status::Running),
            cancel: watch::Sender::new(false),
            ended: watch::Sender::new(false),
            slot: Mutex::new(None),
        }
    }

    /// Gives it its place in the command queue (S-18.36), which it leaves
    /// when it ends.
    pub(crate) fn queued(&self, slot: Slot) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(slot);
    }

    /// Its status, locked.
    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether it is running.
    pub(crate) fn is_running(&self) -> bool {
        matches!(*self.status(), Status::Running | Status::Committed)
    }

    /// Whether its thread has not ended yet: it may still be writing,
    /// also once it reads cancelled (S-18.21).
    pub(crate) fn is_active(&self) -> bool {
        !*self.ended.borrow()
    }

    /// Takes it past its commit point unless it was cancelled first: from
    /// then on a cancel is too late (S-18.17). Whether it is past it.
    pub(crate) fn commit(&self) -> bool {
        let mut now = self.status();
        match *now {
            Status::Running => {
                *now = Status::Committed;
                true
            }
            Status::Committed => true,
            _ => false,
        }
    }

    /// Its bytes on the computer so far are `done`.
    pub(crate) fn set_done(&self, done: u64) {
        self.done.store(done, Ordering::Relaxed);
    }

    /// Its bytes in all are `total`, `done` of them on the computer.
    pub(crate) fn set_sizes(&self, done: u64, total: u64) {
        self.total.store(total, Ordering::Relaxed);
        self.done.store(done, Ordering::Relaxed);
    }

    /// Ends it as `status` while it runs; false when it had already ended
    /// (a cancel came first).
    pub(crate) fn end(&self, status: Status) -> bool {
        let mut now = self.status();
        if !matches!(*now, Status::Running | Status::Committed) {
            return false;
        }
        *now = status;
        true
    }

    /// Cancels it while it runs and has not reached its commit point
    /// (S-18.17): it ends `cancelled` at once and its thread is told.
    /// Whether it was cancelled; past the commit point it ends by itself.
    pub(crate) fn cancel(&self) -> bool {
        let mut now = self.status();
        if *now != Status::Running {
            return false;
        }
        *now = Status::Cancelled;
        drop(now);
        self.cancel.send_replace(true);
        true
    }

    /// Waits until it is cancelled; never ends otherwise.
    pub(crate) async fn cancelled(&self) {
        let mut cancel = self.cancel.subscribe();
        if cancel.wait_for(|cancelled| *cancelled).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Its thread has ended.
    pub(crate) fn finished(&self) {
        drop(
            self.slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        self.ended.send_replace(true);
    }

    /// Waits until its thread has ended, at most `within`.
    pub(crate) async fn wait_ended(&self, within: Duration) {
        let mut ended = self.ended.subscribe();
        let _ = tokio::time::timeout(within, ended.wait_for(|ended| *ended)).await;
    }

    /// Its row (S-18.16).
    pub(crate) fn row(&self) -> Row {
        let status = self.status().clone();
        let running = matches!(status, Status::Running | Status::Committed);
        let (error, model) = match &status {
            Status::Failed(error) => (Some(error.clone()), None),
            Status::Done(model) => (None, Some(model.clone())),
            Status::Running | Status::Committed | Status::Cancelled => (None, None),
        };
        Row::new(
            Some(self.id),
            self.source.clone(),
            status.name(),
            error,
            Counts {
                done: self.done.load(Ordering::Relaxed),
                total: self.total.load(Ordering::Relaxed),
                running_for: running.then(|| self.started.elapsed()),
            },
            model,
            "download",
        )
    }
}

/// A row's bytes, and how long it has been running while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    /// `bytes_done`.
    pub(crate) done: u64,
    /// `bytes_total`.
    pub(crate) total: u64,
    /// The time since it started (a load's row: since it began fetching),
    /// while running.
    pub(crate) running_for: Option<Duration>,
}

/// One row of `GET /admin/downloads` (S-18.16), in its order.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[schemars(rename = "Download")]
pub(crate) struct Row {
    id: Option<u64>,
    source: String,
    status: &'static str,
    error: Option<String>,
    bytes_done: u64,
    bytes_total: u64,
    fraction: Option<f64>,
    bytes_per_second: u64,
    eta_seconds: Option<u64>,
    model: Option<String>,
    started_by: &'static str,
}

/// `value` rounded to a whole number, 0 when below 0.5.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is not negative, and one above u64's range saturates"
)]
fn whole(value: f64) -> u64 {
    value.round() as u64
}

/// `bytes` as a float; exact up to 2⁵³ bytes, far above any download.
#[expect(
    clippy::cast_precision_loss,
    reason = "byte counts are far below 2^53, where the conversion is exact"
)]
fn float(bytes: u64) -> f64 {
    bytes as f64
}

impl Row {
    /// The row of these fields, with `fraction`, `bytes_per_second` and
    /// `eta_seconds` worked out from `counts`.
    pub(crate) fn new(
        id: Option<u64>,
        source: String,
        status: &'static str,
        error: Option<String>,
        counts: Counts,
        model: Option<String>,
        started_by: &'static str,
    ) -> Self {
        let Counts {
            done,
            total,
            running_for,
        } = counts;
        let fraction = (total > 0).then(|| (float(done) / float(total)).min(1.0));
        let seconds = running_for.map_or(0.0, |time| time.as_secs_f64());
        let bytes_per_second = if seconds > 0.0 {
            whole(float(done) / seconds)
        } else {
            0
        };
        let eta_seconds = (bytes_per_second > 0 && total > done)
            .then(|| whole(float(total - done) / float(bytes_per_second)));
        Self {
            id,
            source,
            status,
            error,
            bytes_done: done,
            bytes_total: total,
            fraction,
            bytes_per_second,
            eta_seconds,
            model,
            started_by,
        }
    }

    /// The row as a caller sees it: `shown` gives its model's name, and
    /// `hide` the paths in its error (S-3.9, S-3.10).
    pub(crate) fn shown(
        mut self,
        shown: impl Fn(&str) -> String,
        hide: impl Fn(&str) -> String,
    ) -> Self {
        self.model = self.model.as_deref().map(shown);
        self.error = self.error.as_deref().map(hide);
        self
    }
}

/// The jobs of one Gateway; clones share them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Jobs(Arc<Mutex<Table>>);

/// The jobs, in the order they were created.
#[derive(Debug, Default)]
pub(crate) struct Table {
    /// The last number given.
    last: u64,
    /// The jobs.
    jobs: Vec<Arc<Job>>,
    /// The files jobs are writing now, in lower case.
    writing: Vec<String>,
    /// Set by the stop sequence: no new job starts (S-1.24).
    stopping: bool,
    /// The repos being removed from disk (S-19.24), in lower case.
    pub(super) removing: Vec<String>,
    /// How many clears of the models folder run (S-19.38): no job starts.
    pub(super) clearing: usize,
}

/// A file one job writes, so no other writes it at the same time (two
/// versions of a repo share its projector); given back when dropped, also
/// when a cancel drops the fetching.
#[derive(Debug)]
pub(crate) struct Writing<'a> {
    jobs: &'a Jobs,
    key: String,
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.jobs.table().writing.retain(|key| *key != self.key);
    }
}

impl Table {
    /// No new job starts from now on (S-1.24).
    pub(crate) fn stop(&mut self) {
        self.stopping = true;
    }

    /// Whether the stop sequence has begun.
    pub(crate) fn is_stopping(&self) -> bool {
        self.stopping
    }

    /// Whether a job whose thread has not ended writes a version of `repo`
    /// (`org/repo`, letter case ignored).
    pub(crate) fn writes_repo(&self, repo: &str) -> bool {
        self.jobs
            .iter()
            .any(|job| job.is_active() && job.parsed.repo_name().eq_ignore_ascii_case(repo))
    }

    /// The running job of `source`, letter case ignored.
    pub(crate) fn running(&self, source: &str) -> Option<Arc<Job>> {
        self.jobs
            .iter()
            .find(|job| job.is_running() && job.source.eq_ignore_ascii_case(source))
            .cloned()
    }

    /// A new running job of `source`; the finished jobs past the
    /// [`KEPT_FINISHED`] newest are forgotten.
    pub(crate) fn add(&mut self, source: String, parsed: HfSource) -> Arc<Job> {
        let finished = self.jobs.iter().filter(|job| !job.is_running()).count();
        let mut forget = finished.saturating_sub(KEPT_FINISHED);
        self.jobs.retain(|job| {
            if forget > 0 && !job.is_running() && !job.is_active() {
                forget -= 1;
                false
            } else {
                true
            }
        });
        self.last += 1;
        let job = Arc::new(Job::new(self.last, source, parsed));
        self.jobs.push(Arc::clone(&job));
        job
    }
}

impl Jobs {
    /// The table, locked.
    pub(crate) fn table(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every running job and the [`KEPT_FINISHED`] newest finished ones,
    /// in the order they were created.
    pub(crate) fn listed(&self) -> Vec<Arc<Job>> {
        let jobs: Vec<(Arc<Job>, bool)> = self
            .table()
            .jobs
            .iter()
            .map(|job| (Arc::clone(job), job.is_running()))
            .collect();
        let mut finished = jobs.iter().filter(|(_, running)| !running).count();
        jobs.into_iter()
            .filter(|(_, running)| {
                if *running {
                    return true;
                }
                finished = finished.saturating_sub(1);
                finished < KEPT_FINISHED
            })
            .map(|(job, _)| job)
            .collect()
    }

    /// Every job whose thread has not ended yet, cancelled ones included.
    pub(crate) fn active(&self) -> Vec<Arc<Job>> {
        let table = self.table();
        table
            .jobs
            .iter()
            .filter(|job| job.is_active())
            .cloned()
            .collect()
    }

    /// The file at `path` for one job to write, unless another job writes
    /// it now (letter case ignored, as Windows names files).
    pub(crate) fn claim(&self, path: &Path) -> Option<Writing<'_>> {
        let key = path.to_string_lossy().to_lowercase();
        let mut table = self.table();
        if table.writing.contains(&key) {
            return None;
        }
        table.writing.push(key.clone());
        Some(Writing { jobs: self, key })
    }

    /// Job `id`, when the list still has it.
    pub(crate) fn find(&self, id: u64) -> Option<Arc<Job>> {
        self.table().jobs.iter().find(|job| job.id == id).cloned()
    }

    /// Why a load of `source` into `models_dir` must not go on: its repo is
    /// being removed from disk (S-19.24); or a job writes that same version,
    /// or another version of its repo while this one is not complete on the
    /// computer (S-18.21); `None` when it may.
    pub(crate) fn refuses_load(&self, models_dir: &Path, source: &str) -> Option<String> {
        let wanted = parse_source(source).ok()?;
        let repo = wanted.repo_name();
        let (same, other) = {
            let table = self.table();
            if table.removing.contains(&repo.to_ascii_lowercase()) {
                return Some(format!(
                    "'{repo}' is being removed from disk; load it again when that is done"
                ));
            }
            let writing = table.jobs.iter().filter(|job| {
                job.is_active() && job.parsed.repo_name().eq_ignore_ascii_case(&repo)
            });
            writing.fold((false, false), |(same, other), job| {
                let this = job.parsed.quant.eq_ignore_ascii_case(&wanted.quant);
                (same || this, other || !this)
            })
        };
        let complete =
            || found::version(models_dir, None, &wanted.org, &wanted.repo, &wanted.quant).is_some();
        (same || (other && !complete()))
            .then(|| format!("'{repo}' is currently being downloaded by the download manager"))
    }
}

#[cfg(test)]
#[path = "job-tests.rs"]
mod tests;
