//! Disk work run on its own, at most one at a time per key, and waited for
//! only so long (OVERNIGHT-DECISIONS.md, decision 13): a caller that stops
//! waiting leaves the work running, and the next caller for the same key
//! waits for that work instead of starting another, so a hung disk never
//! piles up reads. Work that panics is a failure, never an answer.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;

/// What became of the work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<V> {
    /// It ended with this answer.
    Done(V),
    /// It ended without one (it panicked), for this reason.
    Failed(String),
    /// It had not ended when the caller stopped waiting.
    TimedOut,
}

/// A finished work's result, as sent to the callers.
#[derive(Debug, Clone)]
enum Sent<V> {
    Done(V),
    Failed(String),
}

/// The work under way, by key.
type Running<K, V> = Arc<Mutex<HashMap<K, watch::Receiver<Option<Sent<V>>>>>>;

/// Work under way, one per key.
#[derive(Debug)]
pub struct Shared<K, V> {
    running: Running<K, V>,
}

impl<K, V> Default for Shared<K, V> {
    fn default() -> Self {
        Self {
            running: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

/// `mutex`'s value, also after a panic elsewhere.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<K, V> Shared<K, V>
where
    K: Eq + Hash + Clone + Send + 'static,
    V: Clone + Send + Sync + 'static,
{
    /// Nothing under way.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The answer of the work for `key`: the one under way, else `work`,
    /// started now on a thread of its own; waited for at most `wait`.
    pub async fn run(
        &self,
        key: K,
        wait: Duration,
        work: impl FnOnce() -> V + Send + 'static,
    ) -> Outcome<V> {
        let mut receiver = {
            let mut running = locked(&self.running);
            if let Some(receiver) = running.get(&key) {
                receiver.clone()
            } else {
                let (send, receive) = watch::channel(None);
                running.insert(key.clone(), receive.clone());
                let map = Arc::clone(&self.running);
                tokio::spawn(async move {
                    let result = match tokio::task::spawn_blocking(work).await {
                        Ok(answer) => Sent::Done(answer),
                        Err(error) => Sent::Failed(format!("the disk work stopped: {error}")),
                    };
                    // Nobody may be waiting any more.
                    let _ = send.send(Some(result));
                    locked(&map).remove(&key);
                });
                receive
            }
        };
        match tokio::time::timeout(wait, receiver.wait_for(Option::is_some)).await {
            Ok(Ok(result)) => match result.clone() {
                Some(Sent::Done(answer)) => Outcome::Done(answer),
                Some(Sent::Failed(reason)) => Outcome::Failed(reason),
                None => Outcome::Failed("the disk work ended without an answer".to_owned()),
            },
            Ok(Err(_)) => Outcome::Failed("the disk work ended without an answer".to_owned()),
            Err(_) => Outcome::TimedOut,
        }
    }

    /// Whether work for `key` is under way.
    #[must_use]
    pub fn running(&self, key: &K) -> bool {
        locked(&self.running).contains_key(key)
    }
}

#[cfg(test)]
#[path = "shared-tests.rs"]
mod tests;
