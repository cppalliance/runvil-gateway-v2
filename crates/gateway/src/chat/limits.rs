//! The time limits of a relayed reply: the first word (S-8.5) and the
//! stall between pieces (S-8.6), with the keep-alive interval (S-8.1).
//!
//! A reply's [`Clock`] starts when the request is handled for its model.
//! The model server's headers, and then its first word, must come before
//! the first-word deadline; each progress event (S-8.3) whose `processed`
//! is larger than any before starts that limit again. In an event stream
//! the first word is the first whole event carrying `data:` that is not a
//! progress event (S-8.5, D-129): comments, blank lines and events of other
//! lines only (`event:`, `id:`, `retry:`) neither count nor restart the
//! clock, and an event still arriving is not one yet; in a plain reply it
//! is the first body bytes. Only once the first word has come does the
//! stall limit run (S-8.6, D-128): a gap between body bytes longer than it
//! ends the reply, a model server's comment counting as bytes. Before the
//! first word only the first-word limit runs, so a long prompt is never cut
//! by the stall limit. The Gateway's own comments never touch either clock.

use crate::chat::sse::data;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use axum::http::StatusCode;
use serde_json::Value;
use std::time::Duration;
use tokio::time::Instant;
/// The limits every relayed reply gets, from `[timeouts]` (S-2.22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// `keepalive_seconds` (S-8.1).
    pub(crate) keepalive: Duration,
    /// `first_token_seconds` (S-8.5); `None` for no limit.
    pub(crate) first_word: Option<Duration>,
    /// `stream_stall_seconds` (S-8.6).
    pub(crate) stall: Duration,
}

impl Limits {
    /// The limits from the settings' whole seconds; a first-word limit of
    /// 0 is none.
    pub(crate) fn from_seconds(keepalive: u64, first_token: u64, stall: u64) -> Self {
        Self {
            keepalive: Duration::from_secs(keepalive),
            first_word: (first_token > 0).then(|| Duration::from_secs(first_token)),
            stall: Duration::from_secs(stall),
        }
    }
}

/// Which limit ran out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Expired {
    /// The first word was late (S-8.5).
    FirstWord,
    /// The reply stalled (S-8.6).
    Stall,
}

/// The clocks of one reply.
#[derive(Debug, Clone)]
pub(super) struct Clock {
    limits: Limits,
    /// When the first word is due; `None` once it came, or with no limit.
    first_by: Option<Instant>,
    /// When the last body bytes came; `None` before any.
    last_piece: Option<Instant>,
    /// Whether the first word came.
    spoke: bool,
    /// The largest `processed` of the progress events so far.
    processed: Option<u64>,
}

impl Clock {
    /// A reply's clocks, started at `at`.
    pub(super) fn start(limits: Limits, at: Instant) -> Self {
        Self {
            limits,
            first_by: limits.first_word.and_then(|limit| at.checked_add(limit)),
            last_piece: None,
            spoke: false,
            processed: None,
        }
    }

    /// The keep-alive interval.
    pub(super) fn keepalive(&self) -> Duration {
        self.limits.keepalive
    }

    /// When the first word (or before it, the headers) is due, while that
    /// limit runs.
    pub(super) fn first_by(&self) -> Option<Instant> {
        self.first_by
    }

    /// Notes body bytes coming at `now`.
    pub(super) fn piece(&mut self, now: Instant) {
        self.last_piece = Some(now);
    }

    /// Notes the first word, come at `now`: the first-word limit stops, and
    /// the stall limit starts.
    pub(super) fn first_word(&mut self, now: Instant) {
        self.first_by = None;
        self.spoke = true;
        self.last_piece = Some(now);
    }

    /// Notes one whole event `event` of a stream, come at `now`: before the
    /// first word, a progress event whose `processed` is larger than any
    /// before starts the first-word limit again (S-8.3); an event without
    /// `data:` (a comment, blank lines, `event:` or `id:` lines alone) is
    /// nothing to it (S-8.5); any other event is the first word.
    pub(super) fn event(&mut self, event: &[u8], now: Instant) {
        if self.spoke {
            return;
        }
        let Some(data) = data(event) else {
            return;
        };
        match kind(&data) {
            Kind::Progress(Some(processed))
                if self.processed.is_none_or(|before| processed > before) =>
            {
                self.processed = Some(processed);
                self.first_by = self
                    .limits
                    .first_word
                    .and_then(|limit| now.checked_add(limit));
            }
            Kind::Progress(_) => {}
            Kind::Other => self.first_word(now),
        }
    }

    /// The next deadline and its limit, if any runs: before the first word
    /// only the first-word limit, after it only the stall limit.
    pub(super) fn next(&self) -> Option<(Instant, Expired)> {
        if !self.spoke {
            return self.first_by.map(|at| (at, Expired::FirstWord));
        }
        self.last_piece
            .and_then(|last| last.checked_add(self.limits.stall))
            .map(|at| (at, Expired::Stall))
    }

    /// The message and code of `expired` (S-8.7).
    pub(super) fn message(&self, expired: Expired) -> (String, &'static str) {
        match expired {
            Expired::FirstWord => (
                format!(
                    "no reply within {} s",
                    self.limits.first_word.unwrap_or_default().as_secs()
                ),
                "first_token_timeout",
            ),
            Expired::Stall => (
                format!("the reply stalled for {} s", self.limits.stall.as_secs()),
                "stream_stall_timeout",
            ),
        }
    }

    /// The 504 for headers that came too late (S-8.5).
    pub(super) fn late_headers(&self) -> ApiError {
        let (message, code) = self.message(Expired::FirstWord);
        ApiError::new(
            StatusCode::GATEWAY_TIMEOUT,
            ErrorType::Server,
            code,
            message,
        )
    }
}

/// Waits until `at`; for ever when `None`.
pub(super) async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// What an event is to the first-word clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A progress event (S-8.3), with its `prompt_progress.processed` if it
    /// has one.
    Progress(Option<u64>),
    /// Anything else.
    Other,
}

/// What the event whose data is `data` is. A progress event (S-8.3) has a
/// `prompt_progress` object, no `usage` (or `null`), and no choice with a
/// non-null `finish_reason`, a non-empty `content`, `reasoning_content` or
/// `text`, or a non-empty `tool_calls` list.
fn kind(data: &str) -> Kind {
    let Ok(Value::Object(event)) = serde_json::from_str::<Value>(data) else {
        return Kind::Other;
    };
    let Some(progress) = event
        .get("prompt_progress")
        .filter(|value| value.is_object())
    else {
        return Kind::Other;
    };
    if event.get("usage").is_some_and(|usage| !usage.is_null()) {
        return Kind::Other;
    }
    let says_something = |part: &Value| {
        part.get("finish_reason")
            .is_some_and(|reason| !reason.is_null())
            || ["content", "reasoning_content", "text"].iter().any(|key| {
                part.get(key)
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.is_empty())
            })
            || part
                .get("tool_calls")
                .and_then(Value::as_array)
                .is_some_and(|calls| !calls.is_empty())
    };
    let choices = event.get("choices").and_then(Value::as_array);
    let answers = choices.is_some_and(|choices| {
        choices.iter().any(|choice| {
            says_something(choice)
                || choice.get("delta").is_some_and(says_something)
                || choice.get("message").is_some_and(says_something)
        })
    });
    if answers {
        Kind::Other
    } else {
        Kind::Progress(progress.get("processed").and_then(Value::as_u64))
    }
}

#[cfg(test)]
#[path = "limits-tests.rs"]
mod tests;
