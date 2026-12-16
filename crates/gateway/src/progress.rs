//! The progress summary: whether the Gateway is busy, and a line of
//! text saying with what. `GET /admin/status` shows it as `progress`
//! and `GET /admin/progress` streams it.
//!
//! Things that run (loads, downloads, applies, the speech load, a llama.cpp
//! install) each hold a [`Task`]; the summary is the text of the task that
//! began last, and idle (`busy` false, `text` "") when none runs.
//!
//! The stream sends the summary at once, then one event each time it
//! changes, and a `: heartbeat` comment after each quiet spell of
//! [`gateway_platform::HEARTBEAT`]. It never ends by itself: only when the
//! Gateway stops. A
//! reader slower than the changes gets the newest summary, so its last event
//! always matches the Gateway's state.

pub(crate) mod queue;
mod routes;
pub(crate) mod status;

pub(crate) use self::queue::{Kind, Queue};
use futures_util::Stream;
use gateway_platform::{Summary, Task};
use std::convert::Infallible;
use std::time::Duration;
use tokio::sync::watch;

/// The Gateway's one progress summary and command queue; clones share both.
#[derive(Debug, Clone, Default)]
pub(crate) struct Progress {
    summary: gateway_platform::Progress,
    queue: Queue,
}

impl Progress {
    /// Idle: not busy, no text.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Underlying platform progress summary handle.
    pub(crate) const fn inner(&self) -> &gateway_platform::Progress {
        &self.summary
    }

    /// The summary now.
    pub(crate) fn snapshot(&self) -> Summary {
        self.summary.snapshot()
    }

    /// The command queue.
    pub(crate) fn queue(&self) -> &Queue {
        &self.queue
    }

    /// A receiver of the summary, for a reader off the runtime (the tray's
    /// status line, C-3.9).
    pub(crate) fn watch(&self) -> watch::Receiver<Summary> {
        self.summary.watch()
    }

    /// Starts something that runs, showing `text` until a task that begins
    /// later takes the place.
    pub(crate) fn begin(&self, text: impl Into<String>) -> Task {
        self.summary.begin(text)
    }

    /// The event stream of `GET /admin/progress`: the summary now, then
    /// each change, with a heartbeat after every quiet `heartbeat`, until
    /// `stopping` turns `true`.
    pub(crate) fn events(
        &self,
        stopping: watch::Receiver<bool>,
        heartbeat: Duration,
    ) -> impl Stream<Item = Result<String, Infallible>> + Send + 'static {
        self.summary.events(stopping, heartbeat)
    }
}
