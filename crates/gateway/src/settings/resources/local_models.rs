//! Local model entries: the
//! `[[local_model]]` entries read and changed one at a time, on the
//! settings as a resource route changes them ([`super::current`]: the
//! staged edit, else `gateway.toml`, as `GET /admin/config` shows them).
//!
//! - `POST` adds an entry at the end; a name already used by any model
//!   entry (`[[local_model]]`, `[[model]]` or `[[stt_model]]`, exactly as
//!   written) is 409 `local_model_exists`. A model found on disk with no
//!   entry (named exactly) gets S-2.7's three defaults unless they are
//!   sent, and its `source` when none is ([`OnDisk`]).
//! - `PUT` replaces one entry whole, `PATCH` merges a patch into it
//!   (RFC 7396). A name in the body other than the entry's is 400: an entry
//!   is never renamed. A `PUT` that leaves out `env` keeps it (only a hand
//!   edit changes it, decision 417).
//! - `DELETE` removes the entry, its name from every profile's `models`
//!   and every alias pointing at it (its `model` matched exactly, spaces
//!   trimmed, S-9.12); anything else it would leave broken is refused by
//!   the normal checks. A list of entries left empty goes.
//! - No such entry is 404 `local_model_not_found`.
//! - Reads list each entry with `pending`, how it differs from what runs;
//!   an entry gone once applied is listed last as `removed`.
//!
//! The routes are `routes`.

use crate::http::error::ApiError;
use crate::http::error::ErrorItem;
use crate::http::error::ErrorType;
pub(in crate::settings) use crate::library::target::OnDisk;
use crate::settings::resources::merge_patch;
use crate::settings::stage::review::Change;
use axum::http::StatusCode;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The settings' list of local model entries.
pub(in crate::settings) const SECTION: &str = "local_model";

/// The lists whose entries' names are model names.
pub(in crate::settings) const MODEL_LISTS: &[&str] = &["local_model", "model", "stt_model"];

/// How an entry differs from what runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "LocalModelPending")]
pub(in crate::settings) enum Pending {
    /// Not running yet: added once applied.
    Added,
    /// Running with other settings than it will have once applied.
    Changed,
    /// Running, and gone once applied.
    Removed,
}

/// One entry as the settings show it (`env` values as `"***"`, references
/// as written), with how it differs from what runs.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LocalModelEntry")]
pub(in crate::settings) struct Item {
    /// The entry's keys.
    #[serde(flatten)]
    pub(in crate::settings) entry: Map<String, Value>,
    /// How it differs from what runs: added, changed, removed, or null
    /// when it runs as it is.
    pub(in crate::settings) pending: Option<Pending>,
}

/// What removing an entry removed with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "LocalModelRemoved")]
pub(in crate::settings) struct Removed {
    /// The entry's name.
    pub(in crate::settings) local_model: String,
    /// The profiles whose `models` named it.
    pub(in crate::settings) profiles: Vec<String>,
    /// The aliases that pointed at it, removed.
    pub(in crate::settings) aliases: Vec<String>,
}

/// 404 `local_model_not_found` for `name`.
pub(in crate::settings) fn not_found(name: &str) -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::LocalModelNotFound,
        format!("there is no local model entry named {name:?}"),
    )
    .structured()
}

/// 409 `local_model_exists` for `name`.
pub(in crate::settings) fn exists(name: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::LocalModelExists,
        format!("{name:?} is already the name of a model entry"),
    )
    .structured()
}

/// 422 `config_write_rejected` (the code of every failed check, S-2.7)
/// when the settings hold `local_model` as something other than a list
/// of entries (a hand-written `[local_model]` table): a write never drops
/// it, so it must be corrected by hand first. About the request as a whole
/// (pointer `""`): the problem is in the file, not in the body.
pub(in crate::settings) fn list_of(doc: &Map<String, Value>) -> Result<(), ApiError> {
    match doc.get(SECTION) {
        None | Some(Value::Array(_)) => Ok(()),
        Some(_) => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::ConfigWriteRejected,
            "local_model: a list of entries, each written [[local_model]]; gateway.toml has something else there, so correct it by hand first",
        )
        .structured()),
    }
}

/// 400 `malformed_request` about the body's `name`.
pub(in crate::settings) fn bad_name(message: String) -> ApiError {
    ApiError::malformed(message.clone()).with_errors(vec![ErrorItem::new(
        "/name".to_owned(),
        message,
        None,
    )])
}

/// The entry's name, when it has one.
pub(in crate::settings) fn name_of(entry: &Map<String, Value>) -> Option<&str> {
    entry.get("name").and_then(Value::as_str)
}

/// The entries of the list `section` in `doc`.
pub(in crate::settings) fn entries<'a>(
    doc: &'a Map<String, Value>,
    section: &str,
) -> Vec<&'a Map<String, Value>> {
    doc.get(section)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .collect()
}

/// Where the local model entry `name` is in `doc`'s list (its place, as a
/// refusal's pointer gives it).
pub(in crate::settings) fn index_of(doc: &Map<String, Value>, name: &str) -> Option<usize> {
    doc.get(SECTION)?
        .as_array()?
        .iter()
        .position(|entry| entry.as_object().and_then(name_of) == Some(name))
}

/// The local model entry `name` of `doc`, and where it is.
pub(in crate::settings) fn entry_mut<'a>(
    doc: &'a mut Map<String, Value>,
    name: &str,
) -> Result<(usize, &'a mut Value), ApiError> {
    list_of(doc)?;
    let at = index_of(doc, name).ok_or_else(|| not_found(name))?;
    let entry = doc
        .get_mut(SECTION)
        .and_then(Value::as_array_mut)
        .and_then(|list| list.get_mut(at))
        .ok_or_else(|| not_found(name))?;
    Ok((at, entry))
}

/// Adds the entry `sent` at the end of `doc`'s local models (`POST`); a
/// model found on disk (`on_disk`) gets S-2.7's three defaults and its
/// source unless sent (null counts as not sent). Where it now is.
///
/// # Errors
///
/// 400 `malformed_request` when `sent` has no `name` text; 409
/// `local_model_exists` when a model entry has it.
pub(in crate::settings) fn add(
    doc: &mut Map<String, Value>,
    mut sent: Map<String, Value>,
    on_disk: Option<&OnDisk>,
) -> Result<usize, ApiError> {
    let Some(name) = sent.get("name").and_then(Value::as_str).map(str::to_owned) else {
        return Err(bad_name(
            "the entry needs its name as text, in name".to_owned(),
        ));
    };
    list_of(doc)?;
    let used = MODEL_LISTS.iter().any(|section| {
        entries(doc, section)
            .iter()
            .any(|entry| name_of(entry) == Some(&name))
    });
    if used {
        return Err(exists(&name));
    }
    if let Some(found) = on_disk {
        let memory = crate::settings::FIRST_RUN_MEMORY_FORMAT;
        let mut defaults = vec![
            ("context", json!(crate::library::FOUND_CONTEXT)),
            ("cache_type_k", json!(memory)),
            ("cache_type_v", json!(memory)),
        ];
        if let Some(source) = &found.source {
            defaults.insert(0, ("source", json!(source)));
        }
        for (key, value) in defaults {
            if sent.get(key).is_none_or(Value::is_null) {
                sent.insert(key.to_owned(), value);
            }
        }
    }
    let mut list = match doc.remove(SECTION) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    list.push(Value::Object(sent));
    let at = list.len() - 1;
    doc.insert(SECTION.to_owned(), Value::Array(list));
    Ok(at)
}

/// Refuses a `name` sent for the entry `name` that is not its own: an entry
/// is never renamed. `null_is_absent` for a `PUT`, where a
/// null key is one left out.
pub(in crate::settings) fn same_name(
    sent: Option<&Value>,
    name: &str,
    null_is_absent: bool,
) -> Result<(), ApiError> {
    match sent {
        None => Ok(()),
        Some(Value::Null) if null_is_absent => Ok(()),
        Some(Value::String(given)) if given == name => Ok(()),
        Some(other) => Err(bad_name(format!(
            "the body names {other}, not {name:?} as ?name= does: an entry cannot be renamed; add a new one and remove this one"
        ))),
    }
}

/// Replaces the local model entry `name` of `doc` with `sent` (`PUT`): its
/// name kept, and its `env` when `sent` leaves it out. Where it is.
///
/// # Errors
///
/// 404 `local_model_not_found`; 400 `malformed_request` for another name.
pub(in crate::settings) fn replace(
    doc: &mut Map<String, Value>,
    name: &str,
    mut sent: Map<String, Value>,
) -> Result<usize, ApiError> {
    let (at, entry) = entry_mut(doc, name)?;
    same_name(sent.get("name"), name, true)?;
    sent.insert("name".to_owned(), json!(name));
    if !sent.contains_key("env")
        && let Some(env) = entry.get("env")
    {
        sent.insert("env".to_owned(), env.clone());
    }
    *entry = Value::Object(sent);
    Ok(at)
}

/// Merges `patch` into the local model entry `name` of `doc` (`PATCH`,
/// RFC 7396). Where it is.
///
/// # Errors
///
/// 404 `local_model_not_found`; 400 `malformed_request` for another name
/// (null included).
pub(in crate::settings) fn patch(
    doc: &mut Map<String, Value>,
    name: &str,
    patch: &Value,
) -> Result<usize, ApiError> {
    let (at, entry) = entry_mut(doc, name)?;
    same_name(patch.get("name"), name, false)?;
    merge_patch(entry, patch);
    Ok(at)
}

/// Removes the local model entry `name` from `doc` (`DELETE`), with its
/// name from every profile's `models` and every alias whose `model`,
/// spaces trimmed, is exactly it. A list of entries left empty goes.
///
/// # Errors
///
/// 404 `local_model_not_found`.
pub(in crate::settings) fn remove(
    doc: &mut Map<String, Value>,
    name: &str,
) -> Result<Removed, ApiError> {
    let (at, _) = entry_mut(doc, name)?;
    if let Some(list) = doc.get_mut(SECTION).and_then(Value::as_array_mut) {
        list.remove(at);
        if list.is_empty() {
            doc.remove(SECTION);
        }
    }
    let profiles = drop_from_profiles(doc, name);
    let mut aliases = Vec::new();
    if let Some(Value::Array(items)) = doc.get_mut("alias") {
        items.retain(|alias| {
            let points = alias.get("model").and_then(Value::as_str).map(str::trim) == Some(name);
            if points {
                let named = alias.get("name").and_then(Value::as_str);
                aliases.push(named.unwrap_or_default().trim().to_owned());
            }
            !points
        });
        if items.is_empty() {
            doc.remove("alias");
        }
    }
    Ok(Removed {
        local_model: name.to_owned(),
        profiles,
        aliases,
    })
}

/// Removes the model `name` (exactly) from every profile's `models` in
/// `doc`, for local and live transcription models: the
/// names of the profiles changed.
pub(in crate::settings) fn drop_from_profiles(
    doc: &mut Map<String, Value>,
    name: &str,
) -> Vec<String> {
    let mut profiles = Vec::new();
    if let Some(Value::Array(items)) = doc.get_mut("profile") {
        for profile in items.iter_mut().filter_map(Value::as_object_mut) {
            let Some(Value::Array(models)) = profile.get_mut("models") else {
                continue;
            };
            let before = models.len();
            models.retain(|model| model.as_str() != Some(name));
            if models.len() != before {
                profiles.push(name_of(profile).unwrap_or_default().to_owned());
            }
        }
    }
    profiles
}

/// How the entry `name` of the settings as they will be differs from
/// `ran`, the entries running, with the rows `rows` from what runs to them.
pub(in crate::settings) fn pending_of(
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
                && row.segments.first().is_some_and(|piece| piece == SECTION)
                && row.segments.get(1).is_some_and(|piece| piece == name)
        })
        .then_some(Pending::Changed)
}

/// The local model entries of `current` (the settings as they will be) in
/// file order, each with how it differs from `running` (the settings as
/// they run, both as `GET /admin/config` shows them), given the rows
/// `rows` from one to the other; then those only `running` has, as
/// `removed`.
pub(in crate::settings) fn listing(
    current: &Map<String, Value>,
    running: &Map<String, Value>,
    rows: &[Change],
) -> Vec<Item> {
    let (now, ran) = (entries(current, SECTION), entries(running, SECTION));
    let mut items: Vec<Item> = now
        .iter()
        .map(|entry| Item {
            entry: (*entry).clone(),
            pending: pending_of(name_of(entry), &ran, rows),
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

/// The local model entry `name`, as [`listing`] gives it, and as it runs
/// (none when it does not); an entry gone once applied can still be read.
/// `None` when neither has it.
pub(in crate::settings) fn one(
    current: &Map<String, Value>,
    running: &Map<String, Value>,
    rows: &[Change],
    name: &str,
) -> Option<(Item, Option<Map<String, Value>>)> {
    let ran = entries(running, SECTION);
    let runs = ran
        .iter()
        .find(|entry| name_of(entry) == Some(name))
        .map(|entry| (*entry).clone());
    let now = entries(current, SECTION);
    if let Some(entry) = now.iter().find(|entry| name_of(entry) == Some(name)) {
        let item = Item {
            entry: (*entry).clone(),
            pending: pending_of(Some(name), &ran, rows),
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

use crate::settings::resources::resource_dtos;
resource_dtos! {
    /// An entry, or a merge patch of one, sent to a write, for the OpenAPI
    /// document only: the routes read the body themselves.
    values pub(in crate::settings) EntryValues(
        "LocalModelValues",
        "A [[local_model]] entry's keys, as get_config's config has them (name, source, load settings, sampling defaults, companions)."
    );
    /// The list.
    list pub(in crate::settings) ListAnswer("LocalModels") {
        /// The entries in file order, then those the staged edit removes.
        pub(in crate::settings) local_models: Vec<Item>,
    }
    /// One entry.
    one pub(in crate::settings) OneAnswer("LocalModel") {
        /// The entry as it will be once applied.
        pub(in crate::settings) local_model: Item,
        /// The entry as in effect now; null when it does not run.
        running: Option<Map<String, Value>>,
    }
    /// A read's answers.
    read pub(in crate::settings) ReadAnswer("LocalModelsRead", ListAnswer, /// The one `?name=` names.
        OneAnswer);
    /// A write's answer.
    staged pub(in crate::settings) StagedAnswer("LocalModelStaged") {
        /// The entry as staged.
        pub(in crate::settings) local_model: Item,
    }
    /// A removal's answer.
    staged pub(in crate::settings) RemovedAnswer("LocalModelRemovedStaged") {
        /// The entry removed, the profiles changed and the aliases removed.
        pub(in crate::settings) removed: Removed,
    }
    /// A write's answers, for the OpenAPI document only.
    result pub(in crate::settings) WriteResult("LocalModelWriteResult", /// The entry is staged.
        Staged(StagedAnswer));
    /// A removal's answers, for the OpenAPI document only.
    result pub(in crate::settings) RemoveResult("LocalModelRemoveResult", /// The removal is staged.
        Removed(RemovedAnswer));
}

use crate::http::body::read_json;
use crate::settings::resources::ResourceState;
use crate::settings::resources::asked;
use crate::settings::resources::body_of;
use crate::settings::resources::current;
use crate::settings::resources::object_body;
use crate::settings::resources::routes::name_asked;
use crate::settings::resources::routes::now;
use crate::settings::stage::DryRunAnswer;
use crate::settings::stage::review::By;
use crate::settings::stage::routes::Done;
use crate::settings::stage::routes::Failed;
use crate::settings::stage::routes::Outcome;
use crate::settings::stage::routes::ok;
use crate::settings::stage::routes::pending_error;
use crate::settings::stage::routes::server_error;
use crate::settings::stage::routes::staging_write;
use crate::settings::stage::routes::texts;
use crate::settings::view::Staging;
use crate::settings::view::View;
use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use std::sync::Arc;
use std::sync::OnceLock;
/// What a write does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// `POST`: adds an entry.
    Add,
    /// `PUT`: replaces one whole.
    Replace,
    /// `PATCH`: a merge patch into one.
    Patch,
    /// `DELETE`: removes one.
    Remove,
}

/// `POST /admin/local-models`.
pub(in crate::settings) fn post_model<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Add))
}

/// `PUT /admin/local-models?name=`.
pub(in crate::settings) fn put_model<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Replace))
}

/// `PATCH /admin/local-models?name=`.
pub(in crate::settings) fn patch_model<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Patch))
}

/// `DELETE /admin/local-models?name=`.
pub(in crate::settings) fn delete_model<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Remove))
}

/// The entry's name a write is about, from `?name=` (or, for `POST`, the
/// body `sent`).
///
/// # Errors
///
/// 400 `malformed_request`: `?name=` on a `POST`, or none on the others.
fn named(how: How, given: Option<String>, sent: &Map<String, Value>) -> Result<String, ApiError> {
    match (how, given) {
        (How::Add, Some(_)) => Err(ApiError::malformed(
            "add_local_model takes the entry's name in the body, not ?name=",
        )),
        (How::Add, None) => Ok(sent
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()),
        (_, Some(name)) => Ok(name),
        (_, None) => Err(ApiError::malformed(
            "?name= must name the local model entry",
        )),
    }
}

/// 500 `config_read_error` when the settings cannot be read for a write.
fn read_error(reason: &str) -> ApiError {
    tracing::error!("the settings cannot be read for a local model write: {reason}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        crate::http::error::ErrorCode::ConfigReadError,
        "the settings file cannot be read; the Gateway's log says why",
    )
}

/// 500 when the models on disk cannot be read (or not in time) for a
/// `POST`, which then stages nothing: `name` and `reason` go only to the
/// log.
fn disk_error(name: &str, reason: &str) -> ApiError {
    tracing::error!("looking for {name:?} on disk failed: {reason}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        crate::http::error::ErrorCode::ConfigReadError,
        "the models on disk could not be read; the Gateway's log says why",
    )
}

/// The entry as a write left it, read under the same lock: none when it
/// is gone; why, when the settings cannot be read.
type Read = Result<Option<Item>, String>;

/// What a write found under the edit lock, for its answer.
#[derive(Default)]
struct Found {
    /// Where the entry is in the list staged (for a refusal's pointers).
    at: OnceLock<usize>,
    /// What a removal removed.
    removed: OnceLock<Removed>,
}

/// A local model write: the name, the revision and the
/// body checked first, a model found on disk looked for (`POST`), then
/// staged as every staging write is.
async fn write_model<S: ResourceState>(gate: Arc<S>, request: Request, how: How) -> Response {
    let (parts, body) = request.into_parts();
    let caller = By::of(&parts.extensions);
    let given = match name_asked(&parts) {
        Ok(given) => given,
        Err(error) => return error.into_response(),
    };
    let asked = match asked(&parts) {
        Ok(asked) => asked,
        Err(error) => return error.structured().into_response(),
    };
    let sent = if how == How::Remove {
        Ok(Map::new())
    } else {
        match read_json(&parts, body).await {
            Ok(bytes) => object_body(&bytes, "a local model entry's keys"),
            Err(error) => Err(error),
        }
    };
    let sent = match sent {
        Ok(sent) => sent,
        Err(error) => return error.structured().into_response(),
    };
    let name = match named(how, given, &sent) {
        Ok(name) => name,
        Err(error) => return error.structured().into_response(),
    };
    let on_disk: Option<OnDisk> = if how == How::Add && !name.is_empty() {
        match Arc::clone(gate.library()).on_disk(&name).await {
            Ok(found) => found,
            Err(reason) => return disk_error(&name, &reason).into_response(),
        }
    } else {
        None
    };
    let found = Arc::new(Found::default());
    let make = {
        let (found, name) = (Arc::clone(&found), name.clone());
        move |view: &View, staging: &Staging| {
            let mut doc =
                current(view.settings_file(), &staging.store).map_err(|why| read_error(&why))?;
            match how {
                How::Add => {
                    let _ = found.at.set(add(&mut doc, sent, on_disk.as_ref())?);
                }
                How::Replace => {
                    let _ = found.at.set(replace(&mut doc, &name, sent)?);
                }
                How::Patch => {
                    let _ = found.at.set(patch(&mut doc, &name, &Value::Object(sent))?);
                }
                How::Remove => {
                    let _ = found.removed.set(remove(&mut doc, &name)?);
                }
            }
            Ok(body_of(&doc))
        }
    };
    let after = {
        let name = name.clone();
        move |view: &View, staging: &Staging, running: Option<&str>| {
            let read = now(view, staging, running)?;
            Ok::<_, String>(
                one(&read.current, &read.running, &read.rows, &name).map(|(item, _)| item),
            )
        }
    };
    let done = staging_write(&gate, (asked, caller), make, after).await;
    answer(how, done, &found)
}

/// The answer of the write `how` that ended as `done`, with what it
/// found under the edit lock: 201 for an entry added, 200 otherwise; a
/// refusal points into the entry sent.
fn answer(how: How, done: Result<Done<Read>, Failed>, found: &Found) -> Response {
    match done {
        Ok(Done {
            outcome: Outcome::DryRun(run),
            revision,
            ..
        }) => ok(&DryRunAnswer {
            dry_run: true,
            revision,
            changes: run.changes,
            restart_required: run.restart_required,
            imported: None,
        }),
        Ok(Done {
            outcome: Outcome::Staged(staged, _),
            revision,
            after,
        }) => {
            tracing::info!("staged a local model edit");
            let staged = texts(staged);
            match (how, after, found.removed.get()) {
                (How::Remove, _, Some(removed)) => ok(&RemovedAnswer {
                    staged,
                    revision,
                    removed: removed.clone(),
                }),
                (_, Some(Err(reason)), _) => pending_error(&reason),
                (How::Add, Some(Ok(Some(local_model))), _) => {
                    let answer = StagedAnswer {
                        staged,
                        revision,
                        local_model,
                    };
                    crate::http::error::json(
                        StatusCode::CREATED,
                        serde_json::to_vec(&answer).unwrap_or_default(),
                    )
                }
                (How::Replace | How::Patch, Some(Ok(Some(local_model))), _) => ok(&StagedAnswer {
                    staged,
                    revision,
                    local_model,
                }),
                _ => server_error(
                    crate::http::error::ErrorCode::ConfigWriteError,
                    "a local model write staged without its answer",
                    "the edit was staged; read the local model entries again",
                ),
            }
        }
        Err(failed) => {
            // A removal sends no entry: every problem is about the request
            // as a whole (`""`, decision 414); `\0` starts no pointer.
            let from = found.at.get().map_or_else(
                || "\0".to_owned(),
                |at| super::pointer(&format!("local_model.{at}")),
            );
            failed.repointed(&from).into_response()
        }
    }
}

#[cfg(test)]
#[path = "local_models-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "local_models-write-tests.rs"]
mod write_tests;
