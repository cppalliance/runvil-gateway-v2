//! The endpoint routes' changes: connecting
//! a provider or adding models to a connection, and disconnecting one,
//! each made on the settings as a resource route sees them (E-1.6,
//! [`super::current`]) and then staged as every staging write is. The
//! routes themselves are `routes`; how a key will read once applied is
//! [`keys`]. Reading one connection and changing some of its keys
//! are `one` and `change`.
//!
//! - A new model is always named `<id>/<upstream>` (S-16.27
//!   provisional); a model item naming its own `name` or `endpoints` is
//!   refused.
//! - The address is the body's, else the connection's own, else the
//!   built-in list's (S-16.27 step 2, with the owner's change of decision
//!   449, which replaced decision 444). An entry with no address of its
//!   own takes the list's, as before.
//! - A model's missing keys come from the sheet's provider named as the
//!   connection, its model whose `id` is the upstream name;
//!   with no sheet yet, only the defaults.

use crate::download::sheet::Sheet;
use crate::http::error::ApiError;
use crate::http::error::ErrorItem;
use crate::settings::online::address;
use crate::settings::online::is_nearby;
use crate::settings::view::STARS;
use crate::settings::view::Status;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The built-in list of providers: `id`, `protocol`, `base_url`.
/// Google Gemini connects in its own format at its own address (the
/// owner's decision 627); one saved the OpenAI way keeps its own address
/// and format.
pub(in crate::settings) const BUILT_IN: [(&str, &str, &str); 15] = [
    ("openai", "openai", "https://api.openai.com/v1"),
    ("anthropic", "anthropic", "https://api.anthropic.com/v1"),
    (
        "gemini",
        "gemini",
        "https://generativelanguage.googleapis.com/v1beta",
    ),
    ("openrouter", "openai", "https://openrouter.ai/api/v1"),
    ("groq", "openai", "https://api.groq.com/openai/v1"),
    ("deepseek", "openai", "https://api.deepseek.com/v1"),
    ("mistral", "openai", "https://api.mistral.ai/v1"),
    ("xai", "openai", "https://api.x.ai/v1"),
    ("moonshot", "openai", "https://api.moonshot.ai/v1"),
    (
        "qwen",
        "openai",
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
    ),
    ("nvidia", "openai", "https://integrate.api.nvidia.com/v1"),
    ("minimax", "openai", "https://api.minimax.io/v1"),
    ("stepfun", "openai", "https://api.stepfun.com/v1"),
    ("meta", "openai", "https://api.llama.com/compat/v1"),
    ("cohere", "openai", "https://api.cohere.ai/compatibility/v1"),
];

/// The keys a model item may not give: the route sets them.
pub(in crate::settings) const SET_BY_THE_ROUTE: [&str; 2] = ["name", "endpoints"];

/// One item of `models`: the provider's name for the model, and
/// the `[[model]]` keys it gives.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::settings) struct ModelItem {
    /// `upstream`.
    pub(in crate::settings) upstream: String,
    /// The other keys given (none for a plain name).
    pub(in crate::settings) keys: Map<String, Value>,
}

/// `POST /admin/endpoints/{id}`'s body.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::settings) struct Connect {
    /// `api_key`, spaces around it removed; `None` when absent or empty.
    pub(in crate::settings) api_key: Option<String>,
    /// `base_url`, as sent.
    pub(in crate::settings) base_url: Option<String>,
    /// `models`.
    pub(in crate::settings) models: Vec<ModelItem>,
}

/// The JSON Pointer (RFC 6901) to `parts` in the body.
pub(in crate::settings) fn pointer(parts: &[&str]) -> String {
    parts.iter().fold(String::new(), |mut at, part| {
        at.push('/');
        at.push_str(part);
        at
    })
}

/// A 400 `malformed_request` about the body at `pointer`.
pub(in crate::settings) fn malformed(pointer: &str, message: impl Into<String>) -> ApiError {
    let message = message.into();
    ApiError::malformed(message.clone()).with_errors(vec![ErrorItem::new(
        pointer.to_owned(),
        message,
        None,
    )])
}

/// A 422 `config_write_rejected` about the body at `pointer`.
pub(in crate::settings) fn rejected(pointer: &str, message: String) -> ApiError {
    ApiError::new(
        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        crate::http::error::ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::ConfigWriteRejected,
        message.clone(),
    )
    .with_errors(vec![ErrorItem::new(pointer.to_owned(), message, None)])
}

/// Whether `id` is letters, digits, `-` and `_` (S-16.27 step 1).
///
/// # Errors
///
/// 400 `malformed_request` when it is not.
pub(in crate::settings) fn check_id(id: &str) -> Result<(), ApiError> {
    let fine = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if fine {
        Ok(())
    } else {
        Err(malformed("", "endpoint ids are letters, digits, - and _"))
    }
}

/// `sent` read as [`Connect`].
///
/// # Errors
///
/// 400 `malformed_request` for a body of the wrong shape, pointing at the
/// field.
pub(in crate::settings) fn connect_body(sent: &Map<String, Value>) -> Result<Connect, ApiError> {
    let mut body = Connect::default();
    for (key, value) in sent {
        let at = pointer(&[key]);
        match (key.as_str(), value) {
            ("api_key" | "base_url", Value::Null) => {}
            ("api_key", Value::String(text)) => {
                // `"***"` is no new key: it keeps the current one, if any.
                body.api_key =
                    Some(text.trim().to_owned()).filter(|key| !key.is_empty() && key != STARS);
            }
            ("base_url", Value::String(text)) => body.base_url = Some(text.clone()),
            ("api_key" | "base_url", _) => {
                return Err(malformed(&at, format!("{key} must be text")));
            }
            ("models", Value::Array(items)) => {
                for (index, item) in items.iter().enumerate() {
                    body.models
                        .push(model_item(item, &pointer(&["models", &index.to_string()]))?);
                }
            }
            ("models", _) => return Err(malformed(&at, "models must be a list")),
            _ => {
                return Err(malformed(
                    &at,
                    format!("unknown field `{key}`: the body takes api_key, base_url and models"),
                ));
            }
        }
    }
    Ok(body)
}

/// One item of `models`, at `at` in the body.
pub(in crate::settings) fn model_item(item: &Value, at: &str) -> Result<ModelItem, ApiError> {
    let upstream = |text: &str, at: &str| {
        let text = text.trim();
        if text.is_empty() {
            Err(malformed(at, "a model's upstream name must not be empty"))
        } else {
            Ok(text.to_owned())
        }
    };
    match item {
        Value::String(text) => Ok(ModelItem {
            upstream: upstream(text, at)?,
            keys: Map::new(),
        }),
        Value::Object(keys) => {
            let Some(Value::String(text)) = keys.get("upstream") else {
                return Err(malformed(
                    &format!("{at}/upstream"),
                    "a model given as an object needs upstream, as text",
                ));
            };
            let upstream = upstream(text, &format!("{at}/upstream"))?;
            if let Some(key) = SET_BY_THE_ROUTE.iter().find(|key| keys.contains_key(**key)) {
                return Err(malformed(
                    &format!("{at}/{key}"),
                    format!(
                        "a model's {key} is set by the route: the model is named <id>/<upstream> and served by this connection"
                    ),
                ));
            }
            let mut keys = keys.clone();
            keys.remove("upstream");
            Ok(ModelItem { upstream, keys })
        }
        _ => Err(malformed(
            at,
            "a model is its upstream name (text) or an object with upstream",
        )),
    }
}

/// The current key of a connection, as it will read once applied
/// ([`keys`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) enum KeyNow {
    /// A key that can be read.
    Set,
    /// None.
    Missing,
    /// A saved key that cannot be read.
    Reenter,
}

impl From<Status> for KeyNow {
    fn from(status: Status) -> Self {
        match status {
            Status::Set => Self::Set,
            Status::Missing => Self::Missing,
            Status::Reenter => Self::Reenter,
        }
    }
}

/// What a connect changed, for its answer and its refusals' pointers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::settings) struct Connected {
    /// The connection's place in `endpoint`.
    pub(in crate::settings) endpoint: usize,
    /// Each new model's place in `model`, with its place in the body's
    /// `models`.
    pub(in crate::settings) models: Vec<(usize, usize)>,
}

/// A connection's address without a trailing `/`.
pub(in crate::settings) fn bare(address: &str) -> &str {
    address.trim().trim_end_matches('/')
}

/// The text of `key` in `object`.
pub(in crate::settings) fn text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// The entries of the list `name`, taken out of `doc` (none when it has
/// no such list); [`put`] puts them back.
pub(in crate::settings) fn take(doc: &mut Map<String, Value>, name: &str) -> Vec<Value> {
    match doc.remove(name) {
        Some(Value::Array(items)) => items,
        Some(other) => {
            // Not a list: left as it was, for the checks to refuse.
            doc.insert(name.to_owned(), other);
            Vec::new()
        }
        None => Vec::new(),
    }
}

/// Puts `items` back as the list `name` of `doc`; an empty list is left
/// out, as a file without the section has it.
pub(in crate::settings) fn put(doc: &mut Map<String, Value>, name: &str, items: Vec<Value>) {
    if !items.is_empty() {
        doc.insert(name.to_owned(), Value::Array(items));
    }
}

/// What a connect is given beside the body: the connection's `id`, the
/// file on disk as `GET /admin/config` shows it (for S-16.24's route
/// rule), the current key's state, and the sheet in use.
pub(in crate::settings) struct Given<'a> {
    /// The connection's `id`.
    pub(in crate::settings) id: &'a str,
    /// `gateway.toml` on disk, as `GET /admin/config` shows it.
    pub(in crate::settings) disk: &'a Map<String, Value>,
    /// The connection's current key, staged or applied.
    pub(in crate::settings) key: KeyNow,
    /// The cloud model sheet in use, when there is one.
    pub(in crate::settings) sheet: Option<&'a Sheet>,
    /// Whether the caller may send keys: false for a named key whose
    /// scope is below `admin`, which connects with no key instead.
    pub(in crate::settings) keys_allowed: bool,
}

/// The address and protocol of a connect (S-16.27 step 2): `sent`, with
/// the built-in list's protocol for a listed `id`, else `openai`; else the
/// connection's `current` one (the owner's answer to SPEC-QUESTIONS.md row
/// 40, decision 449); else the list's entry;
/// checked as S-16.24 says for a route, `disk` being the file on disk.
pub(in crate::settings) fn address_for(
    id: &str,
    sent: Option<&str>,
    current: Option<&(String, String)>,
    disk: &Map<String, Value>,
) -> Result<(String, String), ApiError> {
    let listed = BUILT_IN.iter().find(|(name, _, _)| *name == id);
    let (base_url, protocol, at) = if let Some(sent) = sent {
        let protocol = listed.map_or("openai", |(_, protocol, _)| *protocol);
        (
            sent.trim().to_owned(),
            protocol.to_owned(),
            pointer(&["base_url"]),
        )
    } else if let Some((address, protocol)) = current.filter(|(address, _)| !address.is_empty()) {
        (address.clone(), protocol.clone(), String::new())
    } else if let Some((_, protocol, address)) = listed {
        ((*address).to_owned(), (*protocol).to_owned(), String::new())
    } else {
        return Err(malformed(
            "",
            format!("`{id}` is not a known provider: send its base_url"),
        ));
    };
    check_address(id, &base_url, disk, &at)?;
    Ok((base_url, protocol))
}

/// S-16.24's check of the address `base_url` sent to a route for the
/// connection `id`, `disk` being the file on disk (an address on this
/// computer or the home network passes only as that connection's address
/// already there).
///
/// # Errors
///
/// 400 `malformed_request` with S-16.24's reason, pointing at `at`.
pub(in crate::settings) fn check_address(
    id: &str,
    base_url: &str,
    disk: &Map<String, Value>,
    at: &str,
) -> Result<(), ApiError> {
    let in_file = disk
        .get("endpoint")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .any(|entry| {
            text(entry, "id") == Some(id)
                && text(entry, "base_url").map(bare) == Some(bare(base_url))
        });
    let checked = address(base_url).and_then(|()| {
        if is_nearby(base_url) && !in_file {
            Err("is on this computer or the home network: such an address can only be written in gateway.toml by hand")
        } else {
            Ok(())
        }
    });
    checked.map_err(|reason| {
        malformed(
            at,
            format!("endpoint \"{id}\".base_url: {base_url} {reason}"),
        )
    })
}

/// S-16.27 step 3: a new key (`given`), else a current key to keep
/// (`kept`: an existing connection whose address stays) that can be read.
pub(in crate::settings) fn key_check(
    id: &str,
    given: bool,
    kept: bool,
    moved: bool,
    key: KeyNow,
) -> Result<(), ApiError> {
    if given {
        return Ok(());
    }
    let message = if moved {
        format!("changing the address of `{id}` clears its saved API key: enter the key again")
    } else if kept && key == KeyNow::Reenter {
        format!("the saved API key for `{id}` can't be read and must be entered again")
    } else if kept && key == KeyNow::Set {
        return Ok(());
    } else {
        "an API key is needed to connect this provider".to_owned()
    };
    Err(malformed(&pointer(&["api_key"]), message))
}

/// Makes `body`'s connect in `doc`.
///
/// # Errors
///
/// S-16.27's refusals, each pointing into the body.
pub(in crate::settings) fn connect(
    doc: &mut Map<String, Value>,
    body: Connect,
    given: &Given<'_>,
) -> Result<Connected, ApiError> {
    let id = given.id;
    check_id(id)?;
    let existing = doc
        .get("endpoint")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .position(|item| item.get("id").and_then(Value::as_str) == Some(id))
        });
    let current = existing.and_then(|at| {
        let entry = doc.get("endpoint")?.as_array()?.get(at)?.as_object()?;
        let base_url = text(entry, "base_url").unwrap_or_default().to_owned();
        let protocol = text(entry, "protocol").unwrap_or("openai").to_owned();
        Some((base_url, protocol))
    });
    let (base_url, protocol) =
        address_for(id, body.base_url.as_deref(), current.as_ref(), given.disk)?;
    let moved = current
        .as_ref()
        .is_some_and(|(address, _)| bare(address) != bare(&base_url));
    if given.keys_allowed {
        key_check(
            id,
            body.api_key.is_some(),
            current.is_some() && !moved,
            moved,
            given.key,
        )?;
    } else if body
        .api_key
        .as_deref()
        .is_some_and(crate::settings::stage::secrets::is_new_key)
    {
        // E-3.5: no new key from this caller; without one the connection
        // is staged with its key missing (or kept), never refused for it.
        let message = crate::http::error::KEYS_NOT_ALLOWED.to_owned();
        let hint = Some(crate::settings::stage::secrets::HINT);
        let item = ErrorItem::new(pointer(&["api_key"]), message, hint);
        return Err(crate::http::error::ApiError::keys_not_allowed().with_errors(vec![item]));
    }
    let mut endpoints = take(doc, "endpoint");
    let place = existing.unwrap_or_else(|| {
        endpoints.push(json!({"id": id}));
        endpoints.len() - 1
    });
    if let Some(Value::Object(entry)) = endpoints.get_mut(place) {
        if existing.is_none() || moved {
            entry.insert("base_url".to_owned(), Value::String(base_url));
            if protocol != "openai" || entry.contains_key("protocol") {
                entry.insert("protocol".to_owned(), Value::String(protocol));
            }
        }
        if let Some(key) = &body.api_key {
            entry.insert("api_key".to_owned(), Value::String(key.clone()));
        }
    }
    put(doc, "endpoint", endpoints);
    let provider = given.sheet.and_then(|sheet| sheet.providers.get(id));
    let mut models = take(doc, "model");
    let mut added = Vec::new();
    for (index, item) in body.models.into_iter().enumerate() {
        let name = format!("{id}/{}", item.upstream);
        let present = models.iter().filter_map(Value::as_object).any(|model| {
            text(model, "name") == Some(name.as_str())
                && model
                    .get("endpoints")
                    .and_then(Value::as_array)
                    .is_some_and(|list| list.iter().any(|named| named.as_str() == Some(id)))
        });
        if present {
            continue;
        }
        let entry = provider.and_then(|provider| {
            provider
                .models
                .iter()
                .find(|model| model.id == item.upstream)
        });
        let filled = self::filled(&name, &item, entry, id)
            .map_err(|message| rejected(&pointer(&["models", &index.to_string()]), message))?;
        models.push(Value::Object(filled));
        added.push((models.len() - 1, index));
    }
    put(doc, "model", models);
    Ok(Connected {
        endpoint: place,
        models: added,
    })
}

use crate::settings::resources::merge_patch;
use crate::settings::resources::named::Pending;
use crate::settings::stage::review::Change;
use schemars::JsonSchema;
use serde::Serialize;
/// One connection with its headers (values shown as `"***"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "EndpointDetail")]
pub(in crate::settings) struct Detail {
    /// The fields of the endpoint list's rows.
    #[serde(flatten)]
    pub(in crate::settings) view: EndpointView,
    /// The headers sent with every request, each value as `"***"`.
    pub(in crate::settings) headers: Map<String, Value>,
}

/// One connection as it will be once applied, with how it differs from
/// what runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "EndpointItem")]
pub(in crate::settings) struct Item {
    /// The connection.
    #[serde(flatten)]
    pub(in crate::settings) detail: Detail,
    /// How it differs from what runs: added, changed, removed, or null
    /// when it runs as it is.
    pub(in crate::settings) pending: Option<Pending>,
}

/// Merges `patch` into the connection `id` of `doc`, `disk` being
/// the file on disk as `GET /admin/config` shows it. Where it is in the
/// list of connections.
///
/// # Errors
///
/// 404 `endpoint_not_found`; 400 `malformed_request` for another `id`
/// or an address S-16.24 refuses from a route, pointing into the patch.
pub(in crate::settings) fn change(
    doc: &mut Map<String, Value>,
    id: &str,
    patch: &Map<String, Value>,
    disk: &Map<String, Value>,
) -> Result<usize, ApiError> {
    let at = doc
        .get("endpoint")
        .and_then(Value::as_array)
        .and_then(|items| {
            items
                .iter()
                .position(|item| item.get("id").and_then(Value::as_str) == Some(id))
        })
        .ok_or_else(|| not_found(id))?;
    match patch.get("id") {
        None => {}
        Some(Value::String(given)) if given == id => {}
        Some(other) => {
            return Err(malformed(
                &pointer(&["id"]),
                format!(
                    "the patch names {other}, not `{id}` as the path does: an endpoint's id cannot be changed; connect a new one and disconnect this one"
                ),
            ));
        }
    }
    let mut patch = patch.clone();
    if let Some(Value::String(address)) = patch.get_mut("base_url") {
        *address = address.trim().to_owned();
        check_address(id, address, disk, &pointer(&["base_url"]))?;
    }
    if let Some(entry) = doc
        .get_mut("endpoint")
        .and_then(Value::as_array_mut)
        .and_then(|items| items.get_mut(at))
    {
        merge_patch(entry, &Value::Object(patch));
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("id".to_owned(), json!(id));
        }
    }
    Ok(at)
}

/// How the connection `id`, as it will be (`staged`), differs from what
/// runs (`running`, none when it does not), given the rows `rows` from
/// what runs to the settings as they will be: added when it does not
/// run; changed when a row is about one of its keys or the models it
/// serves differ.
pub(in crate::settings) fn pending_of(
    id: &str,
    staged: &Detail,
    running: Option<&Detail>,
    rows: &[Change],
) -> Option<Pending> {
    let Some(running) = running else {
        return Some(Pending::Added);
    };
    let about = rows.iter().any(|row| {
        row.segments.len() > 2
            && row
                .segments
                .first()
                .is_some_and(|piece| piece == "endpoint")
            && row.segments.get(1).is_some_and(|piece| piece == id)
    });
    (about || staged.view.models != running.view.models).then_some(Pending::Changed)
}

/// The headers of the connection `id` in `doc` (as `GET /admin/config`
/// shows them: each value `"***"`); none when it has none.
pub(in crate::settings) fn headers(doc: &Map<String, Value>, id: &str) -> Map<String, Value> {
    doc.get("endpoint")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .find(|entry| text(entry, "id") == Some(id))
        .and_then(|entry| entry.get("headers"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The connection `id` of the settings `doc` (as `GET /admin/config`
/// shows them), its key `key`.
pub(in crate::settings) fn detail(
    doc: &Map<String, Value>,
    id: &str,
    key: (Status, Option<String>),
) -> Detail {
    Detail {
        view: self::staged_view(doc, id, key),
        headers: headers(doc, id),
    }
}

use crate::settings::resources::secrets::Name;
use crate::settings::resources::secrets::state_in;
use crate::settings::resources::secrets::will_be;
use gateway_secrets::Saved;
use gateway_secrets::SecretStore as Store;
use std::path::Path;
use toml::Table;
/// The key of the connection `id` in the settings file `table`, with the
/// saved keys `saved`: its `status` and `hint`, read as S-2.2 orders them
/// (the file's value, `${NAME}` resolved through `var`, else the saved
/// key, S-2.14). A blank or unresolved value falls through to the saved
/// key, as a chat finds it.
pub(in crate::settings) fn of(
    table: &Table,
    saved: &Saved,
    id: &str,
    var: &dyn Fn(&str) -> Option<String>,
) -> (Status, Option<String>) {
    let state = state_in(table, saved, &Name::Endpoint(id.to_owned()), var);
    (state.status, state.hint)
}

/// [`of`] for the settings as they will be once the staged edit is
/// applied: the staged file with the staged keys, else the file on disk
/// with the saved keys.
///
/// # Errors
///
/// Why, when a file cannot be read.
pub(in crate::settings) fn staged(
    settings_file: &Path,
    store: &Store,
    id: &str,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<(Status, Option<String>), String> {
    let (table, saved) = will_be(settings_file, store)?;
    Ok(of(&table, &saved, id, var))
}

use crate::download::sheet::ModelEntry;
use crate::download::sheet::ModelKind;
/// A new `[[model]]` named `name` for the item `item` on the connection
/// `id`: the item's keys first; then each key the item leaves out from
/// the sheet's `entry` where it fits what the item gave:
/// the thinking and effort fields only on a chat model
/// that can think, `default_effort` only with the sheet's own
/// `effort_levels`, `max_output` only within the context; then
/// `kind = "chat"`, `description = ""` and, for a chat model,
/// `thinking = "never"`.
///
/// # Errors
///
/// No `context` from the item or the sheet.
pub(in crate::settings) fn filled(
    name: &str,
    item: &ModelItem,
    entry: Option<&ModelEntry>,
    id: &str,
) -> Result<Map<String, Value>, String> {
    let mut model = Map::new();
    model.insert("name".to_owned(), Value::String(name.to_owned()));
    model.insert("upstream".to_owned(), Value::String(item.upstream.clone()));
    model.insert("endpoints".to_owned(), json!([id]));
    for (key, value) in &item.keys {
        model.entry(key.clone()).or_insert_with(|| value.clone());
    }
    let sheet = entry.map_or_default(from_sheet);
    let fill = |model: &mut Map<String, Value>, key: &str| {
        if let Some(value) = sheet.get(key) {
            model.entry(key.to_owned()).or_insert_with(|| value.clone());
        }
    };
    for key in ["kind", "description", "context", "images"] {
        fill(&mut model, key);
    }
    let kind = text(&model, "kind").unwrap_or("chat").to_owned();
    if kind == "chat" {
        fill(&mut model, "thinking");
    }
    let thinking = text(&model, "thinking").unwrap_or("never").to_owned();
    if kind == "chat" && thinking != "never" {
        fill(&mut model, "adaptive_thinking");
        if !model.contains_key("effort_levels") {
            fill(&mut model, "effort_levels");
            fill(&mut model, "default_effort");
        }
    }
    let context = model.get("context").and_then(Value::as_u64);
    let most = sheet.get("max_output").and_then(Value::as_u64);
    if most.is_some_and(|most| context.is_none_or(|context| most <= context)) {
        fill(&mut model, "max_output");
    }
    model
        .entry("kind")
        .or_insert_with(|| Value::String("chat".to_owned()));
    model
        .entry("description")
        .or_insert_with(|| Value::String(String::new()));
    if kind == "chat" {
        model
            .entry("thinking")
            .or_insert_with(|| Value::String("never".to_owned()));
    }
    if model.get("context").is_none_or(Value::is_null) {
        return Err(format!(
            "`{name}`: context is required (the cloud model sheet gives none for this model)"
        ));
    }
    Ok(model)
}

/// Every `[[model]]` key the sheet's `entry` gives; [`filled`]
/// takes those that fit.
fn from_sheet(entry: &ModelEntry) -> Map<String, Value> {
    let mut model = Map::new();
    let kind = match entry.kind {
        ModelKind::Chat => "chat",
        ModelKind::Embedding => "embedding",
        ModelKind::Classifier => "classifier",
        ModelKind::Speech => "speech",
        ModelKind::Transcription => "transcription",
        ModelKind::Image => "image",
        ModelKind::Video => "video",
    };
    model.insert("kind".to_owned(), json!(kind));
    model.insert("description".to_owned(), json!(entry.display_name));
    if let Some(context) = entry.context_window {
        model.insert("context".to_owned(), json!(context));
    }
    let thinking = if !entry.thinking.supported {
        "never"
    } else if entry.thinking.enabled {
        "switchable"
    } else {
        "always"
    };
    model.insert("thinking".to_owned(), json!(thinking));
    model.insert("images".to_owned(), json!(entry.images));
    if let Some(most) = entry.max_output {
        model.insert("max_output".to_owned(), json!(most));
    }
    if entry.thinking.supported {
        model.insert(
            "adaptive_thinking".to_owned(),
            json!(entry.thinking.adaptive),
        );
        if !entry.effort_levels.is_empty() {
            model.insert("effort_levels".to_owned(), json!(entry.effort_levels));
            if let Some(effort) = &entry.default_effort {
                model.insert("default_effort".to_owned(), json!(effort));
            }
        }
    }
    model
}

/// What a disconnect removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::settings) struct Removed {
    /// The connection's `id`.
    pub(in crate::settings) endpoint: String,
    /// The models only it served, by name.
    pub(in crate::settings) models: Vec<String>,
    /// The aliases naming a removed model, by name.
    pub(in crate::settings) aliases: Vec<String>,
}

/// Removes the connection `id` from `doc`: its entry (its key
/// goes with it), every model only it serves (one that names others keeps
/// them), and every alias naming a removed model.
///
/// # Errors
///
/// 404 `endpoint_not_found` when there is no such connection.
pub(in crate::settings) fn disconnect(
    doc: &mut Map<String, Value>,
    id: &str,
) -> Result<Removed, ApiError> {
    let mut endpoints = take(doc, "endpoint");
    let before = endpoints.len();
    endpoints.retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
    let gone = endpoints.len() < before;
    put(doc, "endpoint", endpoints);
    if !gone {
        return Err(not_found(id));
    }
    let mut removed = Removed {
        endpoint: id.to_owned(),
        ..Removed::default()
    };
    let mut models = take(doc, "model");
    models.retain_mut(|model| {
        let Some(model) = model.as_object_mut() else {
            return true;
        };
        let Some(Value::Array(named)) = model.get_mut("endpoints") else {
            return true;
        };
        let had = named.len();
        named.retain(|named| named.as_str() != Some(id));
        if named.is_empty() && had > 0 {
            let name = text(model, "name").unwrap_or_default().to_owned();
            removed.models.push(name);
            return false;
        }
        true
    });
    put(doc, "model", models);
    let mut aliases = take(doc, "alias");
    aliases.retain(|alias| {
        let points = alias.get("model").and_then(Value::as_str).map(str::trim);
        let gone =
            points.is_some_and(|model| removed.models.iter().any(|name| name.trim() == model));
        if gone {
            let name = alias
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            removed.aliases.push(name.to_owned());
        }
        !gone
    });
    put(doc, "alias", aliases);
    Ok(removed)
}

/// 404 `endpoint_not_found`.
pub(in crate::settings) fn not_found(id: &str) -> ApiError {
    ApiError::new(
        axum::http::StatusCode::NOT_FOUND,
        crate::http::error::ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::EndpointNotFound,
        format!("no endpoint `{id}`"),
    )
    .structured()
}

use self as keys;
use crate::settings::Settings;
use crate::settings::resources::resource_dtos;
use std::collections::BTreeMap;
/// `POST /admin/endpoints/{id}`'s body, for the OpenAPI
/// document only: the route reads the body itself.
#[derive(serde::Deserialize, JsonSchema)]
#[schemars(rename = "EndpointConnect")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route reads the body itself"
)]
pub(in crate::settings) struct ConnectBody {
    /// A new key, saved encrypted; left out to keep the current one.
    /// Marked `writeOnly`: the Gateway never sends it back.
    #[schemars(extend("writeOnly" = true))]
    pub(in crate::settings) api_key: Option<String>,
    /// The connection's address; left out for a listed provider or to keep
    /// the current one.
    pub(in crate::settings) base_url: Option<String>,
    /// Models to add: the provider's name for each (text), or an object with
    /// `upstream` and any other `[[model]]` keys.
    pub(in crate::settings) models: Option<Vec<Value>>,
}

/// One online model of a connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "EndpointModel")]
pub(in crate::settings) struct ModelView {
    /// Its public name.
    pub(in crate::settings) name: String,
    /// The provider's name for it.
    pub(in crate::settings) upstream: String,
}

/// One connection, its key only as `status` and `hint`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "Endpoint")]
pub(in crate::settings) struct EndpointView {
    /// `id`.
    pub(in crate::settings) id: String,
    /// `openai`, `anthropic` or `gemini`.
    pub(in crate::settings) protocol: String,
    /// The address, without a trailing `/`.
    pub(in crate::settings) base_url: String,
    /// The key's state.
    pub(in crate::settings) status: Status,
    /// The key's hint (`sk-…6789`), or null.
    pub(in crate::settings) hint: Option<String>,
    /// The online models it serves.
    pub(in crate::settings) models: Vec<ModelView>,
}

/// `GET /admin/endpoints`' answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "EndpointList")]
pub(in crate::settings) struct ListAnswer {
    /// The settings' revision, also in `ETag`.
    pub(in crate::settings) revision: String,
    /// The built-in list of providers, `id` to `protocol`.
    pub(in crate::settings) supported: BTreeMap<String, String>,
    /// The connections in effect, by `id`.
    pub(in crate::settings) endpoints: Vec<EndpointView>,
}

/// What a disconnect removes.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "EndpointRemovedItems")]
pub(in crate::settings) struct RemovedView {
    /// The connection's `id`.
    pub(in crate::settings) endpoint: String,
    /// The models only it served.
    pub(in crate::settings) models: Vec<String>,
    /// The aliases naming a removed model.
    pub(in crate::settings) aliases: Vec<String>,
}

resource_dtos! {
    /// A connect's answer.
    staged pub(in crate::settings) ConnectAnswer("EndpointStaged") {
        /// The connection as it will be once applied.
        pub(in crate::settings) endpoint: EndpointView,
    }
    /// A disconnect's answer.
    staged pub(in crate::settings) DisconnectAnswer("EndpointRemoved") {
        /// What the removal takes away.
        pub(in crate::settings) removed: RemovedView,
    }
    /// A connect's answers, for the OpenAPI document only.
    result pub(in crate::settings) ConnectResult("EndpointConnectResult", /// Staged.
        Staged(ConnectAnswer));
    /// A disconnect's answers, for the OpenAPI document only.
    result pub(in crate::settings) DisconnectResult("EndpointDisconnectResult", /// Staged.
        Staged(DisconnectAnswer));
}

/// The environment, for `${NAME}` keys.
pub(in crate::settings) fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The protocol's name in the settings.
pub(in crate::settings) const fn protocol_name(
    protocol: crate::settings::online::Protocol,
) -> &'static str {
    match protocol {
        crate::settings::online::Protocol::OpenAi => "openai",
        crate::settings::online::Protocol::Anthropic => "anthropic",
        crate::settings::online::Protocol::Gemini => "gemini",
    }
}

/// The connections in effect in `settings`, by `id`: each with
/// the models it serves (its first-named connection).
pub(in crate::settings) fn in_effect(settings: &Settings) -> Vec<EndpointView> {
    let mut endpoints: Vec<EndpointView> = settings
        .online
        .endpoints
        .iter()
        .map(|endpoint| {
            let (status, hint) = keys::of(
                settings.written.table(),
                &settings.saved,
                &endpoint.id,
                &var,
            );
            EndpointView {
                id: endpoint.id.clone(),
                protocol: protocol_name(endpoint.protocol).to_owned(),
                base_url: endpoint.base_url.clone(),
                status,
                hint,
                models: settings
                    .online
                    .models
                    .iter()
                    .filter(|model| model.endpoint == endpoint.id)
                    .map(|model| ModelView {
                        name: model.name.clone(),
                        upstream: model.upstream.clone(),
                    })
                    .collect(),
            }
        })
        .collect();
    endpoints.sort_by(|a, b| a.id.cmp(&b.id));
    endpoints
}

/// The connection `id` in the settings `doc` as `GET /admin/config` shows
/// them, as it will be once applied, its key `key`.
pub(in crate::settings) fn staged_view(
    doc: &Map<String, Value>,
    id: &str,
    key: (Status, Option<String>),
) -> EndpointView {
    let text = |object: &Map<String, Value>, name: &str| {
        object.get(name).and_then(Value::as_str).map(str::to_owned)
    };
    let objects = |name: &str| {
        doc.get(name)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .cloned()
            .collect::<Vec<_>>()
    };
    let entry = objects("endpoint")
        .into_iter()
        .find(|entry| text(entry, "id").as_deref() == Some(id))
        .unwrap_or_default();
    let models = objects("model")
        .into_iter()
        .filter(|model| {
            let first = model
                .get("endpoints")
                .and_then(Value::as_array)
                .and_then(|list| list.first());
            first.and_then(Value::as_str) == Some(id)
                && text(model, "kind").as_deref() != Some("speech")
        })
        .map(|model| {
            let name = text(&model, "name").unwrap_or_default();
            ModelView {
                upstream: text(&model, "upstream").unwrap_or_else(|| name.clone()),
                name,
            }
        })
        .collect();
    EndpointView {
        id: id.to_owned(),
        protocol: text(&entry, "protocol").unwrap_or_else(|| "openai".to_owned()),
        base_url: text(&entry, "base_url")
            .unwrap_or_default()
            .trim()
            .trim_end_matches('/')
            .to_owned(),
        status: key.0,
        hint: key.1,
        models,
    }
}

use crate::http::body::read_json;
use crate::http::registry::operation::secret;
use crate::settings::resources::ResourceState;
use crate::settings::resources::asked;
use crate::settings::resources::body_of;
use crate::settings::resources::current;
use crate::settings::resources::object_body;
use crate::settings::resources::routes::dry_answer;
use crate::settings::resources::routes::id_of;
use crate::settings::resources::routes::on_disk;
use crate::settings::resources::routes::read_error;
use crate::settings::revision;
use crate::settings::stage::review;
use crate::settings::stage::review::By;
use crate::settings::stage::routes::Done;
use crate::settings::stage::routes::Outcome;
use crate::settings::stage::routes::late;
use crate::settings::stage::routes::not_set_up;
use crate::settings::stage::routes::ok;
use crate::settings::stage::routes::pending_error;
use crate::settings::stage::routes::server_error;
use crate::settings::stage::routes::staging_write;
use crate::settings::stage::routes::texts;
use crate::settings::view as config;
use crate::settings::view::Staging;
use crate::settings::view::View;
use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use serde::Deserialize;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;
/// How long the read may take, waiting for an edit included.
pub(in crate::settings) const DISK_WAIT: Duration = Duration::from_secs(10);

/// `PATCH /admin/endpoints/{id}`'s body, for the OpenAPI document
/// only: the route reads the body itself.
#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "EndpointPatch")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route reads the body itself"
)]
pub(in crate::settings) struct PatchBody {
    /// The connection's own id, if sent: it cannot change.
    id: Option<String>,
    /// `openai`, `anthropic` or `gemini`.
    protocol: Option<String>,
    /// The connection's address; a new one clears the saved key.
    base_url: Option<String>,
    /// A new key, saved encrypted; `"***"` keeps the current one; null
    /// removes it. Left out, like every field of a merge patch.
    #[serde(default)]
    #[schemars(schema_with = "secret")]
    api_key: Option<String>,
    /// Headers to add, change (text, or `"***"` to keep) or remove (null).
    headers: Option<Map<String, Value>>,
    /// Accepted and kept, with no effect.
    #[serde(default)]
    #[schemars(schema_with = "crate::settings::view::entries::any_json")]
    dominion: Option<Value>,
}

resource_dtos! {
    /// `GET /admin/endpoints/{id}`'s answer.
    one pub(in crate::settings) OneAnswer("EndpointOne") {
        /// The connection as it will be once applied.
        endpoint: Item,
        /// The connection as in effect now; null when it does not run.
        running: Option<Detail>,
    }
    /// A patch's answer.
    staged pub(in crate::settings) PatchAnswer("EndpointPatched") {
        /// The connection as staged.
        endpoint: Item,
    }
    /// A patch's answers, for the OpenAPI document only.
    result pub(in crate::settings) PatchResult("EndpointPatchResult", /// Staged.
        Staged(PatchAnswer));
}

/// The revision, and the connection `id` as it will be (with how it runs),
/// when either has it; why, when a file cannot be read.
pub(in crate::settings) type Read = Result<(String, Option<(Item, Option<Detail>)>), String>;

/// The connection `id` read now, with the profile `running_profile`
/// running: as it will be once applied (the staged edit, else the file,
/// its key as it will read), and as it runs.
pub(in crate::settings) fn read(
    view: &View,
    staging: &Staging,
    running_profile: Option<&str>,
    id: &str,
) -> Read {
    let revision = view.revision();
    let now = current(view.settings_file(), &staging.store)?;
    let rows = review::rows_now(view, staging, running_profile)?;
    let live = staging.live.get();
    let running = in_effect(&live)
        .into_iter()
        .find(|endpoint| endpoint.id == id)
        .map(|endpoint| {
            let written = config::object(live.written.table(), &|text| text.to_owned());
            Detail {
                view: endpoint,
                headers: headers(&written, id),
            }
        });
    let listed = now
        .get("endpoint")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("id").and_then(Value::as_str) == Some(id))
        });
    let item = if listed {
        let key = keys::staged(view.settings_file(), &staging.store, id, &var)?;
        let staged = detail(&now, id, key);
        let pending = pending_of(id, &staged, running.as_ref(), &rows);
        Some(Item {
            detail: staged,
            pending,
        })
    } else {
        running.clone().map(|detail| Item {
            detail,
            pending: Some(Pending::Removed),
        })
    };
    Ok((revision, item.map(|item| (item, running))))
}

/// `GET /admin/endpoints/{id}`.
pub(in crate::settings) fn get_one<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let id = match id_of(&request) {
            Ok(id) => id,
            Err(error) => return error.into_response(),
        };
        drop(request);
        let view = Arc::clone(gate.view());
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let running_profile = gate.profiles().running().map(str::to_owned);
        let work = {
            let (view, id) = (Arc::clone(&view), id.clone());
            move || {
                view.notice_hand_edits();
                read(&view, &staging, running_profile.as_deref(), &id)
            }
        };
        match view.edits().run(DISK_WAIT, work).await {
            Ok(Ok((revision, Some((endpoint, running))))) => {
                let answer = ok(&OneAnswer {
                    revision: revision.clone(),
                    endpoint,
                    running,
                });
                revision::with_etag(answer, &revision)
            }
            Ok(Ok((_, None))) => not_found(&id).into_response(),
            Ok(Err(reason)) => pending_error(&reason),
            Err(why) => late("reading the endpoint", &why),
        }
    })
}

/// `PATCH /admin/endpoints/{id}`.
pub(in crate::settings) fn patch_one<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let id = match id_of(&request) {
            Ok(id) => id,
            Err(error) => return error.into_response(),
        };
        let (parts, body) = request.into_parts();
        let caller = By::of(&parts.extensions);
        let asked = match asked(&parts) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let sent = match read_json(&parts, body).await {
            Ok(bytes) => object_body(&bytes, "the connection's keys to change"),
            Err(error) => Err(error),
        };
        let sent = match sent {
            Ok(sent) => sent,
            Err(error) => return error.structured().into_response(),
        };
        let found: Arc<OnceLock<usize>> = Arc::new(OnceLock::new());
        let make = {
            let (found, id) = (Arc::clone(&found), id.clone());
            move |view: &View, staging: &Staging| {
                let mut doc = current(view.settings_file(), &staging.store)
                    .map_err(|why| read_error(&why))?;
                let disk = on_disk(view, staging)?;
                let _ = found.set(change(&mut doc, &id, &sent, &disk)?);
                Ok(body_of(&doc))
            }
        };
        let after = {
            let id = id.clone();
            move |view: &View, staging: &Staging, running: Option<&str>| {
                read(view, staging, running, &id)
            }
        };
        match staging_write(&gate, (asked, caller), make, after).await {
            Ok(Done {
                outcome: Outcome::Staged(staged, _),
                revision,
                after: Some(Ok((_, Some((endpoint, _))))),
            }) => {
                tracing::info!("staged a change to the connection {id}");
                ok(&PatchAnswer {
                    staged: texts(staged),
                    revision,
                    endpoint,
                })
            }
            Ok(Done {
                outcome: Outcome::Staged(..),
                after: Some(Err(reason)),
                ..
            }) => pending_error(&reason),
            Ok(Done {
                outcome: Outcome::DryRun(run),
                revision,
                ..
            }) => dry_answer(run, revision),
            Ok(Done { .. }) => server_error(
                crate::http::error::ErrorCode::ConfigWriteError,
                "an endpoint change staged without its answer",
                "the edit was staged; read the endpoint again",
            ),
            Err(failed) => {
                // `\0` starts no pointer: a problem found before the
                // connection was is about the request as a whole.
                let from = found
                    .get()
                    .map_or_else(|| "\0".to_owned(), |at| format!("/config/endpoint/{at}"));
                failed.repointed(&from).into_response()
            }
        }
    })
}

#[cfg(test)]
#[path = "endpoints-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "endpoints/stage_key-tests.rs"]
mod stage_key_tests;

#[cfg(test)]
#[path = "endpoints-change-tests.rs"]
mod change_tests;

#[cfg(test)]
#[path = "endpoints-keys-tests.rs"]
mod keys_tests;
