//! The open live sessions, at most 8 at once (S-23.7): a ninth upgrade
//! request gets a bare 429 (S-23.1). A closed session keeps its place
//! until the passes it leaves running have ended. Ported from Vinnie's
//! `stt/api/src/realtime/registry.rs`, without its test-only clean-up
//! signal and failure count (a pass that panicked is logged instead).

use std::sync::PoisonError;

#[cfg(all(test, loom))]
use loom::sync::{Arc, Mutex, MutexGuard};
#[cfg(not(all(test, loom)))]
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::task::JoinHandle;

/// The most sessions open at once (S-23.7).
const MAX_SESSIONS: usize = 8;

/// The count of places taken.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    taken: Arc<Mutex<usize>>,
}

impl Registry {
    /// Creates an empty session registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes a place, or `None` when all 8 are taken; there is no queue.
    #[must_use]
    pub fn register(&self) -> Option<Registration> {
        let mut taken = lock(&self.taken);
        if *taken == MAX_SESSIONS {
            return None;
        }
        *taken += 1;
        Some(Registration {
            taken: Some(Arc::clone(&self.taken)),
        })
    }

    /// The places taken now.
    #[must_use]
    pub fn active(&self) -> usize {
        *lock(&self.taken)
    }
}

/// One session's place, given back when it drops.
#[derive(Debug)]
pub struct Registration {
    taken: Option<Arc<Mutex<usize>>>,
}

impl Registration {
    /// Cancels the closed session's passes and keeps the place until they
    /// have ended.
    pub(crate) fn retire<T, U>(&mut self, interim: Vec<JoinHandle<T>>, finals: Vec<JoinHandle<U>>)
    where
        T: Send + 'static,
        U: Send + 'static,
    {
        interim.iter().for_each(JoinHandle::abort);
        finals.iter().for_each(JoinHandle::abort);
        if interim.is_empty() && finals.is_empty() {
            return;
        }
        // Outside the runtime (it is going away) the place goes back now.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let Some(registration) = self.take() else {
            return;
        };
        runtime.spawn(async move {
            // Own the place before the first poll: dropping this future
            // during runtime shutdown must release it as well as completion.
            let _registration = registration;
            let panicked = joined(interim).await + joined(finals).await;
            if panicked > 0 {
                tracing::warn!(panicked, "a closed live session's pass had panicked");
            }
        });
    }

    /// Transfers the place to cleanup; the disconnected session no longer
    /// releases it. The new owner releases it even if cleanup is cancelled.
    fn take(&mut self) -> Option<Self> {
        self.taken.take().map(|taken| Self { taken: Some(taken) })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(taken) = self.taken.take() {
            release(&taken);
        }
    }
}

/// Waits for every task; the count of those that panicked (a cancelled
/// one is expected).
async fn joined<T>(tasks: Vec<JoinHandle<T>>) -> usize {
    let mut panicked = 0;
    for task in tasks {
        if task.await.is_err_and(|error| !error.is_cancelled()) {
            panicked += 1;
        }
    }
    panicked
}

fn release(taken: &Mutex<usize>) {
    let mut taken = lock(taken);
    *taken = taken.saturating_sub(1);
}

fn lock(taken: &Mutex<usize>) -> MutexGuard<'_, usize> {
    taken.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, not(loom)))]
#[path = "realtime_registry-tests.rs"]
mod tests;

#[cfg(all(test, loom))]
#[path = "realtime_registry-tests-loom.rs"]
mod loom_tests;
