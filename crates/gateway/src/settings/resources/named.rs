//! Lists of named entries: `[[alias]]`, `[[profile]]`
//! and `[[model]]` (E-1.9, [`super::online_models`]) entries read and changed one at a time, on the settings as a
//! resource route changes them ([`super::current`]: the staged edit, else
//! `gateway.toml`, as `GET /admin/config` shows them). They follow the
//! local model entries' rules:
//!
//! - `POST` adds an entry at the end; a name an entry of the same list
//!   already has is 409 (`alias_exists`, `profile_exists`).
//! - `PUT` replaces one entry whole, `PATCH` merges a patch into it
//!   (RFC 7396). A name in the body other than the entry's is 400: an
//!   entry is never renamed (add a new one and remove the old).
//! - `DELETE` removes the entry; nothing else in the settings names an
//!   alias or a profile (the saved profile selection is
//!   `gateway.state.toml`, which a removal leaves alone, E-1.12). A list
//!   left empty goes.
//! - No such entry is 404 (`alias_not_found`, `profile_not_found`); an
//!   entry the staged edit removes is not in the settings a write changes,
//!   so a write to it is 404 too.
//! - A hand-written list that is not a list of entries is refused (422),
//!   never replaced.
//! - Reads list each entry with `pending`, how it differs from what runs;
//!   an entry gone once applied is listed last as `removed`.
//!
//! Alias names are matched with spaces trimmed and letter case ignored, as
//! S-9.12 compares them; profile names exactly, as S-2.5 does. The routes
//! are `routes`.

use crate::http::error::ApiError;
use crate::http::error::ErrorItem;
use crate::http::error::ErrorType;
use crate::settings::resources::merge_patch;
use crate::settings::stage::review::Change;
use axum::http::StatusCode;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The OpenAPI document's words on a staging write's checks, revision and
/// dry run, shared by the alias and profile writes.
macro_rules! staging_words {
    () => {
        "Every check of stage_config is made and a refusal stages nothing; nothing takes effect until apply_staged_config. \
         Send the revision you read (?revision= or If-Match); with ?dry_run=true it stages nothing and answers the changes the review would then show."
    };
}
pub(in crate::settings) use staging_words;
/// What a removal also takes out of the settings `doc` with the entry
/// `name` (as written): the names of what it took.
pub(in crate::settings) type AlsoRemoves = fn(&mut Map<String, Value>, &str) -> Vec<String>;

/// One kind of named entry.
#[derive(Debug)]
pub(in crate::settings) struct Kind {
    /// The settings' list (`alias`, `profile`).
    pub(in crate::settings) section: &'static str,
    /// What one entry is called in messages.
    pub(in crate::settings) what: &'static str,
    /// The same with its article (`an alias`).
    pub(in crate::settings) one: &'static str,
    /// The 404's code.
    pub(in crate::settings) not_found: crate::http::error::ErrorCode,
    /// The 409's code.
    pub(in crate::settings) exists: crate::http::error::ErrorCode,
    /// Whether names match with spaces trimmed and letter case ignored
    /// (else exactly).
    pub(in crate::settings) loose: bool,
    /// The lists whose entries' names a new entry may not take (409).
    pub(in crate::settings) taken: &'static [&'static str],
    /// Whether one entry is named by `?name=` (else by the path's
    /// `{name}`).
    pub(in crate::settings) by_query: bool,
    /// What else a removal takes out of the settings with the entry (its
    /// names), when anything.
    pub(in crate::settings) also_removes: Option<AlsoRemoves>,
}

/// Aliases.
pub(in crate::settings) const ALIAS: Kind = Kind {
    section: "alias",
    what: "alias",
    one: "an alias",
    not_found: crate::http::error::ErrorCode::AliasNotFound,
    exists: crate::http::error::ErrorCode::AliasExists,
    loose: true,
    taken: &["alias"],
    by_query: false,
    also_removes: None,
};

/// Profiles.
pub(in crate::settings) const PROFILE: Kind = Kind {
    section: "profile",
    what: "profile",
    one: "a profile",
    not_found: crate::http::error::ErrorCode::ProfileNotFound,
    exists: crate::http::error::ErrorCode::ProfileExists,
    loose: false,
    taken: &["profile"],
    by_query: false,
    also_removes: None,
};

/// How an entry differs from what runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "EntryPending")]
pub(in crate::settings) enum Pending {
    /// Not running yet: added once applied.
    Added,
    /// Running with other keys than it will have once applied.
    Changed,
    /// Running, and gone once applied.
    Removed,
}

/// One entry as the settings show it, with how it differs from what runs.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "NamedEntry")]
pub(in crate::settings) struct Item {
    /// The entry's keys: an alias's `name` and `model`, a profile's `name`
    /// and `models`.
    #[serde(flatten)]
    pub(in crate::settings) entry: Map<String, Value>,
    /// How it differs from what runs: added, changed, removed, or null
    /// when it runs as it is.
    pub(in crate::settings) pending: Option<Pending>,
}

impl Kind {
    /// Whether the name `given` names the entry named `written`; loose,
    /// only plain letters' case is ignored, as S-9.12's checks do.
    fn matches(&self, given: &str, written: &str) -> bool {
        if self.loose {
            given.trim().eq_ignore_ascii_case(written.trim())
        } else {
            given == written
        }
    }

    /// 404 for `name`.
    pub(in crate::settings) fn not_found(&self, name: &str) -> ApiError {
        ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            self.not_found,
            format!("there is no {} named {name:?}", self.what),
        )
        .structured()
    }

    /// 409 for `name`, about the body's `name`.
    fn exists(&self, name: &str) -> ApiError {
        let message = format!("{name:?} is already the name of {}", self.one);
        ApiError::new(
            StatusCode::CONFLICT,
            ErrorType::InvalidRequest,
            self.exists,
            message.clone(),
        )
        .with_errors(about_name(message))
    }

    /// 422 `config_write_rejected` (the code of every failed check, S-2.7)
    /// when the settings hold the list as something other than a list of
    /// entries (a hand-written table): a write never replaces it, so it
    /// must be corrected by hand first. About the request
    /// as a whole (pointer `""`): the problem is in the file.
    fn list_of(&self, doc: &Map<String, Value>) -> Result<(), ApiError> {
        match doc.get(self.section) {
            None | Some(Value::Array(_)) => Ok(()),
            Some(_) => Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::ConfigWriteRejected,
                format!(
                    "{section}: a list of entries, each written [[{section}]]; gateway.toml has something else there, so correct it by hand first",
                    section = self.section
                ),
            )
            .structured()),
        }
    }

    /// Where the entry `name` is in `doc`'s list.
    fn index_of(&self, doc: &Map<String, Value>, name: &str) -> Option<usize> {
        doc.get(self.section)?.as_array()?.iter().position(|entry| {
            entry
                .as_object()
                .and_then(name_of)
                .is_some_and(|written| self.matches(name, written))
        })
    }

    /// The entry `name` of `doc`, and where it is.
    fn entry_mut<'a>(
        &self,
        doc: &'a mut Map<String, Value>,
        name: &str,
    ) -> Result<(usize, &'a mut Value), ApiError> {
        self.list_of(doc)?;
        let at = self
            .index_of(doc, name)
            .ok_or_else(|| self.not_found(name))?;
        let entry = doc
            .get_mut(self.section)
            .and_then(Value::as_array_mut)
            .and_then(|list| list.get_mut(at))
            .ok_or_else(|| self.not_found(name))?;
        Ok((at, entry))
    }

    /// Refuses a `name` sent for the entry written `written` that is not
    /// its own: `null_is_absent` for a `PUT`, where a null
    /// key is one left out.
    fn same_name(
        &self,
        sent: Option<&Value>,
        written: &str,
        null_is_absent: bool,
    ) -> Result<(), ApiError> {
        match sent {
            None => Ok(()),
            Some(Value::Null) if null_is_absent => Ok(()),
            Some(Value::String(given)) if self.matches(given, written) => Ok(()),
            Some(other) => Err(bad_name(format!(
                "the body names {other}, not the {what} {written:?} {named}: an entry cannot be renamed; add a new one and remove this one",
                what = self.what,
                named = if self.by_query {
                    "?name= names"
                } else {
                    "the path names"
                }
            ))),
        }
    }

    /// Whether an entry of one of the lists [`Kind::taken`] names is
    /// named `name`.
    fn is_taken(&self, doc: &Map<String, Value>, name: &str) -> bool {
        self.taken.iter().any(|list| {
            doc.get(*list)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object)
                .filter_map(name_of)
                .any(|written| self.matches(name, written))
        })
    }
}

/// The one problem `message`, about the body's `name`.
fn about_name(message: String) -> Vec<ErrorItem> {
    vec![ErrorItem::new("/name".to_owned(), message, None)]
}

/// 400 `malformed_request` about the body's `name`.
fn bad_name(message: String) -> ApiError {
    ApiError::malformed(message.clone()).with_errors(about_name(message))
}

/// The entry's name, when it has one.
fn name_of(entry: &Map<String, Value>) -> Option<&str> {
    entry.get("name").and_then(Value::as_str)
}

/// The entries of `kind`'s list in `doc`.
fn entries<'a>(kind: &Kind, doc: &'a Map<String, Value>) -> Vec<&'a Map<String, Value>> {
    doc.get(kind.section)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .collect()
}

/// Adds the entry `sent` at the end of `kind`'s list in `doc` (`POST`).
/// Where it now is.
///
/// # Errors
///
/// 400 `malformed_request` when `sent` has no `name` text; 409 when an
/// entry of the list has it; 422 when the list is not a list.
pub(in crate::settings) fn add(
    kind: &Kind,
    doc: &mut Map<String, Value>,
    sent: Map<String, Value>,
) -> Result<usize, ApiError> {
    let Some(name) = sent.get("name").and_then(Value::as_str).map(str::to_owned) else {
        return Err(bad_name(format!(
            "the {} needs its name as text, in name",
            kind.what
        )));
    };
    kind.list_of(doc)?;
    if kind.is_taken(doc, &name) {
        return Err(kind.exists(&name));
    }
    let mut list = match doc.remove(kind.section) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    list.push(Value::Object(sent));
    let at = list.len() - 1;
    doc.insert(kind.section.to_owned(), Value::Array(list));
    Ok(at)
}

/// Replaces the entry `name` of `doc` with `sent` (`PUT`), its name kept
/// as written. Where it is.
///
/// # Errors
///
/// 404; 400 `malformed_request` for another name; 422 when the list is
/// not a list.
pub(in crate::settings) fn replace(
    kind: &Kind,
    doc: &mut Map<String, Value>,
    name: &str,
    mut sent: Map<String, Value>,
) -> Result<usize, ApiError> {
    let (at, entry) = kind.entry_mut(doc, name)?;
    let written = entry
        .as_object()
        .and_then(name_of)
        .unwrap_or(name)
        .to_owned();
    kind.same_name(sent.get("name"), &written, true)?;
    sent.insert("name".to_owned(), json!(written));
    *entry = Value::Object(sent);
    Ok(at)
}

/// Merges `patch` into the entry `name` of `doc` (`PATCH`, RFC 7396).
/// Where it is.
///
/// # Errors
///
/// 404; 400 `malformed_request` for another name (null included); 422
/// when the list is not a list.
pub(in crate::settings) fn patch(
    kind: &Kind,
    doc: &mut Map<String, Value>,
    name: &str,
    patch: &Value,
) -> Result<usize, ApiError> {
    let (at, entry) = kind.entry_mut(doc, name)?;
    let written = entry
        .as_object()
        .and_then(name_of)
        .unwrap_or(name)
        .to_owned();
    kind.same_name(patch.get("name"), &written, false)?;
    merge_patch(entry, patch);
    // Its own name in another spelling is accepted, never written: a
    // patch does not rename.
    if let Some(entry) = entry.as_object_mut() {
        entry.insert("name".to_owned(), json!(written));
    }
    Ok(at)
}

/// Removes the entry `name` from `doc` (`DELETE`); a list left empty goes.
/// The entry's name as written.
///
/// # Errors
///
/// 404; 422 when the list is not a list.
pub(in crate::settings) fn remove(
    kind: &Kind,
    doc: &mut Map<String, Value>,
    name: &str,
) -> Result<String, ApiError> {
    let (at, entry) = kind.entry_mut(doc, name)?;
    let written = entry
        .as_object()
        .and_then(name_of)
        .unwrap_or(name)
        .to_owned();
    if let Some(list) = doc.get_mut(kind.section).and_then(Value::as_array_mut) {
        list.remove(at);
        if list.is_empty() {
            doc.remove(kind.section);
        }
    }
    Ok(written)
}

/// How the entry named `name` (as written) of the settings as they will
/// be differs from `ran`, the entries running, with the rows `rows` from
/// what runs to them (each entry labelled by its name as written).
fn pending_of(
    kind: &Kind,
    name: Option<&str>,
    ran: &[&Map<String, Value>],
    rows: &[Change],
) -> Option<Pending> {
    let name = name?;
    if !ran.iter().any(|entry| name_of(entry) == Some(name)) {
        return Some(Pending::Added);
    }
    rows.iter()
        .any(|row| {
            row.segments.len() > 2
                && row
                    .segments
                    .first()
                    .is_some_and(|piece| piece == kind.section)
                && row.segments.get(1).is_some_and(|piece| piece == name)
        })
        .then_some(Pending::Changed)
}

/// `kind`'s entries of `current` (the settings as they will be) in file
/// order, each with how it differs from `running` (the settings as they
/// run, both as `GET /admin/config` shows them), given the rows `rows`
/// from one to the other; then those only `running` has, as `removed`.
pub(in crate::settings) fn listing(
    kind: &Kind,
    current: &Map<String, Value>,
    running: &Map<String, Value>,
    rows: &[Change],
) -> Vec<Item> {
    let (now, ran) = (entries(kind, current), entries(kind, running));
    let mut items: Vec<Item> = now
        .iter()
        .map(|entry| Item {
            entry: (*entry).clone(),
            pending: pending_of(kind, name_of(entry), &ran, rows),
        })
        .collect();
    let gone = ran.iter().filter(|entry| {
        let name = name_of(entry);
        name.is_some() && !now.iter().any(|kept| name_of(kept) == name)
    });
    items.extend(gone.map(|entry| Item {
        entry: (*entry).clone(),
        pending: Some(Pending::Removed),
    }));
    items
}

/// The entry `name`, as [`listing`] gives it, and as it runs (none when
/// it does not); an entry gone once applied can still be read. `None`
/// when neither has it.
pub(in crate::settings) fn one(
    kind: &Kind,
    current: &Map<String, Value>,
    running: &Map<String, Value>,
    rows: &[Change],
    name: &str,
) -> Option<(Item, Option<Map<String, Value>>)> {
    let named = |entry: &&&Map<String, Value>| {
        name_of(entry).is_some_and(|written| kind.matches(name, written))
    };
    let ran = entries(kind, running);
    let runs = ran.iter().find(named).map(|entry| (*entry).clone());
    let now = entries(kind, current);
    if let Some(entry) = now.iter().find(named) {
        let item = Item {
            entry: (*entry).clone(),
            pending: pending_of(kind, name_of(entry), &ran, rows),
        };
        return Some((item, runs));
    }
    let runs = runs?;
    let item = Item {
        entry: runs.clone(),
        pending: Some(Pending::Removed),
    };
    Some((item, Some(runs)))
}

use crate::http::body::read_json;
use crate::http::registry::Params;
use crate::settings::resources::ResourceState;
use crate::settings::resources::asked;
use crate::settings::resources::body_of;
use crate::settings::resources::current;
use crate::settings::resources::object_body;
use crate::settings::resources::routes::name_in_query;
use crate::settings::stage::DryRunAnswer;
use crate::settings::stage::review;
use crate::settings::stage::review::By;
use crate::settings::stage::routes::Done;
use crate::settings::stage::routes::Failed;
use crate::settings::stage::routes::Outcome;
use crate::settings::stage::routes::late;
use crate::settings::stage::routes::not_set_up;
use crate::settings::stage::routes::pending_error;
use crate::settings::stage::routes::server_error;
use crate::settings::stage::routes::staging_write;
use crate::settings::stage::routes::texts;
use crate::settings::view as config;
use crate::settings::view::Staging;
use crate::settings::view::View;
use axum::extract::Request;
use axum::response::Response;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;
/// How long a read may take, waiting for an edit included.
const DISK_WAIT: Duration = Duration::from_secs(10);

/// The answer a route gives instead, when a read or write cannot go on
/// (boxed: an answer is large).
pub(in crate::settings) type Instead = Box<Response>;

/// `error` as the answer to give instead.
fn boxed(error: ApiError) -> Instead {
    Box::new(error.into_response())
}

/// The settings as they read now: the revision first, then the content.
struct Now {
    /// The revision.
    revision: String,
    /// The settings as they will be (the staged edit, else the file).
    current: Map<String, Value>,
    /// The settings file running.
    running: Map<String, Value>,
    /// The rows from what runs to `current`.
    rows: Vec<Change>,
}

/// The settings as they read now, with the profile `running_profile`
/// running; why, when a file cannot be read.
fn now(view: &View, staging: &Staging, running_profile: Option<&str>) -> Result<Now, String> {
    let revision = view.revision();
    let current = current(view.settings_file(), &staging.store)?;
    let rows = review::rows_now(view, staging, running_profile)?;
    let live = staging.live.get();
    let running = config::object(live.written.table(), &|text| text.to_owned());
    Ok(Now {
        revision,
        current,
        running,
        rows,
    })
}

/// The entry's name in the path of `request` (its `{name}` piece),
/// decoded per RFC 3986.
///
/// # Errors
///
/// 400 `malformed_request` when it is not UTF-8 once decoded.
fn name_in_path(request: &Request) -> Result<String, ApiError> {
    match request.extensions().get::<Params>() {
        Some(params) => params.decoded("name").ok_or_else(|| {
            ApiError::malformed("the name in the path is not valid text").structured()
        }),
        None => Ok(String::new()),
    }
}

#[cfg(test)]
fn decoded(raw: &str) -> Result<String, ApiError> {
    gateway_platform::percent_decode(raw)
        .ok_or_else(|| ApiError::malformed("the name in the path is not valid text").structured())
}

/// The settings as they read now, under the edit lock within the read's
/// time limit, a hand edit noticed first.
///
/// # Errors
///
/// The answer to give instead: 500 or 503 when the settings cannot be
/// read (in time).
async fn read_now<S: ResourceState>(gate: &Arc<S>, kind: &'static Kind) -> Result<Now, Instead> {
    let view = Arc::clone(gate.view());
    let Some(staging) = view.staging().cloned() else {
        return Err(Box::new(not_set_up()));
    };
    let running_profile = gate.profiles().running().map(str::to_owned);
    let work = {
        let view = Arc::clone(&view);
        move || {
            view.notice_hand_edits();
            now(&view, &staging, running_profile.as_deref())
        }
    };
    match view.edits().run(DISK_WAIT, work).await {
        Ok(Ok(read)) => Ok(read),
        Ok(Err(reason)) => Err(Box::new(pending_error(&reason))),
        Err(why) => Err(Box::new(late(
            &format!("reading the {} entries", kind.what),
            &why,
        ))),
    }
}

/// Every entry of `kind` as [`listing`] gives them, with the revision.
///
/// # Errors
///
/// The answer to give instead ([`read_now`]).
pub(in crate::settings) async fn read_all<S: ResourceState>(
    gate: &Arc<S>,
    kind: &'static Kind,
) -> Result<(String, Vec<Item>), Instead> {
    let read = read_now(gate, kind).await?;
    let items = listing(kind, &read.current, &read.running, &read.rows);
    Ok((read.revision, items))
}

/// The entry of `kind` the path of `request` names, as [`one`] gives it
/// (with how it runs), and the revision.
///
/// # Errors
///
/// The answer to give instead: 400 for a name that is not text, 404 for
/// no such entry, or [`read_now`]'s.
pub(in crate::settings) async fn read_one<S: ResourceState>(
    gate: &Arc<S>,
    kind: &'static Kind,
    request: Request,
) -> Result<(String, Item, Option<Map<String, Value>>), Instead> {
    let name = name_in_path(&request).map_err(boxed)?;
    drop(request);
    read_named(gate, kind, name).await
}

/// The entry of `kind` named `name`, as [`read_one`] gives it.
///
/// # Errors
///
/// As [`read_one`]'s.
pub(in crate::settings) async fn read_named<S: ResourceState>(
    gate: &Arc<S>,
    kind: &'static Kind,
    name: String,
) -> Result<(String, Item, Option<Map<String, Value>>), Instead> {
    let read = read_now(gate, kind).await?;
    match one(kind, &read.current, &read.running, &read.rows, &name) {
        Some((item, running)) => Ok((read.revision, item, running)),
        None => Err(boxed(kind.not_found(&name))),
    }
}

/// What a write does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) enum How {
    /// `POST`: adds an entry.
    Add,
    /// `PUT`: replaces one whole.
    Replace,
    /// `PATCH`: a merge patch into one.
    Patch,
    /// `DELETE`: removes one.
    Remove,
}

/// What a write did.
pub(in crate::settings) enum Wrote {
    /// The entry is staged (`POST`, `PUT`, `PATCH`).
    Staged {
        /// Each staged file written.
        staged: Vec<String>,
        /// The revision after the write.
        revision: String,
        /// The entry as staged.
        item: Item,
    },
    /// The entry's removal is staged.
    Removed {
        /// Each staged file written.
        staged: Vec<String>,
        /// The revision after the write.
        revision: String,
        /// The entry's name as it was written.
        name: String,
        /// What was removed with it ([`Kind::also_removes`]).
        also: Vec<String>,
    },
    /// A dry run: nothing is staged.
    DryRun(DryRunAnswer),
}

/// 500 `config_read_error` when the settings cannot be read for a write.
fn read_error(kind: &Kind, reason: &str) -> ApiError {
    tracing::error!(
        "the settings cannot be read for a write to the {} entries: {reason}",
        kind.what
    );
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        crate::http::error::ErrorCode::ConfigReadError,
        "the settings file cannot be read; the Gateway's log says why",
    )
}

/// What a write found under the edit lock, for its answer.
#[derive(Default)]
struct Found {
    /// Where the entry is in the list staged (for a refusal's pointers).
    at: OnceLock<usize>,
    /// The name of the entry a removal removed, as written, and what it
    /// removed with it.
    removed: OnceLock<(String, Vec<String>)>,
}

/// The entry's name a write of `kind` is about: the path's (`given`), or
/// for a kind named by `?name=`, that (`asked`); for `POST`, the body's
/// (`sent`).
///
/// # Errors
///
/// 400 `malformed_request`: `?name=` on a `POST`, or none on the others.
fn named(
    kind: &Kind,
    how: How,
    given: Option<String>,
    sent: &Map<String, Value>,
) -> Result<String, ApiError> {
    match (how, given) {
        (How::Add, Some(_)) if kind.by_query => Err(ApiError::malformed(format!(
            "a new {} takes its name in the body, not ?name=",
            kind.what
        ))),
        (How::Add, _) => Ok(sent
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()),
        (_, Some(name)) => Ok(name),
        (_, None) => Err(ApiError::malformed(format!(
            "?name= must name the {}",
            kind.what
        ))),
    }
}

/// A write of `kind`: the name (from the path, or the body for
/// `POST`), the revision and the body checked first, then staged as every
/// staging write is.
///
/// # Errors
///
/// The answer to give instead: every refusal, a refusal's pointers into
/// the entry sent.
pub(in crate::settings) async fn write<S: ResourceState>(
    gate: &Arc<S>,
    request: Request,
    kind: &'static Kind,
    how: How,
) -> Result<Wrote, Instead> {
    let given = if kind.by_query {
        name_in_query(request.uri().query().unwrap_or_default()).map_err(boxed)?
    } else if how == How::Add {
        None
    } else {
        Some(name_in_path(&request).map_err(boxed)?)
    };
    let (parts, body) = request.into_parts();
    let caller = By::of(&parts.extensions);
    let asked = asked(&parts).map_err(|error| boxed(error.structured()))?;
    let sent = if how == How::Remove {
        Ok(Map::new())
    } else {
        match read_json(&parts, body).await {
            Ok(bytes) => object_body(&bytes, &format!("the {} entry's keys", kind.what)),
            Err(error) => Err(error),
        }
    };
    let sent = sent.map_err(|error| boxed(error.structured()))?;
    let name = named(kind, how, given, &sent).map_err(|error| boxed(error.structured()))?;
    let found = Arc::new(Found::default());
    let make = {
        let (found, name) = (Arc::clone(&found), name.clone());
        move |view: &View, staging: &Staging| {
            let mut doc = current(view.settings_file(), &staging.store)
                .map_err(|why| read_error(kind, &why))?;
            match how {
                How::Add => {
                    let _ = found.at.set(add(kind, &mut doc, sent)?);
                }
                How::Replace => {
                    let _ = found.at.set(replace(kind, &mut doc, &name, sent)?);
                }
                How::Patch => {
                    let changes = Value::Object(sent);
                    let _ = found.at.set(patch(kind, &mut doc, &name, &changes)?);
                }
                How::Remove => {
                    let written = remove(kind, &mut doc, &name)?;
                    let also = kind
                        .also_removes
                        .map_or_else(Vec::new, |also| also(&mut doc, &written));
                    let _ = found.removed.set((written, also));
                }
            }
            Ok(body_of(&doc))
        }
    };
    let after = move |view: &View, staging: &Staging, running: Option<&str>| {
        let read = now(view, staging, running)?;
        Ok::<_, String>(
            one(kind, &read.current, &read.running, &read.rows, &name).map(|(item, _)| item),
        )
    };
    let done = staging_write(gate, (asked, caller), make, after).await;
    wrote(kind, done, &found)
}

/// What the write that ended as `done` did, with what it found under the
/// edit lock; a refusal points into the entry sent.
fn wrote(
    kind: &Kind,
    done: Result<Done<Result<Option<Item>, String>>, Failed>,
    found: &Found,
) -> Result<Wrote, Instead> {
    match done {
        Ok(Done {
            outcome: Outcome::DryRun(run),
            revision,
            ..
        }) => Ok(Wrote::DryRun(DryRunAnswer {
            dry_run: true,
            revision,
            changes: run.changes,
            restart_required: run.restart_required,
            imported: None,
        })),
        Ok(Done {
            outcome: Outcome::Staged(staged, _),
            revision,
            after,
        }) => {
            tracing::info!("staged an edit of the {} entries", kind.what);
            let staged = texts(staged);
            match (found.removed.get(), after) {
                (Some((name, also)), _) => Ok(Wrote::Removed {
                    staged,
                    revision,
                    name: name.clone(),
                    also: also.clone(),
                }),
                (None, Some(Err(reason))) => Err(Box::new(pending_error(&reason))),
                (None, Some(Ok(Some(item)))) => Ok(Wrote::Staged {
                    staged,
                    revision,
                    item,
                }),
                _ => Err(Box::new(server_error(
                    crate::http::error::ErrorCode::ConfigWriteError,
                    &format!(
                        "a write to the {} entries staged without its answer",
                        kind.what
                    ),
                    format!("the edit was staged; read the {} entries again", kind.what),
                ))),
            }
        }
        Err(failed) => {
            // A removal sends no entry: every problem is about the request
            // as a whole (`""`, decision 414); `\0` starts no pointer.
            let from = found.at.get().map_or_else(
                || "\0".to_owned(),
                |at| super::pointer(&format!("{}.{at}", kind.section)),
            );
            Err(Box::new(failed.repointed(&from).into_response()))
        }
    }
}

#[cfg(test)]
#[path = "named-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "named-routes-tests.rs"]
mod routes_tests;
