//! The local models' states (S-10.1) and what `GET /v1/models` lists
//! (S-9.1, S-9.2, S-9.5, C-5.1, C-5.2).
//!
//! Every `[[local_model]]` entry starts `unloaded`. A start-up load moves
//! its model through `downloading` (Hugging Face models, S-18) and
//! `loading` to `ready`, or to `failed` with the reason; a ready model whose
//! model server dies is `failed` too (S-1.18). Only `ready` models with a
//! known context are listed, by their public names, in the library's order,
//! one entry per `id`, with their entries' own fields and what their files
//! said (`fields`, `list`). Clones share the states.

pub(crate) mod list;
mod routes;

pub(crate) use self::list::Fields;
pub(crate) use self::list::FileFacts;
pub(crate) use self::list::ModelKind;
use crate::llama::server::Server;
use crate::llama::template_check::Template;
use crate::llama::template_check::Thinking;
use crate::llama::words::Cell;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use tokio::sync::watch;
/// The error of a ready model whose model server died (S-1.18).
pub(crate) const DIED: &str = "llama-server exited unexpectedly; the next request starts it again";

/// S-17.7's notice that a load read its public model without a token
/// Hugging Face refused.
pub(crate) const READ_WITHOUT_TOKEN: &str = "Hugging Face rejected the saved token (it may be expired or revoked), so this public model was read without it. Update or clear the token in Settings to keep access to gated and private models.";

/// A local model's state (S-10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// Not loaded.
    Unloaded,
    /// Its files are being fetched (S-18).
    Downloading,
    /// Its model server is starting.
    Loading,
    /// Its model server answered its health check (S-1.10).
    Ready,
    /// Its last load failed, or its model server died while ready.
    Failed,
}

impl State {
    /// Its name (S-10.1).
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Unloaded => "unloaded",
            Self::Downloading => "downloading",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

/// What a ready model's list entry needs, read when it loaded.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Listing {
    /// The context its model server runs with; `None` when not known, and
    /// then it is not listed (C-5.2).
    pub(crate) context: Option<u32>,
    /// `thinking` (S-6.21).
    pub(crate) thinking: Thinking,
    /// For a model found on disk without a `[[local_model]]` entry: its
    /// own context limit, when below the 32,768 tokens Workshop's chat
    /// needs (S-11.4, C-5.3), for its load report's note (S-12.37).
    pub(crate) own_limit: Option<u32>,
    /// Its own fields from its entry (S-9.2).
    pub(crate) fields: Fields,
    /// What its load read of its file (S-9.2, S-9.16).
    pub(crate) file: FileFacts,
}

/// How requests reach a ready model's server (S-1.7, S-4.2), and what its
/// chat template understands (S-6.14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Upstream {
    /// Its port on `127.0.0.1`.
    pub(crate) port: u16,
    /// Its key (`LLAMA_API_KEY`); never logged.
    pub(crate) key: String,
    /// What its reported chat template understands; `None` when it
    /// reported none.
    pub(crate) template: Option<Template>,
    /// Its control words (S-5.23), built on its first chat.
    pub(crate) words: Cell,
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent mark of the model's load"
)]
pub(in crate::llama::models) struct Entry {
    name: String,
    state: State,
    error: Option<String>,
    listing: Option<Listing>,
    server: Option<Arc<Server>>,
    upstream: Option<Upstream>,
    download: Option<(u64, u64)>,
    /// Whether the start-up profile has yet to load it (S-1.2).
    waiting: bool,
    /// Whether an unload asked its load to stop (S-10.9).
    cancel: bool,
    /// Whether its last cancelled load stopped a model server (S-10.8).
    cancel_stopped: bool,
    /// Its requests in progress (S-10.10).
    in_progress: usize,
    /// When it was last used (S-10.10).
    last_used: Instant,
    /// Its load's `bytes_loaded` and `bytes_total` (S-10.22).
    bytes: (u64, u64),
    /// When its load's download first told its progress (S-18.16).
    fetching_since: Option<Instant>,
    /// How many times its model server was started again after dying
    /// (S-1.17).
    restarts: u32,
    /// Whether the start-up profile began its latest load (S-10.3).
    started_up: bool,
    /// Whether a request began its latest load (S-10.16).
    requested: bool,
    /// Whether the request that started its load went away (S-1.19).
    abandoned: bool,
    /// Why it runs on the processor, kept until unloaded (S-13.39).
    cpu_fallback: Option<crate::llama::fallback::Reason>,
    /// How its model server was last started (S-10.7).
    launched: Option<Launched>,
    /// Removed by an apply, waiting to be unloaded (S-10.27): not found.
    removed: bool,
    /// Whether its load read without a refused token (S-17.7).
    read_without_token: bool,
    /// What load route calls left behind (S-10.6).
    remembered: Kept,
    /// For the default embedding helper (S-15.37): its fixed `--n-gpu-layers`.
    helper: Option<i64>,
    /// A helper an apply replaced and that is still going (with `removed`).
    replaced: bool,
}

impl Entry {
    /// `name`, `unloaded`, never used.
    fn new(name: String) -> Self {
        Self {
            name,
            state: State::Unloaded,
            error: None,
            listing: None,
            server: None,
            upstream: None,
            download: None,
            waiting: false,
            cancel: false,
            cancel_stopped: false,
            in_progress: 0,
            last_used: Instant::now(),
            bytes: (0, 0),
            fetching_since: None,
            restarts: 0,
            started_up: true,
            requested: false,
            abandoned: false,
            cpu_fallback: None,
            launched: None,
            removed: false,
            read_without_token: false,
            remembered: Kept::default(),
            helper: None,
            replaced: false,
        }
    }
}

#[derive(Debug)]
struct Shared {
    entries: Mutex<Vec<Entry>>,
    /// Counts every change of the entries, so a waiter can wake (S-10.4).
    changes: watch::Sender<u64>,
    /// The Gateway's start time in Unix seconds (`created`, S-9.2).
    created: u64,
    /// Set by the stop sequence: no more loads.
    stopping: AtomicBool,
    /// The model server starts under way, for the stop sequence.
    starts: self::Starts,
    /// Whether the list's size warning was written (once per start, S-9.5).
    warned: AtomicBool,
}

/// The local models' states; clones share them.
#[derive(Debug, Clone)]
pub(crate) struct Models(Arc<Shared>);

impl Models {
    /// The models `names` (the `[[local_model]]` entries, in order; a
    /// repeated name counts once), all `unloaded`; `created` is the
    /// Gateway's start time in Unix seconds.
    pub(crate) fn new(names: impl IntoIterator<Item = String>, created: u64) -> Self {
        let mut entries: Vec<Entry> = Vec::new();
        for name in names {
            if !entries.iter().any(|entry| entry.name == name) {
                entries.push(Entry::new(name));
            }
        }
        Self(Arc::new(Shared {
            entries: Mutex::new(entries),
            changes: watch::Sender::new(0),
            created,
            stopping: AtomicBool::new(false),
            starts: self::Starts::default(),
            warned: AtomicBool::new(false),
        }))
    }

    /// Runs `change` on `name`'s entry, adding it first if it is missing,
    /// and wakes the waiters; what `change` gives.
    fn change<T: Default>(&self, name: &str, change: impl FnOnce(&mut Entry) -> T) -> T {
        let changed = {
            let mut entries = self
                .0
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !entries.iter().any(|entry| entry.name == name) {
                entries.push(Entry::new(name.to_owned()));
            }
            entries
                .iter_mut()
                .find(|entry| entry.name == name)
                .map(change)
        };
        self.woken();
        changed.unwrap_or_default()
    }

    /// Wakes whoever waits for a change of the states.
    fn woken(&self) {
        self.0
            .changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    /// Moves `name` to `state`, clearing its error, listing, server, address,
    /// download progress and wait for its start-up turn.
    fn set(&self, name: &str, state: State) {
        self.change(name, |entry| {
            entry.state = state;
            entry.error = None;
            entry.listing = None;
            entry.server = None;
            entry.upstream = None;
            entry.download = None;
            entry.waiting = false;
        });
    }

    /// The start-up profile will load the known models among `names`, in
    /// turn (S-1.2): until a model's turn has begun, it is `unloaded`
    /// waiting for it.
    pub(crate) fn waiting_for_start_up(&self, names: &[String]) {
        let mut entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for entry in entries.iter_mut() {
            if entry.state == State::Unloaded && names.contains(&entry.name) {
                entry.waiting = true;
            }
        }
        drop(entries);
        self.woken();
    }

    /// The start-up profile does not load `name` after all.
    pub(crate) fn not_waiting(&self, name: &str) {
        self.change(name, |entry| entry.waiting = false);
    }

    /// `done` of `total` bytes of `name`'s files are on the computer while
    /// it downloads (S-18.34).
    pub(crate) fn download_progress(&self, name: &str, done: u64, total: u64) {
        self.change(name, |entry| {
            if entry.state == State::Downloading {
                // Each load's download starts with no progress told.
                if entry.download.is_none() {
                    entry.fetching_since = Some(Instant::now());
                }
                entry.download = Some((done, total));
            }
        });
    }

    /// The model named exactly `name` (letter case counts), if the Gateway
    /// knows it.
    pub(crate) fn find(&self, name: &str) -> Option<Found> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .find(|entry| entry.name == name && !entry.removed)
            .map(|entry| Found {
                state: entry.state,
                upstream: entry.upstream.clone(),
                download: entry.download,
                waiting: entry.waiting,
                started_up: entry.started_up,
                parallel_tool_calls: entry
                    .listing
                    .as_ref()
                    .and_then(|listing| listing.fields.parallel_tool_calls),
            })
    }

    /// The names of every model the Gateway knows, in order.
    pub(crate) fn names(&self) -> Vec<String> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .filter(|entry| !entry.removed)
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// The names of the models whose model server is running and ready.
    pub(crate) fn running(&self) -> Vec<String> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .filter(|entry| {
                entry.state == State::Ready && entry.upstream.is_some() && !entry.removed
            })
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// `name`'s model server is starting.
    pub(crate) fn loading(&self, name: &str) {
        self.set(name, State::Loading);
    }

    /// `name`'s model server process `server` has started, so the stop
    /// sequence reaches it, ready or not.
    pub(crate) fn started(&self, name: &str, server: &Arc<Server>) {
        self.change(name, |entry| entry.server = Some(Arc::clone(server)));
    }

    /// `name` is ready, listed with `listing` and reached through
    /// `upstream`, with all its bytes loaded (S-10.22); unless an unload has
    /// cancelled its load (S-10.9): then nothing changes and it says so.
    pub(crate) fn ready(&self, name: &str, listing: Listing, upstream: Upstream) -> bool {
        self.change(name, |entry| {
            if entry.cancel {
                return false;
            }
            entry.state = State::Ready;
            entry.error = None;
            entry.listing = Some(listing);
            entry.upstream = Some(upstream);
            entry.download = None;
            entry.waiting = false;
            entry.bytes.0 = entry.bytes.1;
            entry.last_used = Instant::now();
            true
        })
    }

    /// `name`'s load failed with `error`.
    pub(crate) fn failed(&self, name: &str, error: &str) {
        self.set(name, State::Failed);
        self.change(name, |entry| entry.error = Some(error.to_owned()));
    }

    /// `name`'s model server `server` died while ready (S-1.18); nothing
    /// changes when `name` has moved on to another server. Whether it
    /// changed.
    pub(crate) fn died(&self, name: &str, server: &Arc<Server>) -> bool {
        self.change(name, |entry| {
            let current = entry
                .server
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, server));
            if current {
                entry.state = State::Failed;
                entry.error = Some(DIED.to_owned());
                entry.listing = None;
                entry.server = None;
                entry.upstream = None;
            }
            current
        })
    }

    /// Whether `name`'s model server died while ready and has not been
    /// started again (S-1.18).
    pub(crate) fn has_died(&self, name: &str) -> bool {
        self.state(name)
            .is_some_and(|(state, error)| state == State::Failed && error.as_deref() == Some(DIED))
    }

    /// The model server of the ready model `name` when it has exited
    /// without being stopped and that is not yet noticed (S-1.17).
    pub(crate) fn unnoticed_exit(&self, name: &str) -> Option<Arc<Server>> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let entry = entries.iter().find(|entry| entry.name == name)?;
        let server = entry
            .server
            .as_ref()
            .filter(|_| entry.state == State::Ready)?;
        (server.exited().is_some() && !server.was_stopped()).then(|| Arc::clone(server))
    }

    /// How many times `name`'s model server was started again after dying
    /// (S-1.17); shown once `/admin/status` has `local_models` (S-10.25).
    #[cfg(test)]
    pub(crate) fn restarts(&self, name: &str) -> u32 {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .find(|entry| entry.name == name)
            .map_or(0, |entry| entry.restarts)
    }

    /// `name`'s state and error.
    pub(crate) fn state(&self, name: &str) -> Option<(State, Option<String>)> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| (entry.state, entry.error.clone()))
    }

    /// The names of the models `downloading` or `loading`, for
    /// `loading_models` (S-10.24).
    pub(crate) fn loading_names(&self) -> Vec<String> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .filter(|entry| matches!(entry.state, State::Downloading | State::Loading))
            .map(|entry| entry.name.clone())
            .collect()
    }
}

/// What began a load (S-10.3, S-10.16): the start-up profile, a load route
/// (`POST /admin/load-model`, `POST /models/load`) or a request that names
/// the model, a restart of a dead model server included (S-1.17). In
/// memory only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Starter {
    /// The start-up profile.
    StartUp,
    /// A load route.
    Route,
    /// A request.
    Request,
}

/// A known model as a request finds it (S-10.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// Its state.
    pub(crate) state: State,
    /// How to reach it, when it is ready.
    pub(crate) upstream: Option<Upstream>,
    /// While it downloads: the bytes done and the total, once known.
    pub(crate) download: Option<(u64, u64)>,
    /// Whether it is `unloaded` waiting for its turn in the start-up
    /// profile's load (S-1.2).
    pub(crate) waiting: bool,
    /// Its entry's own `parallel_tool_calls`, as listed now (S-5.13,
    /// S-9.2); `None` when it sets none or is not listed.
    pub(crate) parallel_tool_calls: Option<bool>,
    /// Whether the start-up profile began its latest load (S-10.3); a
    /// request never joins or starts one of those. In memory only.
    pub(crate) started_up: bool,
}

impl Models {
    /// The kind of the local model `name` as listed while it is ready (its
    /// file read at the load, S-9.16); `None` when it was never listed.
    pub(crate) fn listed_kind(&self, name: &str) -> Option<ModelKind> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .find(|entry| entry.name == name && !entry.removed)
            .and_then(|entry| entry.listing.as_ref().map(|listing| listing.fields.kind))
    }
}

impl Models {
    /// Marks `name` as the helper, which runs with `layers` as its fixed
    /// `--n-gpu-layers` (S-15.37). The first mark stays.
    #[cfg(test)]
    pub(crate) fn mark_helper(&self, name: &str, layers: i64) {
        self.change(name, |entry| {
            if entry.helper.is_none() {
                entry.helper = Some(layers);
            }
        });
    }

    /// `name` is no longer the helper: its mark is gone and, like a removed
    /// entry (S-10.27), no new request finds it while those in progress go
    /// on (S-15.37, S-10.13).
    pub(crate) fn drop_helper(&self, name: &str) {
        self.change(name, |entry| {
            entry.helper = None;
            entry.replaced = true;
            entry.removed = true;
            entry.remembered = self::Kept::default();
        });
    }

    /// Whether `name` is a helper an apply replaced that is still going.
    pub(crate) fn is_replaced(&self, name: &str) -> bool {
        self.read(|entries| {
            entries
                .iter()
                .any(|entry| entry.name == name && entry.replaced && entry.removed)
        })
    }

    /// `name` stays in the list as an ordinary model: a configured entry
    /// of its name took the helper's place (S-15.37).
    pub(crate) fn unmark_helper(&self, name: &str) {
        self.change(name, |entry| entry.helper = None);
    }

    /// `name`'s fixed layers when it is the helper.
    pub(crate) fn helper_layers(&self, name: &str) -> Option<i64> {
        self.read(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == name)
                .and_then(|entry| entry.helper)
        })
    }

    /// The helper's name, when one was added.
    pub(crate) fn helper_name(&self) -> Option<String> {
        self.read(|entries| {
            entries
                .iter()
                .find(|entry| entry.helper.is_some())
                .map(|entry| entry.name.clone())
        })
    }

    /// Adds the helper `name` once: the name of the helper there is, else
    /// `name` marked with `layers`. One step under the lock, so requests
    /// arriving together all get the same helper (S-15.37).
    pub(crate) fn add_helper_once(&self, name: &str, layers: i64) -> String {
        let mut entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = entries.iter().find(|entry| entry.helper.is_some()) {
            return entry.name.clone();
        }
        if entries
            .iter()
            .any(|entry| entry.name == name && entry.replaced && entry.removed)
        {
            // The helper of that name was just replaced and is still going.
            return name.to_owned();
        }
        if !entries.iter().any(|entry| entry.name == name) {
            entries.push(self::Entry::new(name.to_owned()));
        }
        let named = entries
            .iter_mut()
            .find(|entry| entry.name == name)
            .map_or_else(String::new, |entry| {
                entry.helper = Some(layers);
                entry.name.clone()
            });
        drop(entries);
        self.woken();
        named
    }
}

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;
/// What saving a ready model's conversations needs of it (S-10.18).
#[derive(Debug, Clone)]
pub(crate) struct SaveFacts {
    /// Its model server's port on `127.0.0.1`.
    pub(crate) port: u16,
    /// Its model server's key.
    pub(crate) key: String,
    /// The context its model server reports.
    pub(crate) context: Option<u32>,
    /// Its command line after the fixed start, the port left out.
    pub(crate) args: Vec<OsString>,
    /// The model file it was started from.
    pub(crate) file: PathBuf,
    /// The model server program.
    pub(crate) program: PathBuf,
}

/// Whether `entry` is due for idle unload: `ready`, no request in
/// progress, unused for at least `idle`, and not spared by
/// `requested_only` (S-10.14, S-10.16).
fn due(entry: &Entry, idle: Duration, requested_only: bool) -> bool {
    !idle.is_zero()
        && entry.state == State::Ready
        && entry.in_progress == 0
        && entry.last_used.elapsed() >= idle
        && (!requested_only || entry.requested)
}

impl Models {
    /// Whether a request began `name`'s latest load (S-10.16), for tests.
    #[cfg(test)]
    pub(crate) fn was_requested(&self, name: &str) -> bool {
        self.read(|entries| entries.iter().any(|e| e.name == name && e.requested))
    }

    /// The models due for idle unload, in the states' order; none while
    /// `idle` is 0 (idle unload does not apply).
    pub(crate) fn idle_models(&self, idle: Duration, requested_only: bool) -> Vec<String> {
        self.read(|entries| {
            entries
                .iter()
                .filter(|entry| due(entry, idle, requested_only))
                .map(|entry| entry.name.clone())
                .collect()
        })
    }

    /// Whether `name` is due for idle unload now (see [`Models::idle_models`]).
    pub(crate) fn is_due(&self, name: &str, idle: Duration, requested_only: bool) -> bool {
        self.read(|entries| {
            entries
                .iter()
                .any(|entry| entry.name == name && due(entry, idle, requested_only))
        })
    }

    /// An ordinary unload of `name` (S-10.8, without `force`) made only
    /// while it is still due, in one step: what the unload found and the
    /// seconds it was idle, or `None` when it is not due (S-10.18's checks
    /// after saving).
    pub(crate) fn unload_if_due(
        &self,
        name: &str,
        idle: Duration,
        requested_only: bool,
    ) -> Option<(Unload, u64)> {
        let unloaded = {
            let mut entries = self
                .0
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let entry = entries.iter_mut().find(|entry| entry.name == name)?;
            if !due(entry, idle, requested_only) {
                return None;
            }
            let seconds = entry.last_used.elapsed().as_secs();
            (unload_entry(entry, false, false), seconds)
        };
        self.woken();
        Some(unloaded)
    }

    /// Whether `name` is `ready`, answering no request and unused since
    /// `since`.
    pub(crate) fn quiet_since(&self, name: &str, since: Instant) -> bool {
        self.read(|entries| {
            entries.iter().any(|entry| {
                entry.name == name
                    && entry.state == State::Ready
                    && entry.in_progress == 0
                    && entry.last_used <= since
            })
        })
    }

    /// What saving `name`'s conversations needs, when it is `ready` and
    /// was started by a load.
    pub(crate) fn save_facts(&self, name: &str) -> Option<SaveFacts> {
        self.read(|entries| {
            let entry = entries
                .iter()
                .find(|entry| entry.name == name && entry.state == State::Ready)?;
            let upstream = entry.upstream.as_ref()?;
            let (file, program, options) = entry.launched.as_ref()?.run();
            Some(SaveFacts {
                port: upstream.port,
                key: upstream.key.clone(),
                context: entry.listing.as_ref().and_then(|listing| listing.context),
                args: options.args.clone(),
                file: file.to_path_buf(),
                program: program.to_path_buf(),
            })
        })
    }

    /// `name` unused for `by` longer, for tests of idle unload.
    #[cfg(test)]
    pub(crate) fn age(&self, name: &str, by: Duration) {
        self.change(name, |entry| {
            entry.last_used = Instant::now().checked_sub(by).unwrap_or(entry.last_used);
        });
    }
}

use crate::llama::options::Inputs;
use crate::llama::options::LoadOptions;
use crate::settings::LocalModel;
use std::path::Path;
/// How a running model's model server was started.
#[derive(Debug, Clone)]
pub(crate) struct Launched {
    /// The settings in effect it was started with.
    model: LocalModel,
    /// What its options were worked out from, besides them.
    inputs: Inputs,
    /// Its options and environment.
    options: LoadOptions,
    /// The model file it was started with, and the model server program
    /// (S-10.18's fingerprint).
    files: (PathBuf, PathBuf),
}

impl Launched {
    /// A start of `model` whose `options` came from `inputs`, from the
    /// model file and by the model server program `files` name.
    pub(crate) fn new(
        model: &LocalModel,
        inputs: Inputs,
        options: LoadOptions,
        (file, program): (&Path, &Path),
    ) -> Self {
        Self {
            model: model.clone(),
            inputs,
            options,
            files: (file.to_path_buf(), program.to_path_buf()),
        }
    }

    /// Its model file, program and command line, for saving its
    /// conversations (S-10.18).
    pub(crate) fn run(&self) -> (&Path, &Path, &LoadOptions) {
        (&self.files.0, &self.files.1, &self.options)
    }

    /// Its request slots: its `parallel`, else 1 (S-21.21, S-8.16).
    pub(crate) fn slots(&self) -> u32 {
        self.model.parallel.unwrap_or(1).max(1)
    }

    /// Whether a load of `now` would start the model server otherwise:
    /// another file, command line or environment (S-11.3).
    fn differs(&self, now: &LocalModel) -> bool {
        now.source != self.model.source || !self.inputs.options(now).same_start(&self.options)
    }
}

impl Models {
    /// Makes `name`, an entry an apply has (added or kept), known:
    /// `unloaded` when new (S-2.9), and no longer waiting to be removed.
    pub(crate) fn know(&self, name: &str) {
        self.change(name, |entry| entry.removed = false);
    }

    /// `name`'s entry was removed by an apply: no new request finds it,
    /// while those in progress go on (S-10.27).
    pub(crate) fn removing(&self, name: &str) {
        self.change(name, |entry| {
            entry.removed = true;
            entry.remembered = self::Kept::default(); // S-10.27
        });
    }

    /// Whether `name` waits to be removed.
    pub(crate) fn is_removed(&self, name: &str) -> bool {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .any(|entry| entry.name == name && entry.removed)
    }

    /// Forgets `name` once it is `unloaded` or `failed` and still waits
    /// to be removed (an apply adding it back keeps it, S-10.27).
    pub(crate) fn forget(&self, name: &str) {
        let mut entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.retain(|entry| {
            entry.name != name
                || !entry.removed
                || !matches!(entry.state, State::Unloaded | State::Failed)
        });
        drop(entries);
        self.woken();
    }

    /// `name`'s model server is being started as `launched` says.
    pub(crate) fn launched_as(&self, name: &str, launched: Launched) {
        self.change(name, |entry| entry.launched = Some(launched));
    }

    /// [`Models::launched_as`] for the settings `model`, worked out
    /// with no help read and the default folders, for unit tests.
    #[cfg(test)]
    pub(crate) fn launched(&self, name: &str, model: &LocalModel) {
        let inputs = Inputs::default();
        let options = inputs.options(model);
        let nowhere = Path::new("");
        let launched = Launched::new(model, inputs, options, (nowhere, nowhere));
        self.launched_as(name, launched);
    }

    /// Whether `name` is ready and runs other than a load of `now`, its
    /// entry now, with what load route calls left behind (S-10.6), would
    /// start it (S-11.3); false for a model not running, or with no entry
    /// now.
    pub(crate) fn reload_required(&self, name: &str, now: Option<&LocalModel>) -> bool {
        now.is_some_and(|now| self.runs_otherwise(name, &self.in_effect(name, now.clone())))
    }

    /// Whether `name` is ready and a load of `model`, settings in effect,
    /// would start its model server otherwise than it runs (S-11.3,
    /// S-10.7).
    pub(crate) fn runs_otherwise(&self, name: &str, model: &LocalModel) -> bool {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let launched = entries
            .iter()
            .find(|entry| entry.name == name && entry.state == State::Ready)
            .and_then(|entry| entry.launched.clone());
        drop(entries);
        launched.is_some_and(|launched| launched.differs(model))
    }

    /// A ready `name`'s list fields and `thinking`, which take effect at
    /// apply (S-11.1, S-9.2), from its entry `model` now.
    pub(crate) fn refresh_listing(&self, name: &str, model: &LocalModel) {
        let mut entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let ready = entries
            .iter_mut()
            .find(|entry| entry.name == name && entry.state == State::Ready);
        if let Some(entry) = ready {
            let embedding = entry
                .listing
                .as_ref()
                .is_some_and(|listing| listing.file.embedding);
            let fields = Fields::of(model, embedding);
            let template = entry.upstream.as_ref().and_then(|up| up.template.as_ref());
            let thinking = Thinking::of_kind(
                fields.kind,
                model.thinking.as_deref(),
                template.map(|template| template.kind),
            );
            if let Some(listing) = entry.listing.as_mut() {
                listing.thinking = thinking;
                listing.fields = fields;
            }
        }
        drop(entries);
        self.woken();
    }

    /// The ready local models, in order, each with the context its model
    /// server runs with and its request slots (S-21.21, decision 574): its
    /// `parallel` when started with one, else 1 until S-8.11 reads the
    /// model server's own count.
    pub(crate) fn serving(&self) -> Vec<(String, Option<u32>, u32)> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .filter(|entry| {
                entry.state == State::Ready && entry.upstream.is_some() && !entry.removed
            })
            .map(|entry| {
                let context = entry.listing.as_ref().and_then(|listing| listing.context);
                let slots = entry.launched.as_ref().map_or(1, Launched::slots);
                (entry.name.clone(), context, slots)
            })
            .collect()
    }
}

use crate::library::hide::is_location;
use crate::library::hide::public_name;
use crate::library::names::Forms;
use crate::library::names::Matcher;
use crate::library::names::Reached;
use crate::library::names::missing;
use crate::settings::Alias;
use crate::settings::online::OnlineModel;
use serde_json::Value;
/// What `GET /v1/models/{id}` answers.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum One {
    /// The list's entry for it, as JSON.
    Entry(Vec<u8>),
    /// No model has that name: the name its 404 gives (S-9.15, S-9.10).
    Unknown(String),
    /// A model the Gateway knows that is not in the list now: the name its
    /// 404 gives.
    NotReady(String),
}

impl Models {
    /// The answer for `given`, with the online models `online`, the
    /// library's order `order`, the aliases `aliases` and the ready speech
    /// models `speech`, a speech model named by its exact name (S-9.6); or
    /// why the list could not be built.
    pub(crate) fn one(
        &self,
        given: &str,
        online: &[OnlineModel],
        order: &[String],
        aliases: &[Alias],
        speech: &[String],
    ) -> Result<One, String> {
        let (rows, copies) = self.shown(order, online, aliases);
        let (local, online_names) = self.names_in(order, online, &self.ready_in(order));
        let loaded = |name: &str| self.is_ready(name);
        let matcher = Matcher {
            local: &local,
            online: &online_names,
            aliases,
            loaded: &loaded,
            code: &|_| None,
            forgiving: None,
        };
        let reached = matcher.reach(given, Forms::Aliases);
        let exact = local.iter().chain(&online_names).any(|name| name == given);
        let alias = matcher.alias(given).filter(|_| !exact);
        let id = match &reached {
            Reached::Nothing if speech.iter().any(|id| id == given) => Some(given.to_owned()),
            Reached::Dangling(_) | Reached::Nothing | Reached::QuantMissing(_) => {
                return Ok(One::Unknown(missing(given, &reached)));
            }
            _ if alias.is_some() => copies
                .iter()
                .find(|copy| alias.is_some_and(|alias| alias.name == copy.name))
                .map(|copy| copy.name.clone()),
            Reached::Local(name) => {
                let of = |id: &dyn Fn(&str) -> bool| {
                    rows.iter()
                        .find(|(model, (shown, _, _))| model == name && id(shown))
                        .map(|(_, (shown, _, _))| shown.clone())
                };
                of(&|shown| shown == given).or_else(|| of(&|shown| shown == public_name(name)))
            }
            Reached::Online(name) => online_names.contains(name).then(|| name.clone()),
        };
        let not_ready = || {
            One::NotReady(if is_location(given) {
                public_name(given)
            } else {
                given.to_owned()
            })
        };
        let Some(id) = id else {
            return Ok(not_ready());
        };
        let list: Value = serde_json::from_slice(&self.list_with(online, order, aliases, speech)?)
            .map_err(|error| error.to_string())?;
        let entry = list["data"]
            .as_array()
            .and_then(|data| data.iter().find(|entry| entry["id"] == id.as_str()));
        match entry {
            Some(entry) => serde_json::to_vec(entry)
                .map(One::Entry)
                .map_err(|error| error.to_string()),
            None => Ok(not_ready()),
        }
    }
}

use crate::settings::GpuLayers;
use crate::settings::Written;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
/// The load settings a call gave, other than `gpu_layers` (S-11.1's keys
/// marked "yes" that section 11 covers); `None` where the call set none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Given {
    /// `cache_type_k` (S-11.8).
    pub(crate) cache_type_k: Option<Written>,
    /// `cache_type_v` (S-11.8).
    pub(crate) cache_type_v: Option<Written>,
    /// `n_batch` (S-11.9).
    pub(crate) n_batch: Option<u32>,
    /// `n_ubatch` (S-11.9).
    pub(crate) n_ubatch: Option<u32>,
    /// `ctx_checkpoints` (S-11.9).
    pub(crate) ctx_checkpoints: Option<u32>,
    /// `cache_ram` (S-11.9).
    pub(crate) cache_ram: Option<i64>,
    /// `memory_mapping` (S-11.10).
    pub(crate) memory_mapping: Option<Written>,
    /// `chat_template`, never blank (S-11.18).
    pub(crate) chat_template: Option<Written>,
}

/// What a model keeps from the load route calls that succeeded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Remembered {
    /// The last call's GPU layers (S-11.7); `None` before any call.
    layers: Option<GpuLayers>,
    /// The other settings of the last call that gave any (S-10.6).
    given: Option<Given>,
}

impl Remembered {
    /// What is kept after a call deciding `layers` and giving `given`
    /// (`None` when it gave no setting but the layers) succeeds.
    pub(crate) fn after(&self, layers: GpuLayers, given: Option<Given>) -> Self {
        Self {
            layers: Some(layers),
            given: given.or_else(|| self.given.clone()),
        }
    }

    /// `model`, the entry, with these settings in place of its own.
    pub(crate) fn on(&self, model: LocalModel) -> LocalModel {
        let mut model = model;
        if let Some(layers) = self.layers {
            model.gpu_layers = layers;
        }
        let Some(given) = &self.given else {
            return model;
        };
        over(&mut model.cache_type_k, given.cache_type_k.as_ref());
        over(&mut model.cache_type_v, given.cache_type_v.as_ref());
        over(&mut model.n_batch, given.n_batch.as_ref());
        over(&mut model.n_ubatch, given.n_ubatch.as_ref());
        over(&mut model.ctx_checkpoints, given.ctx_checkpoints.as_ref());
        over(&mut model.cache_ram, given.cache_ram.as_ref());
        over(&mut model.memory_mapping, given.memory_mapping.as_ref());
        over(&mut model.chat_template, given.chat_template.as_ref());
        model
    }
}

/// `call`'s value in place of the entry's, where the call set one.
fn over<T: Clone>(entry: &mut Option<T>, call: Option<&T>) {
    if let Some(call) = call {
        *entry = Some(call.clone());
    }
}

/// What calls left behind for a model: the settings of the calls that
/// ended, and the calls still under way, in the order they began. A call
/// counts from the moment it begins (its load uses its settings), and is
/// dropped if it fails, so a failed call never undoes a later one's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    /// The settings of every call that ended, in order.
    settled: Remembered,
    /// The calls under way, or that succeeded after one still under way.
    calls: Vec<Pending>,
}

/// A call under way.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    /// Its number, in the order calls began.
    number: u64,
    /// The layers it decides.
    layers: GpuLayers,
    /// The other settings it gives.
    given: Option<Given>,
    /// Whether it succeeded.
    succeeded: bool,
    /// Whether an unload ended it (S-10.9, the conductor's ruling).
    cancelled: bool,
}

impl Kept {
    /// The settings in effect for a load by the call `upto` (only the calls
    /// up to it count), or by anything else (`None`: every call).
    pub(crate) fn upto(&self, upto: Option<u64>) -> Remembered {
        self.calls
            .iter()
            .filter(|call| !call.cancelled && upto.is_none_or(|upto| call.number <= upto))
            .fold(self.settled.clone(), |kept, call| {
                kept.after(call.layers, call.given.clone())
            })
    }
}

/// A load route call under way for one model ([`Models::called`]).
#[derive(Debug)]
pub(crate) struct Ticket {
    /// The states.
    models: Models,
    /// The model.
    name: String,
    /// The call's number.
    number: u64,
    /// Whether it has ended.
    ended: bool,
}

impl Ticket {
    /// The call's number, in the order calls began.
    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    /// The call ended: kept if it `succeeded`, else dropped.
    pub(crate) fn end(mut self, succeeded: bool) {
        self.ended = true;
        self.models.ended(&self.name, self.number, succeeded);
    }
}

impl Drop for Ticket {
    /// A call that never ended (its load task broke off, say) ends as
    /// failed, so no later call waits on it for ever.
    fn drop(&mut self) {
        if !self.ended {
            self.ended = true;
            self.models.ended(&self.name, self.number, false);
        }
    }
}

impl Kept {
    /// An unload ends every call under way: each is answered as a
    /// cancelled load and its settings are dropped.
    pub(crate) fn cancel_calls(&mut self) {
        self.calls
            .iter_mut()
            .filter(|call| !call.succeeded)
            .for_each(|call| call.cancelled = true);
    }
}

/// The number of the next call.
static NEXT: AtomicU64 = AtomicU64::new(1);

impl Models {
    /// `name`'s entry `model` with what calls left behind for it: the
    /// settings in effect (S-10.6).
    pub(crate) fn in_effect(&self, name: &str, model: LocalModel) -> LocalModel {
        self.in_effect_for(name, model, None)
    }

    /// [`Models::in_effect`] for a load by the call numbered `call`: the
    /// calls that began after it do not count.
    pub(crate) fn in_effect_for(
        &self,
        name: &str,
        model: LocalModel,
        call: Option<u64>,
    ) -> LocalModel {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let kept = entries
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.remembered.upto(call));
        drop(entries);
        match kept {
            Some(kept) => kept.on(model),
            None => model,
        }
    }

    /// A call deciding `layers` and giving `given` for `name` begins: its
    /// settings count from now; its ticket, which ends it.
    pub(crate) fn called(&self, name: &str, layers: GpuLayers, given: Option<Given>) -> Ticket {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        self.change(name, |entry| {
            entry.remembered.calls.push(Pending {
                number,
                layers,
                given,
                succeeded: false,
                cancelled: false,
            });
        });
        Ticket {
            models: self.clone(),
            name: name.to_owned(),
            number,
            ended: false,
        }
    }

    /// The call `number` for `name` ended: kept if it `succeeded`, else
    /// dropped, so the settings are those of the calls that succeeded,
    /// and of those still under way. Nothing for a call an apply removing
    /// the entry forgot (S-10.27).
    fn ended(&self, name: &str, number: u64, succeeded: bool) {
        self.change(name, |entry| {
            let kept = &mut entry.remembered;
            if succeeded {
                kept.calls
                    .iter_mut()
                    .filter(|call| call.number == number)
                    .for_each(|call| call.succeeded = true);
            } else {
                kept.calls.retain(|call| call.number != number);
            }
            while kept.calls.first().is_some_and(|call| call.succeeded) {
                let call = kept.calls.remove(0);
                kept.settled = kept.settled.after(call.layers, call.given);
            }
        });
    }

    /// Whether an unload ended the call `number` for `name`.
    pub(crate) fn call_cancelled(&self, name: &str, number: u64) -> bool {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.iter().any(|entry| {
            entry.name == name
                && entry
                    .remembered
                    .calls
                    .iter()
                    .any(|call| call.number == number && call.cancelled)
        })
    }

    /// [`Models::try_begin`] for a load `starter` began, for the call
    /// `number` (`None` for a load that is no call's), in one step: `None` when an unload ended the
    /// call, so it never begins a load after the unload.
    pub(crate) fn begin_for(
        &self,
        name: &str,
        state: State,
        number: Option<u64>,
        starter: self::Starter,
    ) -> Option<bool> {
        self.change(name, |entry| {
            let cancelled = number.is_some_and(|number| {
                entry
                    .remembered
                    .calls
                    .iter()
                    .any(|call| call.number == number && call.cancelled)
            });
            (!cancelled).then(|| self::begin_entry(entry, state, starter))
        })
    }

    /// Whether a call for `name` that began before the call `number` is
    /// still under way.
    pub(crate) fn earlier_call(&self, name: &str, number: u64) -> bool {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries.iter().any(|entry| {
            entry.name == name
                && entry
                    .remembered
                    .calls
                    .iter()
                    .any(|call| call.number < number && !call.succeeded)
        })
    }
}

/// A model other than the one loading that occupies room (S-10.11); the
/// default embedding helper never does (S-10.13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slot {
    /// Its name.
    pub(crate) name: String,
    /// Whether it may be unloaded to make room: `ready`, answering
    /// nothing, with its model server in hand.
    pub(crate) candidate: bool,
    /// When it was last used (S-10.10).
    pub(crate) last_used: Instant,
}

impl Models {
    /// The models other than `name` that occupy room (S-10.11).
    pub(crate) fn room_slots(&self, name: &str) -> Vec<Slot> {
        self.read(|entries| {
            entries
                .iter()
                .filter(|entry| entry.name != name && entry.helper.is_none() && occupies(entry))
                .map(|entry| Slot {
                    name: entry.name.clone(),
                    candidate: entry.state == State::Ready
                        && entry.in_progress == 0
                        && entry.server.is_some(),
                    last_used: entry.last_used,
                })
                .collect()
        })
    }

    /// Takes `name` out of service when it is still a candidate (S-10.11):
    /// its model server, which is to be stopped. `None` when it no longer
    /// is one.
    pub(crate) fn evict_named(&self, name: &str) -> Option<Arc<Server>> {
        let server = {
            let mut entries = self
                .0
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let entry = entries.iter_mut().find(|entry| {
                entry.name == name
                    && entry.state == State::Ready
                    && entry.in_progress == 0
                    && entry.server.is_some()
            })?;
            let server = entry.server.take()?;
            entry.state = State::Unloaded;
            entry.cpu_fallback = None;
            entry.listing = None;
            entry.upstream = None;
            server
        };
        self.woken();
        Some(server)
    }
}

#[cfg(test)]
use crate::llama::server::Gate;
use std::sync::Condvar;
/// How long the stop sequence waits for the starts under way to reach
/// their models: only starting a process, recording it (S-1.14) and
/// opening its log file (S-1.12) remain.
const START_WAIT: Duration = Duration::from_secs(5);

/// The model server starts under way.
#[derive(Debug, Default)]
pub(crate) struct Starts {
    /// How many; changed, and the stop begun, under this lock.
    count: Mutex<usize>,
    /// Told when one ends.
    ended: Condvar,
    /// For tests: holds a start once its process is running.
    #[cfg(test)]
    hold: Mutex<Option<Arc<Gate>>>,
}

/// A model server start under way: from just before its process starts
/// until its model knows of it ([`Models::started`]). Ends when dropped.
#[derive(Debug)]
pub(crate) struct StartUnderWay(Models);

impl Drop for StartUnderWay {
    fn drop(&mut self) {
        let starts = &(self.0).0.starts;
        let mut count = starts.count.lock().unwrap_or_else(PoisonError::into_inner);
        *count = count.saturating_sub(1);
        drop(count);
        starts.ended.notify_all();
    }
}

impl Models {
    /// Whether the stop sequence has begun.
    pub(crate) fn is_stopping(&self) -> bool {
        self.0.stopping.load(Ordering::Relaxed)
    }

    /// A model server is about to start; `None` once the stop sequence has
    /// begun: then none may.
    pub(crate) fn start_under_way(&self) -> Option<StartUnderWay> {
        let mut count = self
            .0
            .starts
            .count
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.is_stopping() {
            return None;
        }
        *count += 1;
        Some(StartUnderWay(self.clone()))
    }

    /// The stop sequence (S-1.24): no more loads, and every model server
    /// stopped, ones still loading included (S-1.20), ones just started
    /// too: the starts under way are waited for first.
    pub(crate) fn stop_all(&self) {
        self.no_more_starts();
        let servers: Vec<Arc<Server>> = {
            let entries = self
                .0
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            entries
                .iter()
                .filter_map(|entry| entry.server.clone())
                .collect()
        };
        for server in servers {
            server.stop();
        }
    }

    /// Begins the stop and waits (up to [`START_WAIT`]) for the starts
    /// under way to end.
    fn no_more_starts(&self) {
        let starts = &self.0.starts;
        let mut count = starts.count.lock().unwrap_or_else(PoisonError::into_inner);
        self.0.stopping.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + START_WAIT;
        while *count > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                tracing::warn!(
                    "a model server start did not finish within {} seconds of the stop",
                    START_WAIT.as_secs()
                );
                break;
            }
            count = starts
                .ended
                .wait_timeout(count, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// For tests: every start from now on waits at `gate` once its process
    /// is running and recorded, before its model knows of it.
    #[cfg(test)]
    pub(crate) fn hold_starts(&self, gate: Arc<Gate>) {
        *self
            .0
            .starts
            .hold
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gate);
    }

    /// For tests: a start whose process is running waits here when
    /// [`Models::hold_starts`] asked for it.
    #[cfg(test)]
    pub(crate) fn held_start(&self) {
        let gate = self
            .0
            .starts
            .hold
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(gate) = gate {
            gate.pass();
        }
    }
}

use crate::llama::fallback::Reason;
/// What an unload finds (S-10.8, S-10.9).
#[derive(Debug, Default)]
pub(crate) enum Unload {
    /// No model server ran: the model is `unloaded` now.
    #[default]
    Nothing,
    /// Its ready model server, taken from it: it is `unloaded` now, and the
    /// server is to be stopped.
    Stop(Arc<Server>),
    /// Its load is asked to stop, and its half-started model server, if
    /// any, is to be stopped; then the load is waited for.
    Cancel(Option<Arc<Server>>),
    /// It is answering this many requests.
    Busy(usize),
}

/// A model's load progress (S-10.22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadProgress {
    /// Its state.
    pub(crate) state: State,
    /// Its last failure.
    pub(crate) error: Option<String>,
    /// `bytes_loaded`: while it downloads, the download's.
    pub(crate) loaded: u64,
    /// `bytes_total`: while it downloads, the download's.
    pub(crate) total: u64,
}

/// A load fetching its model's files right now (S-18.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fetching {
    /// The model's name.
    pub(crate) name: String,
    /// The bytes on the computer so far.
    pub(crate) done: u64,
    /// All the bytes, 0 until the file list is read.
    pub(crate) total: u64,
    /// When it began fetching (its first progress), else now.
    pub(crate) since: Instant,
}

/// A request in progress on a model (S-10.10), counted until it is
/// dropped, when its reply's last byte has been sent or dropped.
#[derive(Debug)]
pub(crate) struct InProgress {
    models: Models,
    name: String,
}

impl Drop for InProgress {
    fn drop(&mut self) {
        self.models.change(&self.name, |entry| {
            entry.in_progress = entry.in_progress.saturating_sub(1);
            entry.last_used = Instant::now();
        });
    }
}

/// [`Models::unload`] of `entry`, forgetting its processor fallback unless
/// `keep` (a reload, S-13.39); in one step under the entries' lock.
fn unload_entry(entry: &mut Entry, force: bool, keep: bool) -> Unload {
    match entry.state {
        State::Ready if entry.in_progress > 0 && !force => Unload::Busy(entry.in_progress),
        State::Loading | State::Downloading => {
            entry.cancel = true;
            Unload::Cancel(entry.server.clone())
        }
        _ => {
            let server = entry.server.take();
            entry.state = State::Unloaded;
            if !keep {
                entry.cpu_fallback = None;
            }
            entry.error = None;
            entry.listing = None;
            entry.upstream = None;
            entry.download = None;
            server.map_or(Unload::Nothing, Unload::Stop)
        }
    }
}

/// Whether `entry` occupies room (S-10.11).
fn occupies(entry: &Entry) -> bool {
    matches!(
        entry.state,
        State::Ready | State::Loading | State::Downloading
    )
}

impl Models {
    /// Reads the entries.
    pub(in crate::llama::models) fn read<T>(&self, read: impl FnOnce(&[Entry]) -> T) -> T {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        read(&entries)
    }

    /// A receiver that wakes at every change of the states.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.0.changes.subscribe()
    }

    /// A load of `name` begins in `state` (`loading`, or `downloading`
    /// first), unless one is running or it is ready: checked and begun at
    /// once, so two loads of one model never start (S-10.4). Whether it
    /// began; a begun load is not cancelled yet.
    pub(crate) fn try_begin(&self, name: &str, state: State) -> bool {
        self.change(name, |entry| {
            begin_entry(entry, state, self::Starter::StartUp)
        })
    }

    /// `name`, begun `loading`, must first download its files (S-18).
    pub(crate) fn downloading(&self, name: &str) {
        self.change(name, |entry| {
            if entry.state == State::Loading {
                entry.state = State::Downloading;
            }
        });
    }

    /// Whether a model server of `name` has been started and not let go.
    pub(crate) fn has_server(&self, name: &str) -> bool {
        self.read(|entries| {
            entries
                .iter()
                .any(|entry| entry.name == name && entry.server.is_some())
        })
    }

    /// The request that started `name`'s load went away before it finished
    /// (S-1.19): a load still running is cancelled as an unload cancels it
    /// (S-10.9), so a half-started model server is stopped, and it ends
    /// `unloaded` with its loaded bytes at 0.
    pub(crate) fn abandon(&self, name: &str) {
        self.change(name, |entry| {
            if matches!(entry.state, State::Loading | State::Downloading) {
                entry.cancel = true;
                entry.abandoned = true;
            }
        });
    }

    /// Whether an unload has cancelled `name`'s load (S-10.9).
    pub(crate) fn is_cancelled(&self, name: &str) -> bool {
        self.read(|entries| {
            entries
                .iter()
                .any(|entry| entry.name == name && entry.cancel)
        })
    }

    /// `name`'s cancelled load has ended: it is `unloaded` (S-10.9), and
    /// `stopped` says whether a half-started model server was stopped (for
    /// `was_loaded`, S-10.8). Its loaded bytes are kept (S-10.22), or are 0
    /// when the request that started it went away (S-1.19).
    pub(crate) fn cancelled(&self, name: &str, stopped: bool) {
        self.change(name, |entry| {
            if entry.abandoned {
                entry.bytes.0 = 0;
                entry.abandoned = false;
            }
            entry.state = State::Unloaded;
            entry.error = None;
            entry.listing = None;
            entry.server = None;
            entry.upstream = None;
            entry.download = None;
            entry.cancel = false;
            entry.cancel_stopped = stopped;
            entry.cpu_fallback = None;
        });
    }

    /// Whether `name`'s last cancelled load stopped a model server; told
    /// once.
    pub(crate) fn take_cancel_stopped(&self, name: &str) -> bool {
        self.change(name, |entry| std::mem::take(&mut entry.cancel_stopped))
    }

    /// `name`'s load starts with `total` bytes to load (S-10.22).
    pub(crate) fn load_bytes(&self, name: &str, total: u64) {
        self.change(name, |entry| entry.bytes = (0, total));
    }

    /// `name`, loading, has `loaded` bytes in memory (S-1.11).
    pub(crate) fn loaded_bytes(&self, name: &str, loaded: u64) {
        self.change(name, |entry| {
            if entry.state == State::Loading {
                entry.bytes.0 = entry.bytes.0.max(loaded);
            }
        });
    }

    /// The loads fetching files right now (S-18.16): `downloading`, with
    /// bytes still to come (or not known yet), in the models' order.
    pub(crate) fn fetching(&self) -> Vec<Fetching> {
        self.read(|entries| {
            entries
                .iter()
                .filter(|entry| entry.state == State::Downloading)
                .filter(|entry| entry.download.is_none_or(|(done, total)| done < total))
                .map(|entry| {
                    let (done, total) = entry.download.unwrap_or((0, 0));
                    Fetching {
                        name: entry.name.clone(),
                        done,
                        total,
                        since: entry.fetching_since.unwrap_or_else(Instant::now),
                    }
                })
                .collect()
        })
    }

    /// `name`'s load progress, if the Gateway knows it.
    pub(crate) fn progress(&self, name: &str) -> Option<LoadProgress> {
        self.read(|entries| {
            let entry = entries.iter().find(|entry| entry.name == name)?;
            let (loaded, total) = match entry.state {
                State::Downloading => entry.download.unwrap_or((0, 0)),
                _ => entry.bytes,
            };
            Some(LoadProgress {
                state: entry.state,
                error: entry.error.clone(),
                loaded,
                total,
            })
        })
    }

    /// The context `name`'s model server runs with, if it is ready and
    /// that is known (S-10.25).
    pub(crate) fn context(&self, name: &str) -> Option<u32> {
        self.read(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == name && entry.state == State::Ready)
                .and_then(|entry| entry.listing.as_ref())
                .and_then(|listing| listing.context)
        })
    }

    /// The load report's `memory_warning` of `name` while it is ready
    /// (S-12.37): S-11.4's note on a model's own limit below 32,768 tokens
    /// (D-122), then S-17.7's notice when its load read without a refused
    /// token, one space between; `None` when there is neither.
    pub(crate) fn memory_warning(&self, name: &str) -> Option<String> {
        let (own_limit, without) = self.read(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == name && entry.state == State::Ready)
                .map(|entry| {
                    let limit = entry.listing.as_ref().and_then(|listing| listing.own_limit);
                    (limit, entry.read_without_token)
                })
        })?;
        let notes: Vec<String> = own_limit
            .map(crate::library::short_context_note)
            .into_iter()
            .chain(without.then(|| self::READ_WITHOUT_TOKEN.to_owned()))
            .collect();
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    /// `name`'s load read its files without a refused token (S-17.7),
    /// noted until its next load.
    pub(crate) fn read_without_token(&self, name: &str) {
        self.change(name, |entry| entry.read_without_token = true);
    }

    /// A request on `name` is in progress until what this gives is dropped
    /// (S-10.10).
    pub(crate) fn request(&self, name: &str) -> InProgress {
        self.change(name, |entry| {
            entry.in_progress += 1;
            entry.last_used = Instant::now();
        });
        InProgress {
            models: self.clone(),
            name: name.to_owned(),
        }
    }

    /// The requests in progress on every local model (S-13.25).
    pub(crate) fn answering(&self) -> usize {
        self.read(|entries| entries.iter().map(|entry| entry.in_progress).sum())
    }

    /// The names of the models that occupy room: `ready`, `loading` or
    /// `downloading` (S-10.11), whose model servers an update or switch
    /// stops (S-13.25, S-13.33).
    pub(crate) fn occupying_names(&self) -> Vec<String> {
        self.read(|entries| {
            entries
                .iter()
                .filter(|entry| occupies(entry))
                .map(|entry| entry.name.clone())
                .collect()
        })
    }

    /// An unload of `name` (S-10.8): a ready model is taken out of service
    /// unless it is answering requests and `force` is false; a load is
    /// cancelled (S-10.9); anything else becomes `unloaded`. Unless
    /// refused, it also ends every load route call under way for it (the
    /// conductor's ruling, 19.7 review).
    pub(crate) fn unload(&self, name: &str, force: bool) -> Unload {
        self.change(name, |entry| {
            let unloaded = unload_entry(entry, force, false);
            if !matches!(unloaded, Unload::Busy(_)) {
                entry.remembered.cancel_calls();
            }
            unloaded
        })
    }

    /// An unload of `name` made only while it is idle, in one step under
    /// the states' lock (S-19.2): `None`, nothing changed, while it is
    /// loading or answering requests; else what the unload found (a model
    /// the states never knew is not added).
    pub(crate) fn unload_if_idle(&self, name: &str) -> Option<Unload> {
        let unloaded = {
            let mut entries = self
                .0
                .entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(entry) = entries.iter_mut().find(|entry| entry.name == name) else {
                return Some(Unload::Nothing);
            };
            match entry.state {
                State::Loading | State::Downloading => return None,
                State::Ready if entry.in_progress > 0 => return None,
                _ => unload_entry(entry, false, false),
            }
        };
        self.woken();
        Some(unloaded)
    }

    /// [`Self::unload`] for a reload by the load route (S-10.7), which
    /// keeps a processor fallback (S-13.39).
    pub(crate) fn unload_keeping_fallback(&self, name: &str) -> Unload {
        self.change(name, |entry| unload_entry(entry, false, true))
    }

    /// The load report's `cpu_fallback` of `name` (S-13.40): why it runs
    /// on the processor, while it is ready.
    pub(crate) fn cpu_fallback(&self, name: &str) -> Option<Reason> {
        self.read(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == name && entry.state == State::Ready)
                .and_then(|entry| entry.cpu_fallback)
        })
    }

    /// Why `name` ran on the processor, kept until it is unloaded or a load
    /// fails (S-13.39).
    pub(crate) fn kept_fallback(&self, name: &str) -> Option<Reason> {
        self.read(|entries| {
            entries
                .iter()
                .find(|entry| entry.name == name)
                .and_then(|entry| entry.cpu_fallback)
        })
    }

    /// `name` runs on the processor for `reason` (S-13.39).
    pub(crate) fn fell_back(&self, name: &str, reason: Reason) {
        self.change(name, |entry| entry.cpu_fallback = Some(reason));
    }

    /// `name` no longer keeps a processor fallback (S-13.39).
    pub(crate) fn forget_fallback(&self, name: &str) {
        self.change(name, |entry| entry.cpu_fallback = None);
    }
}

/// [`Models::try_begin`] on `entry`: whether it began.
fn begin_entry(entry: &mut Entry, state: State, starter: self::Starter) -> bool {
    if matches!(
        entry.state,
        State::Ready | State::Loading | State::Downloading
    ) {
        return false;
    }
    // Loading a model whose server died is a restart (S-1.17).
    if entry.state == State::Failed && entry.error.as_deref() == Some(self::DIED) {
        entry.restarts = entry.restarts.saturating_add(1);
    }
    entry.state = state;
    entry.started_up = starter == self::Starter::StartUp;
    entry.requested = starter == self::Starter::Request;
    entry.error = None;
    entry.read_without_token = false;
    entry.listing = None;
    entry.server = None;
    entry.upstream = None;
    entry.download = None;
    entry.waiting = false;
    entry.cancel = false;
    entry.cancel_stopped = false;
    entry.abandoned = false;
    true
}

impl Models {
    /// The log files of the running model servers.
    pub(crate) fn writing_logs(&self) -> Vec<PathBuf> {
        let servers: Vec<Arc<Server>> = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(|entry| entry.server.clone())
            .collect();
        servers
            .iter()
            .filter(|server| server.exited().is_none())
            .filter_map(|server| server.output().path())
            .collect()
    }
}

#[cfg(test)]
#[path = "models-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "models-idle-tests.rs"]
mod idle_tests;

#[cfg(test)]
#[path = "models-launched-tests.rs"]
mod launched_tests;

#[cfg(test)]
#[path = "models-one-tests.rs"]
mod one_tests;

#[cfg(test)]
#[path = "models-remembered-tests.rs"]
mod remembered_tests;

#[cfg(test)]
#[path = "models-room-tests.rs"]
mod room_tests;

#[cfg(test)]
#[path = "models-usage-tests.rs"]
mod usage_tests;
