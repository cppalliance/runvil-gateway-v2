//! The progress summary (C-7.4): whether the Gateway is busy, and a line of
//! text saying with what. `GET /admin/status` shows it as `progress` (C-7.2)
//! and `GET /admin/progress` streams it.
//!
//! Things that run (loads, downloads, applies, the speech load, a llama.cpp
//! install) each hold a [`Task`]; the summary is the text of the task that
//! began last, and idle (`busy` false, `text` "") when none runs (S-10.23).
//!
//! The stream sends the summary at once, then one event each time it
//! changes, and a `: heartbeat` comment after each quiet spell of
//! [`HEARTBEAT`]. It never ends by itself: only when the Gateway stops. A
//! reader slower than the changes gets the newest summary, so its last event
//! always matches the Gateway's state.

pub(crate) mod queue;
mod routes;
mod status;

pub(crate) use self::queue::Kind;
pub(crate) use self::queue::Queue;
use crate::startup::stop::Stop;
use futures_util::Stream;
use schemars::JsonSchema;
use serde::Serialize;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;
/// The quiet spell after which the stream sends a heartbeat comment (C-7.4).
pub(crate) const HEARTBEAT: Duration = Duration::from_secs(15);

/// The comment block that keeps a quiet stream open (C-7.4).
const HEARTBEAT_BLOCK: &str = ": heartbeat\n\n";

/// The summary: exactly the contract's two fields (C-7.4).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "ProgressSummary")]
pub(crate) struct Summary {
    /// Whether something is running.
    pub(crate) busy: bool,
    /// What, in words for people; never a key or a path.
    pub(crate) text: String,
}

impl Summary {
    /// The summary as one event block: `data: <json>` and a blank line.
    fn event(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_default();
        format!("data: {json}\n\n")
    }
}

/// What is running now, oldest first: each task's id and its own text.
#[derive(Debug, Default)]
struct Running {
    next_id: u64,
    entries: Vec<(u64, String)>,
}

impl Running {
    /// The summary these show: the text of the one that started last
    /// (S-10.23), idle when none runs.
    fn summary(&self) -> Summary {
        self.entries
            .last()
            .map_or_else(Summary::default, |(_, text)| Summary {
                busy: true,
                text: text.clone(),
            })
    }
}

/// The Gateway's one progress summary; clones share it. Things that run
/// (a load, a download, an apply, the speech load) each hold a [`Task`]
/// from [`Progress::begin`]; the summary is the text of the task that began
/// last, and when the last ends it is idle (S-10.23). A task ends only its
/// own entry, and ends it when dropped, so nothing can leave the summary
/// busy.
#[derive(Debug, Clone)]
pub(crate) struct Progress {
    summary: Arc<watch::Sender<Summary>>,
    running: Arc<Mutex<Running>>,
    queue: Queue,
}

impl Default for Progress {
    fn default() -> Self {
        Self::new()
    }
}

/// One running thing's entry in the [`Progress`] summary; dropping it ends
/// the entry.
#[derive(Debug)]
#[must_use = "dropping a task ends its progress text"]
pub(crate) struct Task {
    voice: Voice,
}

/// A task's way to change its own text, for work on threads that may
/// outlive it. It never keeps the entry alive: once the task has ended, it
/// says nothing, and it can never change another task's text (ids are not
/// reused).
#[derive(Debug, Clone)]
pub(crate) struct Voice {
    progress: Progress,
    id: u64,
}

impl Voice {
    /// Changes the task's own text; the summary shows it only while no
    /// task that began later is running.
    pub(crate) fn say(&self, text: impl Into<String>) {
        let text = text.into();
        self.progress.change(|running| {
            if let Some((_, own)) = running.entries.iter_mut().find(|(id, _)| *id == self.id) {
                *own = text;
            }
        });
    }
}

impl Task {
    /// Changes this task's own text.
    pub(crate) fn say(&self, text: impl Into<String>) {
        self.voice.say(text);
    }

    /// A [`Voice`] for this task, which does not keep it alive.
    pub(crate) fn voice(&self) -> Voice {
        self.voice.clone()
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        let id = self.voice.id;
        self.voice
            .progress
            .change(|running| running.entries.retain(|(entry, _)| *entry != id));
    }
}

impl Progress {
    /// Idle: not busy, no text.
    pub(crate) fn new() -> Self {
        Self {
            summary: Arc::new(watch::Sender::new(Summary::default())),
            running: Arc::default(),
            queue: Queue::default(),
        }
    }

    /// The summary now.
    pub(crate) fn snapshot(&self) -> Summary {
        self.summary.borrow().clone()
    }

    /// The command queue (S-18.36).
    pub(crate) fn queue(&self) -> &Queue {
        &self.queue
    }

    /// A receiver of the summary, for a reader off the runtime (the tray's
    /// status line, C-3.9).
    pub(crate) fn watch(&self) -> watch::Receiver<Summary> {
        self.summary.subscribe()
    }

    /// Starts something that runs, showing `text` until a task that begins
    /// later takes the place (S-10.23).
    pub(crate) fn begin(&self, text: impl Into<String>) -> Task {
        let text = text.into();
        let mut id = 0;
        self.change(|running| {
            id = running.next_id;
            running.next_id += 1;
            running.entries.push((id, text));
        });
        Task {
            voice: Voice {
                progress: self.clone(),
                id,
            },
        }
    }

    /// Changes what runs and tells readers when the summary differs.
    fn change(&self, edit: impl FnOnce(&mut Running)) {
        let mut running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        edit(&mut running);
        let summary = running.summary();
        self.summary.send_if_modified(|current| {
            if *current == summary {
                false
            } else {
                *current = summary;
                true
            }
        });
    }

    /// The event stream of `GET /admin/progress`: the summary now, then
    /// each change, with a heartbeat after every quiet `heartbeat`, until
    /// `stop` is asked for.
    pub(crate) fn events(
        &self,
        stop: &Stop,
        heartbeat: Duration,
    ) -> impl Stream<Item = Result<String, Infallible>> + Send + 'static {
        let state = Events {
            summary: self.summary.subscribe(),
            stopping: stop.watch(),
            heartbeat,
            first: true,
        };
        futures_util::stream::unfold(state, |mut state| async move {
            let block = state.next().await?;
            Some((Ok(block), state))
        })
    }
}

/// Where one reader's stream is.
struct Events {
    summary: watch::Receiver<Summary>,
    stopping: watch::Receiver<bool>,
    heartbeat: Duration,
    first: bool,
}

impl Events {
    /// The next block to send, or `None` when the stream ends.
    async fn next(&mut self) -> Option<String> {
        if self.first {
            self.first = false;
            return Some(self.summary.borrow_and_update().event());
        }
        tokio::select! {
            biased;
            _ = self.stopping.wait_for(|stopping| *stopping) => None,
            changed = self.summary.changed() => match changed {
                Ok(()) => Some(self.summary.borrow_and_update().event()),
                Err(_) => None,
            },
            () = tokio::time::sleep(self.heartbeat) => Some(HEARTBEAT_BLOCK.to_owned()),
        }
    }
}

#[cfg(test)]
#[path = "progress-tests.rs"]
mod tests;
