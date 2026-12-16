//! Rate-limited, singleflight, SHA-256-keyed Hugging Face token validator
//! (`POST /admin/hf/token/validate`).

use crate::hub::Hub;
use reqwest::Client;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use schemars::JsonSchema;
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::watch;

pub(crate) const LIMIT: Duration = Duration::from_secs(10);
pub(crate) const WAIT: Duration = Duration::from_secs(30);
pub(crate) const HOUR: Duration = Duration::from_secs(3600);
pub(crate) const SHORT: Duration = Duration::from_secs(15);
pub(crate) const MAX_KEPT: usize = 4096;
pub(crate) const CHECKS_PER_HOUR: usize = 3;
pub(crate) const MAX_CALLERS: usize = 4096;

/// What the check says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "HfTokenCheckStatus")]
pub enum Status {
    /// No token to check.
    Missing,
    /// Hugging Face accepts it.
    Valid,
    /// Hugging Face refuses it (401).
    Invalid,
    /// Hugging Face answered 429, or this caller has used up its checks.
    RateLimited,
    /// Any other answer, no answer within 10 seconds, or no connection.
    Unavailable,
}

/// `POST /admin/hf/token/validate`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "HfTokenCheck")]
pub struct Checked {
    /// What the check says.
    pub status: Status,
    /// With `rate_limited` only: the seconds to wait before checking again
    /// (at least 1), or null when not known.
    pub retry_after_seconds: Option<u64>,
}

impl Checked {
    const fn plain(status: Status) -> Self {
        Self {
            status,
            retry_after_seconds: None,
        }
    }
}

#[derive(Default)]
struct State {
    kept: Kept,
    callers: Callers,
    running: HashMap<Key, watch::Receiver<Option<Checked>>>,
}

/// In-memory cache, singleflight coalescer, and per-caller rate limiter for
/// Hugging Face token validation. All fields are private and `Debug` omits
/// tokens and hashes.
pub struct Checks {
    state: Arc<Mutex<State>>,
    limit: Duration,
    wait: Duration,
    clock: Clock,
}

pub(crate) type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

impl fmt::Debug for Checks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checks")
            .field("limit", &self.limit)
            .field("wait", &self.wait)
            .finish_non_exhaustive()
    }
}

impl Default for Checks {
    fn default() -> Self {
        Self::with_limits(LIMIT, WAIT)
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Checks {
    pub(crate) fn with_limits(limit: Duration, wait: Duration) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            limit,
            wait,
            clock: Arc::new(Instant::now),
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Validates `token` against `<base>/api/whoami-v2` on behalf of `caller`
    /// using `client`.
    pub async fn check(
        &self,
        client: &Client,
        base: &str,
        token: Option<String>,
        caller: IpAddr,
    ) -> Checked {
        let Some(token) = token else {
            return Checked::plain(Status::Missing);
        };
        let key = key_of(&token, base);
        let mut answer = {
            let mut state = locked(&self.state);
            let now = (self.clock)();
            if let Some(kept) = state.kept.get(&key, now) {
                return kept;
            }
            if let Some(running) = state.running.get(&key) {
                running.clone()
            } else {
                if let Err(seconds) = state.callers.take(caller, now) {
                    return Checked {
                        status: Status::RateLimited,
                        retry_after_seconds: Some(seconds),
                    };
                }
                let (send, receive) = watch::channel(None);
                state.running.insert(key.clone(), receive.clone());
                let hub = Hub::with_client(client.clone(), base, Some(&token));
                let under_way = UnderWay {
                    state: Arc::clone(&self.state),
                    key,
                    caller,
                    made: now,
                    clock: Arc::clone(&self.clock),
                };
                let limit = self.limit;
                // Spawned independently so an early-disconnecting caller leaves
                // the in-flight check running to populate the cache and wake
                // coalesced waiters.
                tokio::spawn(async move {
                    let asked = ask(&hub, limit).await;
                    let answer = asked.answer;
                    under_way.done(&asked);
                    // All waiters may have timed out or disconnected meanwhile.
                    let _ = send.send(Some(answer));
                });
                receive
            }
        };
        match tokio::time::timeout(self.wait, answer.wait_for(Option::is_some)).await {
            Ok(Ok(found)) => found.unwrap_or(Checked::plain(Status::Unavailable)),
            Ok(Err(_)) | Err(_) => Checked::plain(Status::Unavailable),
        }
    }
}

struct UnderWay {
    state: Arc<Mutex<State>>,
    key: Key,
    caller: IpAddr,
    made: Instant,
    clock: Clock,
}

impl UnderWay {
    fn done(&self, asked: &Asked) {
        let now = (self.clock)();
        let mut state = locked(&self.state);
        if !asked.reached {
            state.callers.give_back(self.caller, self.made);
        }
        let kept_for = kept_for(&asked.answer, asked.retry_after);
        state
            .kept
            .keep(self.key.clone(), asked.answer, kept_for, now);
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        locked(&self.state).running.remove(&self.key);
    }
}

fn key_of(token: &str, base: &str) -> Key {
    (Sha256::digest(token.as_bytes()).into(), base.to_owned())
}

fn retry_after(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|seconds| seconds.max(1))
}

struct Asked {
    answer: Checked,
    retry_after: Option<u64>,
    reached: bool,
}

impl Asked {
    const NONE: Self = Self {
        answer: Checked::plain(Status::Unavailable),
        retry_after: None,
        reached: false,
    };
}

async fn ask(hub: &Hub, limit: Duration) -> Asked {
    let url = format!("{}/api/whoami-v2", hub.base());
    let response = match tokio::time::timeout(limit, hub.get(&url, None)).await {
        Ok(Ok(response)) => response,
        Ok(Err(reason)) => {
            tracing::warn!("checking a Hugging Face token: no answer ({reason})");
            return Asked::NONE;
        }
        Err(_) => {
            tracing::warn!(
                "checking a Hugging Face token: no answer within {} seconds",
                limit.as_secs()
            );
            return Asked::NONE;
        }
    };
    let code = response.status().as_u16();
    let retry = retry_after(response.headers());
    let answer = match code {
        200..=299 => Checked::plain(Status::Valid),
        401 => Checked::plain(Status::Invalid),
        429 => Checked {
            status: Status::RateLimited,
            retry_after_seconds: retry,
        },
        _ => Checked::plain(Status::Unavailable),
    };
    tracing::info!(
        "checked a Hugging Face token: Hugging Face answered {code} ({:?})",
        answer.status
    );
    Asked {
        answer,
        retry_after: retry,
        reached: true,
    }
}

pub(crate) type Key = ([u8; 32], String);

#[derive(Clone, Copy)]
struct Entry {
    answer: Checked,
    until: Instant,
    wait_until: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Kept {
    answers: HashMap<Key, Entry>,
}

impl fmt::Debug for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kept")
            .field("answers", &self.answers.len())
            .finish()
    }
}

impl Kept {
    pub(crate) fn get(&self, key: &Key, now: Instant) -> Option<Checked> {
        let entry = self.answers.get(key).filter(|entry| now < entry.until)?;
        let mut answer = entry.answer;
        if let Some(wait_until) = entry.wait_until {
            let left = wait_until.saturating_duration_since(now);
            let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
            answer.retry_after_seconds = Some(seconds.max(1));
        }
        Some(answer)
    }

    pub(crate) fn keep(&mut self, key: Key, answer: Checked, kept_for: Duration, now: Instant) {
        let Some(until) = now.checked_add(kept_for) else {
            return;
        };
        if self.answers.len() >= MAX_KEPT && !self.answers.contains_key(&key) {
            self.answers.retain(|_, entry| now < entry.until);
            if self.answers.len() >= MAX_KEPT {
                return;
            }
        }
        let wait_until = answer
            .retry_after_seconds
            .and_then(|seconds| now.checked_add(Duration::from_secs(seconds)));
        self.answers.insert(
            key,
            Entry {
                answer,
                until,
                wait_until,
            },
        );
    }
}

pub(crate) fn kept_for(answer: &Checked, retry_after: Option<u64>) -> Duration {
    match answer.status {
        Status::Valid | Status::Invalid => HOUR,
        _ => retry_after.map_or(SHORT, |seconds| SHORT.max(Duration::from_secs(seconds))),
    }
}

#[derive(Default)]
pub(crate) struct Callers {
    seen: HashMap<IpAddr, VecDeque<Instant>>,
}

impl fmt::Debug for Callers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Callers")
            .field("addresses", &self.seen.len())
            .finish()
    }
}

impl Callers {
    pub(crate) fn take(&mut self, caller: IpAddr, now: Instant) -> Result<(), u64> {
        let caller = one_for_loopback(caller);
        if !self.seen.contains_key(&caller) && self.seen.len() >= MAX_CALLERS {
            self.seen.retain(|_, checks| {
                drop_old(checks, now);
                !checks.is_empty()
            });
            if self.seen.len() >= MAX_CALLERS {
                return Err(HOUR.as_secs());
            }
        }
        let checks = self.seen.entry(caller).or_default();
        drop_old(checks, now);
        if checks.len() >= CHECKS_PER_HOUR {
            let oldest = checks.front().copied().unwrap_or(now);
            let left = HOUR.saturating_sub(now.saturating_duration_since(oldest));
            return Err(left.as_secs() + 1);
        }
        checks.push_back(now);
        Ok(())
    }

    pub(crate) fn give_back(&mut self, caller: IpAddr, made: Instant) {
        let caller = one_for_loopback(caller);
        if let Some(checks) = self.seen.get_mut(&caller)
            && let Some(place) = checks.iter().position(|taken| *taken == made)
        {
            checks.remove(place);
        }
    }
}

fn one_for_loopback(caller: IpAddr) -> IpAddr {
    let caller = caller.to_canonical();
    if caller.is_loopback() {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        caller
    }
}

fn drop_old(checks: &mut VecDeque<Instant>, now: Instant) {
    while checks
        .front()
        .is_some_and(|made| now.saturating_duration_since(*made) >= HOUR)
    {
        checks.pop_front();
    }
}

#[cfg(test)]
#[path = "validate-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "validate-memory-tests.rs"]
mod memory_tests;
