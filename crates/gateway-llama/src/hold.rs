//! GitHub API rate-limit hold shared across `llama.cpp` release lookups and
//! installations.

use reqwest::header::HeaderMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const BODY_START: usize = 2048;

const DEFAULT: Duration = Duration::from_mins(15);
const LONGEST: Duration = Duration::from_hours(1);

/// Shared GitHub rate-limit cooldown timer; all fields are private.
#[derive(Debug, Clone, Default)]
pub struct Hold(Arc<Mutex<Option<Instant>>>);

impl Hold {
    /// Starts or extends the rate-limit hold by `length` (capped at 1 hour).
    pub fn start(&self, length: Duration) {
        self.start_at(Instant::now(), length);
    }

    /// Starts or extends the rate-limit hold from `now`.
    pub fn start_at(&self, now: Instant, length: Duration) {
        let until = now + length.min(LONGEST);
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_none_or(|before| before < until) {
            *held = Some(until);
        }
    }

    /// Remaining hold duration from now, if active.
    #[must_use]
    pub fn remaining(&self) -> Option<Duration> {
        self.remaining_at(Instant::now())
    }

    /// Remaining hold duration after `now`, if active.
    #[must_use]
    pub fn remaining_at(&self, now: Instant) -> Option<Duration> {
        let held = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.and_then(|until| until.checked_duration_since(now))
            .filter(|left| !left.is_zero())
    }
}

/// Formats the rate-limit message for `left` remaining cooldown.
#[must_use]
pub fn hold_text(left: Duration) -> String {
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    format!("GitHub is rate limiting the Gateway's requests; asking again in {seconds} s")
}

pub(crate) fn rate_limit(
    status: u16,
    headers: &HeaderMap,
    body_start: &[u8],
    now: u64,
) -> Option<Duration> {
    if !matches!(status, 403 | 429) {
        return None;
    }
    let header = |name: &str| {
        headers
            .get(name)
            .map(|value| value.to_str().unwrap_or_default().trim().to_owned())
    };
    let retry_after = header("retry-after");
    let remaining_zero = header("x-ratelimit-remaining").as_deref() == Some("0");
    let words = || {
        let start = &body_start[..body_start.len().min(BODY_START)];
        let start = String::from_utf8_lossy(start).to_lowercase();
        start.contains("rate limit") || start.contains("abuse detection")
    };
    if !(status == 429 || retry_after.is_some() || remaining_zero || words()) {
        return None;
    }
    let length = if let Some(retry_after) = retry_after {
        retry_after
            .parse::<u64>()
            .map_or(DEFAULT, Duration::from_secs)
    } else if let Some(reset) = header("x-ratelimit-reset") {
        reset.parse::<u64>().map_or(DEFAULT, |reset| {
            Duration::from_secs(reset.saturating_sub(now))
        })
    } else {
        DEFAULT
    };
    Some(length.min(LONGEST))
}

#[cfg(test)]
#[path = "hold-tests.rs"]
mod tests;
