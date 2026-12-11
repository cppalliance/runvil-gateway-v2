//! Checking a Hugging Face token (S-17.9, S-17.10): `POST
//! /admin/hf/token/validate`, signed up in `routes`.
//!
//! The token is the request's (S-17.5): the caller's `X-Runvil-HF-Token`;
//! else, for the owner's page, the Gateway's own; else none, which answers
//! `missing` without asking anything. Otherwise the Gateway sends `GET
//! <[hf] base_url>/api/whoami-v2` with `Authorization: Bearer <token>`,
//! following redirects as S-17.4 says (the token never goes past Hugging
//! Face's own address), and reads only the status: 2xx `valid`, 401
//! `invalid`, 429 `rate_limited` (with `Retry-After` read as whole seconds,
//! at least 1; anything else in it counts as none), anything else, no
//! answer within 10 seconds or no connection `unavailable`.
//!
//! What it remembers and its limits are in `memory`, in memory only: a
//! kept answer is given first; then a check under way for the same token
//! and address is waited for (at most 30 seconds, then `unavailable`);
//! only then is one of the caller's three checks an hour used, and given
//! back when Hugging Face does not answer (no connection, or nothing
//! within the limit), since only checks that reach it count. The caller is
//! the peer's address, its port aside, with every loopback address one
//! caller. The token is never kept, shown or logged (S-3.15).

use crate::download::hub::Hub;
use reqwest::Client;
use reqwest::header::HeaderMap;
use reqwest::header::RETRY_AFTER;
use schemars::JsonSchema;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;
use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::watch;
/// How long the call to Hugging Face may take in all (S-17.9).
pub(crate) const LIMIT: Duration = Duration::from_secs(10);

/// How long a request waits for a check of the same token under way
/// (S-17.10).
pub(crate) const WAIT: Duration = Duration::from_secs(30);

/// What the check says (S-17.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "HfTokenCheckStatus")]
pub(crate) enum Status {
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

/// `POST /admin/hf/token/validate`'s answer (S-17.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "HfTokenCheck")]
pub(crate) struct Checked {
    /// What the check says.
    pub(crate) status: Status,
    /// With `rate_limited` only: the seconds to wait before checking again
    /// (at least 1), or null when not known.
    pub(crate) retry_after_seconds: Option<u64>,
}

impl Checked {
    /// An answer without a wait.
    const fn plain(status: Status) -> Self {
        Self {
            status,
            retry_after_seconds: None,
        }
    }
}

/// The checks' state: answers kept, the callers' checks, and the checks
/// under way by token and address.
#[derive(Default)]
struct State {
    kept: Kept,
    callers: Callers,
    running: HashMap<Key, watch::Receiver<Option<Checked>>>,
}

/// The token check's memory and limits, one per Gateway (S-17.10). Its
/// `Debug` shows no token and no hash.
pub(crate) struct Checks {
    state: Arc<Mutex<State>>,
    /// How long the call to Hugging Face may take.
    limit: Duration,
    /// How long a request waits for a check under way.
    wait: Duration,
    /// The time now.
    clock: Clock,
}

/// Where the checks read the time now.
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

/// `mutex`'s value, also after a panic elsewhere.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Checks {
    /// Checks with these limits instead of the spec's.
    pub(crate) fn with_limits(limit: Duration, wait: Duration) -> Self {
        Self {
            state: Arc::new(Mutex::new(State::default())),
            limit,
            wait,
            clock: Arc::new(Instant::now),
        }
    }

    /// The same, reading the time from `clock`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// What Hugging Face at `base` says of `token` for `caller`, through
    /// `client`.
    pub(crate) async fn check(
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
                // On its own, so a caller that stops waiting leaves it to
                // answer the others.
                tokio::spawn(async move {
                    let asked = ask(&hub, limit).await;
                    let answer = asked.answer;
                    under_way.done(&asked);
                    // Nobody may be waiting any more.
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

/// A check under way: when it ends, even by a panic, it is no longer
/// running; with an answer, the answer is kept.
struct UnderWay {
    state: Arc<Mutex<State>>,
    key: Key,
    /// Who asked, and when their check was taken.
    caller: IpAddr,
    made: Instant,
    clock: Clock,
}

impl UnderWay {
    /// Keeps what was `asked`; a check Hugging Face never answered is
    /// given back to its caller.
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

/// The key an answer for `token` at `base` is kept by: the token's SHA-256,
/// never the token.
fn key_of(token: &str, base: &str) -> Key {
    (Sha256::digest(token.as_bytes()).into(), base.to_owned())
}

/// Hugging Face's `Retry-After` in `headers`, read as whole seconds, at
/// least 1; none when missing or not a number.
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

/// What asking Hugging Face gave.
struct Asked {
    answer: Checked,
    /// Its `Retry-After`, in seconds.
    retry_after: Option<u64>,
    /// Whether Hugging Face answered at all.
    reached: bool,
}

impl Asked {
    /// No answer from Hugging Face.
    const NONE: Self = Self {
        answer: Checked::plain(Status::Unavailable),
        retry_after: None,
        reached: false,
    };
}

/// Asks Hugging Face through `hub` within `limit`.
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

use std::collections::VecDeque;
use std::net::Ipv4Addr;
/// How long `valid` and `invalid` are kept, and the window of the caller
/// limit.
pub(crate) const HOUR: Duration = Duration::from_secs(3600);

/// How long the other answers are kept, unless `Retry-After` is longer.
pub(crate) const SHORT: Duration = Duration::from_secs(15);

/// The most answers kept.
pub(crate) const MAX_KEPT: usize = 4096;

/// The most checks that reach Hugging Face per caller address in an hour.
pub(crate) const CHECKS_PER_HOUR: usize = 3;

/// The most caller addresses tracked.
pub(crate) const MAX_CALLERS: usize = 4096;

/// What an answer is kept by: the SHA-256 of the token and the Hugging Face
/// address.
pub(crate) type Key = ([u8; 32], String);

/// An answer kept: until when, and until when Hugging Face asked to wait.
#[derive(Clone, Copy)]
struct Entry {
    answer: Checked,
    until: Instant,
    wait_until: Option<Instant>,
}

/// Answers kept, each until it expires.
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
    /// The answer kept for `key` at `now`, if it has not expired.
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

    /// Keeps `answer` for `key` from `now` for `kept_for`: expired answers
    /// are dropped first when full, and when it is still full it is not
    /// kept.
    pub(crate) fn keep(&mut self, key: Key, answer: Checked, kept_for: Duration, now: Instant) {
        // A time past what the clock can hold is not kept.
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

/// How long `answer` is kept, given Hugging Face's `Retry-After` in
/// seconds (S-17.10).
pub(crate) fn kept_for(answer: &Checked, retry_after: Option<u64>) -> Duration {
    match answer.status {
        Status::Valid | Status::Invalid => HOUR,
        _ => retry_after.map_or(SHORT, |seconds| SHORT.max(Duration::from_secs(seconds))),
    }
}

/// The checks each caller address made in the last hour.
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
    /// Uses one of `caller`'s checks at `now`; else the seconds it must
    /// wait: until the oldest of its three is an hour old, plus 1, or 3600
    /// when no more addresses can be tracked.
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

    /// Gives back the check `caller` took at `made`: it never reached
    /// Hugging Face.
    pub(crate) fn give_back(&mut self, caller: IpAddr, made: Instant) {
        let caller = one_for_loopback(caller);
        if let Some(checks) = self.seen.get_mut(&caller)
            && let Some(place) = checks.iter().position(|taken| *taken == made)
        {
            checks.remove(place);
        }
    }
}

/// `caller`, with every loopback address counted as `127.0.0.1`.
fn one_for_loopback(caller: IpAddr) -> IpAddr {
    let caller = caller.to_canonical();
    if caller.is_loopback() {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        caller
    }
}

/// Drops the checks in `checks` (oldest first) that are an hour old at
/// `now`.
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
