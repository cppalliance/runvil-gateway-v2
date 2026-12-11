//! Admission to the one speech runtime, and counting the work in hand, so
//! a stop can refuse new sessions, cancel the open ones and wait for the
//! running passes (S-1.24, S-23.5). Ported from Vinnie's
//! `stt/api/src/admission.rs` (spec R-95).

use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use tokio::sync::Notify;
#[derive(Debug)]
struct EpochState {
    cancelled: Arc<AtomicBool>,
    changed: Notify,
}

/// The cancellation every admitted session shares; it cancels only when
/// admission shuts down.
#[derive(Clone, Debug)]
pub(crate) struct SessionEpoch {
    state: Arc<EpochState>,
}

impl SessionEpoch {
    fn new() -> Self {
        Self {
            state: Arc::new(EpochState {
                cancelled: Arc::new(AtomicBool::new(false)),
                changed: Notify::new(),
            }),
        }
    }

    /// Whether admission has shut down.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    /// The flag the shutdown sets, for passes to carry.
    pub(crate) fn cancellation_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.state.cancelled)
    }

    /// Waits until admission shuts down.
    pub(crate) async fn cancelled(&self) {
        let changed = self.state.changed.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        if self.is_cancelled() {
            return;
        }
        changed.await;
    }

    fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::Release);
        self.state.changed.notify_waiters();
    }
}

#[derive(Debug)]
struct AdmissionState {
    open: bool,
    requests: usize,
    jobs: usize,
    epoch: SessionEpoch,
}

/// Admission and the counts of admitted sessions and running passes.
#[derive(Debug)]
pub(crate) struct AdmissionGate {
    state: Mutex<AdmissionState>,
    changed: Condvar,
}

impl Default for AdmissionGate {
    fn default() -> Self {
        Self {
            state: Mutex::new(AdmissionState {
                open: true,
                requests: 0,
                jobs: 0,
                epoch: SessionEpoch::new(),
            }),
            changed: Condvar::new(),
        }
    }
}

impl AdmissionGate {
    /// Admits one session, counted until its last copy drops; `None` once
    /// shut down.
    pub(crate) fn admit(self: &Arc<Self>) -> Option<AdmissionLease> {
        let mut state = self.lock();
        if !state.open {
            return None;
        }
        state.requests += 1;
        Some(AdmissionLease {
            owner: Arc::new(RequestOwner {
                gate: Arc::clone(self),
            }),
            epoch: state.epoch.clone(),
        })
    }

    /// Stops admitting and cancels the epoch, so admitted sessions end
    /// rather than wait on a runtime that is going away.
    pub(crate) fn shutdown(&self) {
        let epoch = {
            let mut state = self.lock();
            state.open = false;
            state.epoch.clone()
        };
        epoch.cancel();
        self.changed.notify_all();
    }

    /// The admitted sessions and running passes.
    #[cfg(test)]
    pub(crate) fn counts(&self) -> (usize, usize) {
        let state = self.lock();
        (state.requests, state.jobs)
    }

    /// Waits until no session and no pass is counted. Blocks its thread.
    pub(crate) fn wait_until_idle(&self) {
        let mut state = self.lock();
        while state.requests != 0 || state.jobs != 0 {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, AdmissionState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts one pass of a session of `epoch`; `None` once shut down.
    fn start_job(self: &Arc<Self>, epoch: &SessionEpoch) -> Option<JobLease> {
        let mut state = self.lock();
        if !state.open || !Arc::ptr_eq(&state.epoch.state, &epoch.state) || epoch.is_cancelled() {
            return None;
        }
        state.jobs += 1;
        Some(JobLease {
            gate: Arc::clone(self),
        })
    }

    fn finish(&self, count: impl FnOnce(&mut AdmissionState) -> &mut usize) {
        let mut state = self.lock();
        let count = count(&mut state);
        *count = count.saturating_sub(1);
        drop(state);
        self.changed.notify_all();
    }
}

#[derive(Debug)]
struct RequestOwner {
    gate: Arc<AdmissionGate>,
}

impl Drop for RequestOwner {
    fn drop(&mut self) {
        self.gate.finish(|state| &mut state.requests);
    }
}

/// One admitted session; copies share its count.
#[derive(Clone, Debug)]
pub(crate) struct AdmissionLease {
    owner: Arc<RequestOwner>,
    epoch: SessionEpoch,
}

impl AdmissionLease {
    /// The session's cancellation.
    pub(crate) fn epoch(&self) -> &SessionEpoch {
        &self.epoch
    }

    /// Counts one pass of this session; `None` once shut down.
    pub(crate) fn own_job(&self) -> Option<JobLease> {
        self.owner.gate.start_job(&self.epoch)
    }
}

/// One counted pass, until it drops.
#[derive(Debug)]
pub(crate) struct JobLease {
    gate: Arc<AdmissionGate>,
}

impl Drop for JobLease {
    fn drop(&mut self) {
        self.gate.finish(|state| &mut state.jobs);
    }
}

#[cfg(test)]
#[path = "admission-tests.rs"]
mod tests;
