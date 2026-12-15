//! Applying a staged edit (feature 26, part 26e): `POST /admin/config-apply`
//! (S-2.9, `apply/routes.rs`) writes the staged edit into `gateway.toml`
//! and the saved keys into `gateway.secrets.toml`. In order:
//!
//! 0. A `gateway.secrets.toml.previous` left by an earlier apply is dealt
//!    with first, as the next start would (`recover`); while it is still
//!    there, nothing is written (it may be the only copy of the old keys).
//! 1. The staged files are read (one that cannot be read is 500
//!    `pending_config_error`, and kept). A settings file edited by hand
//!    since the edit was staged (its digest, recorded at staging, differs)
//!    is 409 `config_file_changed` (E-1.3, decision 390): hand edits are
//!    the owner's own, and an apply never undoes one. The staged file is
//!    checked once more as a whole, against the disk as it is now
//!    ([`stage::recheck`]): every check a load makes, the 1 MiB limit
//!    (OVERNIGHT-DECISIONS.md 366) and no `"***"` written as a key
//!    (decision 377). With keys staged, the store must be readable and the
//!    key file not damaged (S-2.13).
//! 2. Changes that can fail are tried first, through [`Running::first`]:
//!    turning the public address on needs the sign-in cookie, then it
//!    starts (S-3.21); a failure writes nothing. (The home-network
//!    listener is part 26f.)
//! 3. Just before writing, nothing is written when a revert cancelled the
//!    apply or the request stopped waiting. The files are written as
//!    `write`(mod@write) says; an apply cut short by a stop is finished or undone at
//!    the next start (`recover`).
//!
//! The saved keys are then read again and hidden from the log (S-2.13,
//! S-3.15). While it runs, the progress summary is busy with `applying
//! settings` (C-7.4, S-10.23). Step 4, the changes taking effect, is
//! `effects` (part 26f): `reloaded` and `restart_required` follow the
//! same rows the review shows (S-2.8). Staging, reverting and
//! applying run one at a time (`super::lock`): an edit staged while an
//! apply runs waits, and becomes the next staged edit.

#[cfg(test)]
pub(crate) mod test_home;

use crate::progress::Progress;
use crate::settings::Settings;
use crate::settings::stage;
use crate::settings::stage::Place;
use crate::settings::stage::files;
use crate::settings::stage::review;
use crate::settings::stage::review::Review;
use crate::settings::view as config;
use crate::settings::view::entries::Entry;
use gateway_platform::Secrets;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;
/// E-1.3's message when `gateway.toml` was edited by hand since staging.
pub(crate) const FILE_CHANGED: &str = "gateway.toml was changed by hand after these changes were staged: stage them again or revert them.";

/// The progress text while an apply runs (C-7.4).
pub(crate) const APPLYING: &str = "applying settings";

/// What an apply needs besides the staged files.
pub(crate) struct Job<'a> {
    /// The settings file, the store, the places and the environment, as
    /// staging reads them; past `deadline`, nothing is written.
    pub(crate) place: Place<'a>,
    /// The progress summary.
    pub(crate) progress: &'a Progress,
    /// The log's hidden values.
    pub(crate) secrets: &'a Secrets,
    /// Whether a revert cancelled the apply.
    pub(crate) cancelled: &'a dyn Fn() -> bool,
    /// What runs now, to tell which changes take effect at once (step 4);
    /// `None` only in tests of the files.
    pub(crate) running: Option<Running<'a>>,
}

/// What runs now (S-2.9 step 4).
pub(crate) struct Running<'a> {
    /// The settings in effect.
    pub(crate) settings: &'a Settings,
    /// Each setting's entry, with its value in effect (S-2.6).
    pub(crate) entries: &'a BTreeMap<String, Entry>,
    /// `gateway.state.toml`, the saved profile selection.
    pub(crate) state_file: &'a Path,
    /// The profile running.
    pub(crate) profile: Option<&'a str>,
    /// Step 2: tries what can fail, given the settings the staged file
    /// gives, before anything is written.
    pub(crate) first: &'a dyn Fn(&Settings) -> Result<(), Refusal>,
}

/// An apply's outcome and, when an edit was applied, the settings the
/// file now gives, with the saved keys read again: step 4 takes them into
/// effect (`effects`).
#[derive(Debug)]
pub(crate) struct Outcome {
    /// The answer.
    pub(crate) applied: Applied,
    /// The settings applied.
    pub(crate) settings: Option<Settings>,
    /// The rows applied, as the review showed them (for the change log,
    /// E-1.19); empty when nothing was applied or what runs is not known.
    pub(crate) changes: Vec<review::Change>,
}

/// `POST /admin/config-apply`'s outcome (S-2.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_field_names,
    reason = "the spec names the field `applied` (S-2.9)"
)]
pub(crate) struct Applied {
    /// Whether an edit was staged and is now applied.
    pub(crate) applied: bool,
    /// Whether any change took effect at once.
    pub(crate) reloaded: bool,
    /// Whether a change waits for the next start.
    pub(crate) restart_required: bool,
}

/// Why an edit was not applied. In each case nothing is written and the
/// staged edit stays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// 422 `config_write_rejected`, with the message and the list
    /// (E-1.5).
    Rejected(crate::settings::problem::Refused),
    /// 500 `config_read_error`: the settings file cannot be read; why.
    Unreadable(String),
    /// 500 `pending_config_error`: a staged file cannot be read; why.
    Pending(String),
    /// 500 `config_write_error`: why the files were not written.
    NotWritten(String),
    /// 409 `config_file_changed`: the settings file was edited by hand
    /// since the edit was staged (E-1.3); with the message.
    Changed(String),
    /// 503 `apply_cancelled`: a revert came first.
    Cancelled,
    /// The request's time limit passed before anything was written.
    Late,
    /// 403 `sign_in_required`: the edit turns the public address on and
    /// the caller has no sign-in cookie (S-3.21).
    SignInRequired,
    /// 500 `apply_reload_failed`: a change could not take effect (step
    /// 2); why.
    ReloadFailed(String),
}

/// Applies the staged edit as the module says, asking `hook` before each
/// write (`write::go` outside tests).
pub(crate) fn apply(
    job: &Job<'_>,
    hook: &dyn Fn(self::Point) -> self::Flow,
) -> Result<Outcome, Refusal> {
    let place = &job.place;
    let path = place.settings_file;
    // A `.previous` left by an earlier apply may be the only copy of the
    // keys before it: it is dealt with as the next start would, and while
    // it is still there nothing is written.
    let previous = place.store.previous_file();
    if previous.exists() {
        self::at_start(path, place.store);
        if previous.exists() {
            return Err(Refusal::NotWritten(format!(
                "{} is left from an earlier apply and could not be dealt with; the Gateway's log says why",
                previous.display()
            )));
        }
    }
    // A staged file or staged keys that cannot be read are kept as they
    // are, never taken for stale.
    // A staged edit whose keys file is not the one its record names is
    // incomplete: nothing is written or deleted.
    let Some((text, keys)) = files::staged_edit(path, place.store).map_err(Refusal::Pending)?
    else {
        return Ok(Outcome {
            applied: Applied {
                applied: false,
                reloaded: false,
                restart_required: false,
            },
            settings: None,
            changes: Vec::new(),
        });
    };
    // Its text ends with the apply, however it ends (S-10.23).
    let _busy = job.progress.begin(APPLYING);
    let (disk_text, disk) = config::read_text(path).map_err(Refusal::Unreadable)?;
    // A hand edit since staging is the owner's own: an apply never undoes it
    // (the conductor's decision, 13.5 review).
    if !files::staged_from(path, &text, &disk_text).map_err(Refusal::Pending)? {
        return Err(Refusal::Changed(FILE_CHANGED.to_owned()));
    }
    let mut settings = stage::recheck(place, &text, &disk).map_err(|refusal| match refusal {
        stage::Refusal::Rejected(refused) => Refusal::Rejected(refused),
        other => Refusal::NotWritten(format!("{other:?}")),
    })?;
    if keys.is_some() {
        if let Err(why) = place.store.raw() {
            return Err(Refusal::NotWritten(format!(
                "{why}; it is kept as it is, so the staged keys cannot be saved until it can be read"
            )));
        }
        if let Some(why) = place.store.key_problem() {
            return Err(Refusal::NotWritten(why));
        }
    }
    // The rows the review shows, worked out before the staged files go.
    let changes = rows(job)?;
    if let Some(running) = &job.running {
        (running.first)(&settings)?;
    }
    if (job.cancelled)() {
        return Err(Refusal::Cancelled);
    }
    if place
        .deadline
        .is_some_and(|deadline| Instant::now() >= deadline)
    {
        return Err(Refusal::Late);
    }
    let staged = self::Staged {
        settings_file: path,
        store: place.store,
        text: &text,
        keys: keys.as_deref(),
    };
    self::write(&staged, hook).map_err(|failed| match failed {
        self::Failed::NotWritten(why) => Refusal::NotWritten(why),
        self::Failed::Stopped => Refusal::NotWritten("the apply was stopped".to_owned()),
    })?;
    // The saved keys are read again (S-2.13) and hidden from the log.
    let saved = place.store.read();
    saved.hide(job.secrets);
    for warning in saved.warnings() {
        tracing::warn!("{warning}");
    }
    // Each connection, and the web search, with no key in the file uses
    // its saved one (S-2.2).
    settings.fill_saved(saved);
    let (reloaded, restart_required) = match &changes {
        Some(changes) => self::answer(changes),
        None => (false, text != disk_text || keys.is_some()),
    };
    Ok(Outcome {
        applied: Applied {
            applied: true,
            reloaded,
            restart_required,
        },
        settings: Some(settings),
        changes: changes.unwrap_or_default(),
    })
}

/// The rows of the staged edit against what runs (S-2.8), for step 4's
/// answer; `None` when what runs is not known (tests of the files).
pub(crate) fn rows(job: &Job<'_>) -> Result<Option<Vec<review::Change>>, Refusal> {
    let Some(running) = &job.running else {
        return Ok(None);
    };
    review::pending(&Review {
        settings_file: job.place.settings_file,
        store: job.place.store,
        state_file: running.state_file,
        running: running.settings.written.table(),
        settings: running.entries,
        running_profile: running.profile,
    })
    .map(|pending| Some(pending.changes))
    .map_err(Refusal::Pending)
}

use crate::http::Gate;
use crate::llama::loads::idle::Names;
use crate::settings::live::Live;
use crate::settings::live::waits_for_start;
use crate::settings::stage::review::Change;
use std::sync::atomic::Ordering;
use std::time::Duration;
/// `reloaded` and `restart_required` for the applied `changes` (S-2.9):
/// any change taken into the settings in effect (at once, or from the
/// next request, load or download: OVERNIGHT-DECISIONS.md, 13.6), and any
/// that waits for the next start.
pub(crate) fn answer(changes: &[Change]) -> (bool, bool) {
    (
        changes.iter().any(|change| !waits_for_start(change)),
        changes.iter().any(waits_for_start),
    )
}

/// The Gateway's own Hugging Face token once `after` is in effect (S-2.2,
/// S-2.25): `[hf] token` from the settings file, else `HF_TOKEN` (read
/// through `var`), else the token saved from the Settings page.
pub(crate) fn own_hf_token(
    after: &Settings,
    var: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let variable = var("HF_TOKEN");
    crate::settings::store::hf_token(after.hf_token.as_deref(), variable.as_deref(), &after.saved)
}

/// What the apply route starts once the changes are in effect.
#[derive(Debug, Default)]
pub(crate) struct Effects {
    /// The names of the `[[local_model]]` entries the apply removed, for
    /// [`crate::llama::loads::Loads::unload_removed`].
    pub(crate) removed: Vec<String>,
    /// Whether the scan folders changed, for
    /// [`crate::library::Library::follow_scan_change`].
    pub(crate) scan_changed: bool,
    /// The embedding helper this apply took off the model list, for
    /// [`crate::llama::loads::Loads::unload_replaced_helper`] (S-15.37).
    pub(crate) helper: Option<String>,
}

/// Takes `applied` into effect in `gate`'s services, `live` holding the
/// settings in effect; a new Hugging Face token is added to `secrets`, so
/// the log never shows it.
pub(crate) fn take_effect(
    gate: &Gate,
    live: &Live,
    applied: Settings,
    secrets: &Secrets,
) -> Effects {
    let (before, after) = live.apply(applied);
    let token = own_hf_token(&after, &|name| std::env::var(name).ok());
    if let Some(token) = &token {
        secrets.hide(token);
    }
    gate.hf.own_token().set(token);
    for key in after.provider_keys() {
        secrets.hide(key);
    }
    gate.chat.providers.set(after.online.clone());
    gate.chat.search.set(after.web_search.clone());
    gate.library.set_local_models(after.local_models.clone());
    // Aliases take effect at apply (S-2.26, S-9.12).
    gate.library.set_aliases(after.aliases.clone());
    for model in &after.local_models {
        gate.models.know(&model.name);
        gate.models.refresh_listing(&model.name, model);
    }
    let removed: Vec<String> = before
        .local_models
        .iter()
        .map(|model| model.name.clone())
        .filter(|name| !after.local_models.iter().any(|model| model.name == *name))
        .collect();
    // No new request finds a removed entry's model (S-10.27).
    for name in &removed {
        gate.models.removing(name);
    }
    gate.loads.set_load_limits(
        Duration::from_secs(after.load_stall_seconds),
        Duration::from_secs(after.load_max_seconds),
    );
    gate.loads.set_hold(after.hold);
    gate.loads.set_loading(after.loading);
    // A helper that no longer matches the embedding model or its device
    // is taken off the list, and unloaded by the apply route (S-15.37).
    gate.loads
        .set_embedding_model(after.embedding_model.clone());
    let helper = gate.loads.apply_embedding(
        Names::of(before.embedding_model.as_deref()) != Names::of(after.embedding_model.as_deref())
            || before.loading.embedding_device != after.loading.embedding_device,
        &after.local_models,
    );
    gate.chat.set_limits(crate::chat::Limits::from_seconds(
        after.keepalive_seconds,
        after.first_token_seconds,
        after.stream_stall_seconds,
    ));
    gate.request_limit
        .store(after.request_limit, Ordering::Relaxed);
    gate.allowed_sites.set(&after.cors_origins);
    // Turned off, the public address stops (S-3.21); turned on, it
    // started in step 2.
    if !after.public_tunnel {
        gate.tunnel.stop();
    }
    gate.profiles.set_defined(&after.profiles);
    gate.log_level.set(after.log_level);
    gate.monitor.set_enabled(after.request_monitor);
    gate.speed.set(after.stats_interval_seconds);
    gate.sheets.set_file_address(after.cloud_models_url.clone());
    let scan_changed = (before.folders.scan_dirs != after.folders.scan_dirs
        || before.folders.scan_subfolders != after.folders.scan_subfolders)
        && set_scan_dirs(gate, &after);
    gate.view.applied(&after, &gate.library.scan_dirs());
    Effects {
        removed,
        scan_changed,
        helper,
    }
}

/// Gives the library the `[local] scan_dirs` folders of `after`, placed
/// as at start-up (`~` the home folder, a relative folder read from the
/// settings file's folder); whether its scan folders changed.
fn set_scan_dirs(gate: &Gate, after: &Settings) -> bool {
    let Some(staging) = gate.view.staging() else {
        // Unreachable: an apply runs only with staging set up.
        tracing::warn!("the scan folders were not changed: staging is not set up");
        return false;
    };
    let base = gate
        .view
        .settings_file()
        .parent()
        .unwrap_or_else(|| std::path::Path::new(""));
    let placed = after.folders.placed(&staging.places.home, base).scan_dirs;
    let folders = &after.folders;
    gate.library
        .set_file_scan_dirs(crate::library::disk::scan::in_file(
            &folders.scan_dirs,
            &folders.scan_subfolders,
            &placed,
        ))
}

use crate::settings::store::OWN_KEY;
use crate::settings::store::Raw;
use crate::settings::store::Store;
use std::fs;
use std::io;
/// What the start found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recovered {
    /// No apply had been cut short.
    Nothing,
    /// An apply past step b was finished.
    Finished,
    /// An apply before step b was undone; the edit is still staged.
    Undone,
    /// A `.previous` left by step c was deleted.
    Cleaned,
}

/// Removes `path`, naming it in a warning when it cannot be.
fn warn_remove(path: &Path) {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("cannot delete {}: {error}", path.display());
        }
        _ => {}
    }
}

/// `keys` without the Gateway's own key.
fn without_own(keys: &[Raw]) -> Vec<&Raw> {
    keys.iter().filter(|raw| raw.setting() != OWN_KEY).collect()
}

/// Deals with an apply of `settings_file` and `store` cut short, as the
/// module says.
pub(crate) fn at_start(settings_file: &Path, store: &Store) -> Recovered {
    let previous = store.previous_file();
    let had_previous = previous.exists();
    let next = files::next_file(settings_file);
    let staged = match fs::read(&next) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            files::drop_lone_base(settings_file);
            // Keys left by a stop in step c, after the staged file went.
            if let Err(why) = files::drop_stale(settings_file, store) {
                tracing::warn!("{why}");
            }
            if !had_previous {
                return Recovered::Nothing;
            }
            warn_remove(&previous);
            tracing::warn!(
                "deleted {}, left by an apply that was interrupted while it cleaned up",
                previous.display()
            );
            return Recovered::Cleaned;
        }
        Err(error) => {
            tracing::warn!("cannot read {}: {error}", next.display());
            return Recovered::Nothing;
        }
    };
    // A file this needs that cannot be read: nothing is changed.
    let unknown = |why: String| {
        tracing::warn!(
            "cannot tell whether an apply was interrupted ({why}); the settings files are left as they are"
        );
        Recovered::Nothing
    };
    let on_disk = match fs::read(settings_file) {
        Ok(bytes) => bytes,
        Err(error) => {
            return unknown(format!(
                "{} cannot be read: {error}",
                settings_file.display()
            ));
        }
    };
    // The staged keys as the record names them; a keys file the record
    // does not name (a stop while staging) leaves everything as it is.
    let keys = match files::staged_edit(settings_file, store) {
        Ok(edit) => edit.and_then(|(_, keys)| keys),
        Err(why) => return unknown(why),
    };
    // Whether step a had finished, when keys were staged.
    let store_written = match (&keys, store.raw()) {
        (None, _) => None,
        (Some(keys), Ok(now)) => Some(without_own(&now) == without_own(keys)),
        (Some(_), Err(why)) => return unknown(why),
    };
    if on_disk == staged && store_written != Some(false) {
        warn_remove(&store.next_file());
        warn_remove(&next);
        files::drop_lone_base(settings_file);
        warn_remove(&previous);
        tracing::warn!("finished an apply that was interrupted");
        return Recovered::Finished;
    }
    if !had_previous {
        return Recovered::Nothing;
    }
    if store_written == Some(true) {
        let put_back =
            fs::read(&previous).and_then(|bytes| Store::write_bytes(store.file(), &bytes));
        if let Err(error) = put_back {
            tracing::warn!(
                "cannot put {} back from {}: {error}; the next start tries again",
                store.file().display(),
                previous.display()
            );
            return Recovered::Nothing;
        }
    }
    warn_remove(&previous);
    tracing::warn!("undid an apply that was interrupted; the edit is still staged");
    Recovered::Undone
}

/// Each operation, named before it is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    /// Step a: writing `.previous`.
    Previous,
    /// Step a: replacing the store.
    Store,
    /// Step b: replacing `gateway.toml`.
    Settings,
    /// Step c: deleting the staged keys.
    StagedKeys,
    /// Step c: deleting the staged file.
    StagedFile,
    /// Step c: deleting `.previous`.
    PreviousGone,
}

impl Point {
    /// Every point, in the order they come.
    #[cfg(test)]
    pub(crate) const ALL: [Self; 6] = [
        Self::Previous,
        Self::Store,
        Self::Settings,
        Self::StagedFile,
        Self::StagedKeys,
        Self::PreviousGone,
    ];
}

/// What the hook says at a [`Point`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Make the operation.
    Go,
    /// Tests: the operation fails.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests make an operation fail")
    )]
    Fail,
    /// Tests: the process stops here, before the operation.
    #[cfg_attr(not(test), expect(dead_code, reason = "only tests stop an apply"))]
    Stop,
}

/// The hook of a real apply: always go on.
pub(crate) fn go(_: Point) -> Flow {
    Flow::Go
}

/// Why the files were not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failed {
    /// A write failed; why, with the file's path. What the step replaced
    /// was put back.
    NotWritten(String),
    /// Tests: the process stopped at a point.
    Stopped,
}

/// The staged edit to write.
pub(crate) struct Staged<'a> {
    /// `gateway.toml`.
    pub(crate) settings_file: &'a Path,
    /// The saved keys.
    pub(crate) store: &'a Store,
    /// The staged file's text.
    pub(crate) text: &'a str,
    /// The staged store, when the edit changes the keys.
    pub(crate) keys: Option<&'a [Raw]>,
}

/// Runs the operation at `point` through `hook`.
fn step(
    hook: &dyn Fn(Point) -> Flow,
    point: Point,
    operation: impl FnOnce() -> io::Result<()>,
) -> Result<io::Result<()>, Failed> {
    match hook(point) {
        Flow::Go => Ok(operation()),
        Flow::Fail => Ok(Err(io::Error::other(format!(
            "a test failure at {point:?}"
        )))),
        Flow::Stop => Err(Failed::Stopped),
    }
}

/// Removes `path`; there being none is fine.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// `staged` with its Gateway's own key replaced by the one in `current`
/// (none when `current` has none): the own key is never staged, and may
/// have been made anew since (S-2.15).
fn with_own_key(staged: &[Raw], current: &[Raw]) -> Vec<Raw> {
    let own = current.iter().rev().find(|raw| raw.setting() == OWN_KEY);
    let place = staged.iter().position(|raw| raw.setting() == OWN_KEY);
    let mut keys: Vec<Raw> = staged
        .iter()
        .filter(|raw| raw.setting() != OWN_KEY)
        .cloned()
        .collect();
    if let Some(own) = own {
        keys.insert(place.unwrap_or(keys.len()).min(keys.len()), own.clone());
    }
    keys
}

/// Writes `staged` as the module says, asking `hook` before each
/// operation.
pub(crate) fn write(staged: &Staged<'_>, hook: &dyn Fn(Point) -> Flow) -> Result<(), Failed> {
    let store = staged.store;
    let previous = store.previous_file();
    let cannot = |path: &Path, error: io::Error| {
        Failed::NotWritten(format!("cannot write {}: {error}", path.display()))
    };
    // A `.previous` left by an earlier apply may be the only copy of the
    // keys before it: never written over (the apply deals with it first).
    if previous.exists() {
        return Err(Failed::NotWritten(format!(
            "{} is left from an earlier apply",
            previous.display()
        )));
    }
    let mut before = None;
    if let Some(keys) = staged.keys {
        let current = store
            .raw()
            .map_err(|why| Failed::NotWritten(format!("{why}; it is kept as it is")))?;
        let bytes = store
            .bytes_or_empty()
            .map_err(|error| cannot(store.file(), error))?;
        step(hook, Point::Previous, || {
            Store::write_bytes(&previous, &bytes)
        })?
        .map_err(|error| cannot(&previous, error))?;
        let keys = with_own_key(keys, &current);
        if let Err(error) = step(hook, Point::Store, || store.write_all(&keys))? {
            forget_previous(&previous);
            return Err(cannot(store.file(), error));
        }
        before = Some(bytes);
    }
    let text = staged.text.as_bytes();
    let settings_file = staged.settings_file;
    if let Err(error) = step(hook, Point::Settings, || {
        gateway_platform::atomic_replace_private(settings_file, text)
            .map_err(gateway_platform::PlatformError::into_io)
    })? {
        if let Some(bytes) = &before {
            match Store::write_bytes(store.file(), bytes) {
                Ok(()) => forget_previous(&previous),
                // `.previous` stays, so the next start puts it back.
                Err(back) => tracing::error!(
                    "cannot put {} back from {}: {back}",
                    store.file().display(),
                    previous.display()
                ),
            }
        }
        return Err(cannot(settings_file, error));
    }
    // The staged file goes first: while it stays, its keys file and record
    // stay with it, so it reads whole (applying it again changes nothing),
    // and the next start finishes it.
    let next = files::next_file(settings_file);
    let gone = match step(hook, Point::StagedFile, || remove(&next))? {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(
                "the settings edit is applied, but {} could not be deleted: {error}; the next start deletes it",
                next.display()
            );
            false
        }
    };
    let rest = [
        (Point::StagedKeys, store.next_file()),
        (Point::PreviousGone, previous),
    ];
    for (point, path) in rest
        .into_iter()
        .filter(|(point, _)| gone || *point == Point::PreviousGone)
    {
        if let Err(error) = step(hook, point, || remove(&path))? {
            tracing::warn!(
                "the settings edit is applied, but {} could not be deleted: {error}; the next start deletes it",
                path.display()
            );
        }
    }
    // The record of the file the edit was made from goes with it.
    files::drop_lone_base(settings_file);
    Ok(())
}

/// Deletes `.previous` after its step was undone; a failure is logged.
fn forget_previous(previous: &Path) {
    if let Err(error) = remove(previous) {
        tracing::warn!("cannot delete {}: {error}", previous.display());
    }
}

#[cfg(test)]
#[path = "apply-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "apply-effects-tests.rs"]
mod effects_tests;

#[cfg(test)]
#[path = "apply-recover-tests.rs"]
mod recover_tests;

#[cfg(test)]
#[path = "apply-write-tests.rs"]
mod write_tests;
