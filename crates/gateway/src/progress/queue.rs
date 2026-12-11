//! The command queue (S-18.36, C-7.2, C-8.5): the jobs from the download
//! routes, a running apply and the start-up speech load, each holding a
//! [`Slot`] from [`Queue::add`] for as long as it runs. Jobs run side by
//! side, so the queue is a list, not a line: `active` is the running
//! command that started last, `pending` is every other running or waiting
//! command, oldest first. Dropping the slot takes the command off.
//!
//! Cancelling is not done here: [`Queue::at`] says which command a place
//! names and what it is, and the cancel routes (`routes`)
//! ask the owner of that kind of command to cancel it.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::Ordering;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;
/// What a command is, which says how it is cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Download job `id` (S-18.17).
    Download(u64),
    /// An apply (S-2.9).
    Apply,
    /// The start-up speech load, which cannot be cancelled (decision on
    /// SPEC-QUESTIONS.md row 89).
    SpeechLoad,
}

/// Which command a cancel names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// `active`.
    Active,
    /// `pending[n]`.
    Pending(usize),
}

/// Where a command stands between asking for a cancel and passing the point
/// of no return: one decision, made once by whichever comes first, so a
/// cancel's answer is always true to what happened.
#[derive(Debug, Default)]
pub(crate) struct Flag(AtomicU8);

/// Neither a cancel nor the point of no return has come.
const OPEN: u8 = 0;
/// The command passed the point of no return.
const COMMITTED: u8 = 1;
/// A cancel came first.
const CANCELLED: u8 = 2;

impl Flag {
    /// The command reaches the point of no return: whether it may go on
    /// (false when a cancel came first).
    pub(crate) fn commit(&self) -> bool {
        match (self.0).compare_exchange(OPEN, COMMITTED, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => true,
            Err(state) => state == COMMITTED,
        }
    }

    /// A cancel: whether it stopped the command (false when the command
    /// is past the point of no return or was already cancelled).
    pub(crate) fn cancel(&self) -> bool {
        (self.0)
            .compare_exchange(OPEN, CANCELLED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

/// A command found at a [`Place`].
#[derive(Debug, Clone)]
pub(crate) struct Found {
    /// What it is.
    pub(crate) kind: Kind,
    /// Its cancel decision.
    pub(crate) flag: Arc<Flag>,
}

/// `queue` in `GET /admin/status`: names and times in seconds since 1970.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    /// The running command that started last: its name and start.
    pub(crate) active: Option<(String, u64)>,
    /// Every other running or waiting command, oldest first: name and
    /// when it was queued or started.
    pub(crate) pending: Vec<(String, u64)>,
}

/// One command.
#[derive(Debug)]
struct Entry {
    id: u64,
    name: String,
    kind: Kind,
    running: bool,
    at: u64,
    flag: Arc<Flag>,
}

/// What the queue holds, oldest first.
#[derive(Debug, Default)]
struct Inner {
    next_id: u64,
    entries: Vec<Entry>,
}

/// The queue; clones share it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Queue {
    inner: Arc<Mutex<Inner>>,
}

/// A command's place in the queue; dropping it takes the command off.
#[derive(Debug)]
#[must_use = "dropping a slot takes the command off the queue"]
pub(crate) struct Slot {
    queue: Queue,
    id: u64,
    flag: Arc<Flag>,
}

/// Seconds since 1970.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Queue {
    /// The entries, locked.
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a command named `name` (the progress text's name, S-18.35),
    /// `running` now or waiting for its turn.
    pub(crate) fn add(&self, name: impl Into<String>, kind: Kind, running: bool) -> Slot {
        let flag = Arc::new(Flag::default());
        let mut inner = self.lock();
        let id = inner.next_id;
        inner.next_id += 1;
        inner.entries.push(Entry {
            id,
            name: name.into(),
            kind,
            running,
            at: now(),
            flag: Arc::clone(&flag),
        });
        Slot {
            queue: self.clone(),
            id,
            flag,
        }
    }

    /// The queue now.
    pub(crate) fn listing(&self) -> Listing {
        let inner = self.lock();
        let active = inner.entries.iter().rposition(|entry| entry.running);
        let mut listing = Listing::default();
        for (index, entry) in inner.entries.iter().enumerate() {
            if Some(index) == active {
                listing.active = Some((entry.name.clone(), entry.at));
            } else {
                listing.pending.push((entry.name.clone(), entry.at));
            }
        }
        listing
    }

    /// The command at `place` in the queue as it stands now.
    pub(crate) fn at(&self, place: Place) -> Option<Found> {
        let inner = self.lock();
        let active = inner.entries.iter().rposition(|entry| entry.running);
        let entry = match place {
            Place::Active => inner.entries.get(active?),
            Place::Pending(n) => inner
                .entries
                .iter()
                .enumerate()
                .filter(|(index, _)| Some(*index) != active)
                .nth(n)
                .map(|(_, entry)| entry),
        }?;
        Some(Found {
            kind: entry.kind,
            flag: Arc::clone(&entry.flag),
        })
    }
}

impl Slot {
    /// The command, which was waiting, starts now: it goes to the end, as
    /// the command that started last.
    pub(crate) fn start(&self) {
        let mut inner = self.queue.lock();
        if let Some(index) = inner.entries.iter().position(|entry| entry.id == self.id) {
            let mut entry = inner.entries.remove(index);
            entry.running = true;
            entry.at = now();
            inner.entries.push(entry);
        }
    }

    /// The command reaches the point of no return: whether it may go on,
    /// false when a cancel came first.
    pub(crate) fn commit(&self) -> bool {
        self.flag.commit()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.queue
            .lock()
            .entries
            .retain(|entry| entry.id != self.id);
    }
}

#[cfg(test)]
#[path = "queue-tests.rs"]
mod tests;
