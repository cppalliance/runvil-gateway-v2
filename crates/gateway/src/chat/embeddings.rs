//! `POST /v1/embeddings` (S-15.31, C-15.1): OpenAI's embeddings route for
//! key and sign-in cookie holders (the route's access, S-3.2, S-3.6).
//!
//! The request's input is checked first (`input`), before any model is
//! chosen. The model is chosen as S-15.32 says: a `model` named as on the
//! other routes (S-9.11); with none, the first loaded, `ready` local model
//! that makes embeddings, else the usual rules (S-4.1). An online model's
//! request goes to its provider as it is, for a model of kind `embedding`
//! (S-16.4, S-16.5). A local model must be an embedding model (C-11.3,
//! C-15.1); `truncate` and `dimensions` are taken out of the request that
//! goes on, and the answer's vectors must have the width `dimensions`
//! asks for (S-15.35). The model server's answer, its status and headers
//! go back as they came.
//!
//! A model named as the default embedding model, a local model known not
//! to make embeddings, or no model at all may be answered by the default
//! embedding model, which is the helper the Gateway adds on first need and
//! loads whatever `load_on_request` says (S-15.32, S-15.36, [`pick`],
//! `helper`). Inputs the model server refuses as too large are cut and
//! sent again (`retry`, S-15.34).
//!
//! Not built yet (feature 21's later milestones): the wait for a request
//! slot (S-8.12).

use crate::chat::held;
use crate::chat::limits::Clock;
use crate::chat::online;
use crate::chat::online::Route;
use crate::chat::read_object;
use crate::chat::stream::Shape;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::library::hide::public_name;
use crate::llama::models::ModelKind;
use axum::body::Body;
use axum::body::Bytes;
use axum::body::to_bytes;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header;
use axum::http::response::Parts;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
use std::io;
/// The route's path.
const PATH: &str = "/v1/embeddings";

/// The most an embeddings answer may be when its width is checked.
const ANSWER_LIMIT: usize = 512 * 1024 * 1024;

/// Answers `POST /v1/embeddings`.
pub(in crate::chat) async fn handle(gate: &Gate, request: Request) -> Response {
    let answered = match read_object(request).await {
        Ok(body) => answer(gate, body).await,
        Err(error) => Err(error),
    };
    answered.unwrap_or_else(ApiError::into_response)
}

/// The answer to `request`, or the failure before any reply started.
async fn answer(gate: &Gate, mut request: Map<String, Value>) -> Result<Response, ApiError> {
    self::check(&request)?;
    // The helper's wait and load count against the first-word limit from
    // here (S-8.5).
    let clock = Clock::start(gate.chat.limits(), tokio::time::Instant::now());
    // A `model` left out is one that is empty (S-15.32).
    if matches!(request.get("model"), Some(Value::Null))
        || matches!(request.get("model"), Some(Value::String(name)) if name.is_empty())
    {
        request.shift_remove("model");
    }
    let name = match self::pick(gate, &request)? {
        Picked::Online(name) => {
            let started = tokio::time::Instant::now();
            let route = Route::Passed(PATH, Shape::Chat);
            return online::answer(&gate.chat, &name, request, false, started, route).await;
        }
        Picked::Local(name) => name,
        Picked::Helper => self::name(gate, &clock).await?,
    };
    if let Some(kind) = self::kind_of(gate, &name)
        && kind != ModelKind::Embedding
    {
        return Err(kind_mismatch(
            &public_name(&name),
            kind,
            ModelKind::Embedding,
        ));
    }
    let dimensions = request.shift_remove("dimensions");
    // `truncate` is true unless it is `false` (S-15.34).
    let truncate = request.shift_remove("truncate") != Some(Value::Bool(false));
    // In progress from the moment its model is chosen (S-10.10).
    let in_progress = gate.models.request(&name);
    if gate.models.helper_layers(&name).is_some() || gate.models.is_replaced(&name) {
        self::loaded(gate, &clock, &name).await?;
    }
    let response = self::send(gate, &name, &mut request, truncate).await?;
    match dimensions.filter(|wanted| !wanted.is_null()) {
        Some(wanted) if response.status() == StatusCode::OK => {
            let shown = public_name(&name);
            let checked = width_checked(response, &wanted, &shown).await;
            drop(in_progress);
            checked
        }
        _ => Ok(held(response, in_progress)),
    }
}

/// The refusal of a local model of the wrong kind, the route needing a
/// model of kind `wanted` (C-11.3, S-16.5's words).
pub(crate) fn kind_mismatch(shown: &str, kind: ModelKind, wanted: ModelKind) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "kind_mismatch",
        format!(
            "The model `{shown}` is a {} model; this route needs a {} model.",
            kind.name(),
            wanted.name()
        ),
    )
}

/// `response` (a 200, the only answer S-15.35 checks) as it is when its first vector has the width
/// `wanted` (S-15.35), with its length worked out again; else the 400.
async fn width_checked(
    response: Response,
    wanted: &Value,
    shown: &str,
) -> Result<Response, ApiError> {
    let (parts, bytes) = match whole(response).await {
        Ok(read) => read,
        Err(cut) => return Ok(*cut),
    };
    let width = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|answer| first_width(&answer));
    if width.is_none() || width != wanted.as_u64() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorType::InvalidRequest,
            "unsupported_parameter",
            format!("'dimensions' is not supported by {shown}."),
        ));
    }
    Ok(rebuilt(parts, bytes))
}

/// The head and the whole body of `response`. The body comes within the
/// stall limit like any plain reply's (S-8.6); one that breaks or stalls
/// is cut off with nothing added, as the other routes cut one off: that
/// reply is the `Err`.
pub(crate) async fn whole(response: Response) -> Result<(Parts, Bytes), Box<Response>> {
    let (parts, body) = response.into_parts();
    if let Ok(bytes) = to_bytes(body, ANSWER_LIMIT).await {
        return Ok((parts, bytes));
    }
    let cut = futures_util::stream::once(async { Err::<Bytes, _>(io::Error::other("cut off")) });
    Err(Box::new(Response::from_parts(
        parts,
        Body::from_stream(cut),
    )))
}

/// A reply of `parts` with `bytes` as its body, its length worked out again.
pub(crate) fn rebuilt(mut parts: Parts, bytes: Bytes) -> Response {
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::TRANSFER_ENCODING);
    Response::from_parts(parts, Body::from(bytes))
}

/// The width of `answer`'s first vector: a list's length, or a base64
/// text's bytes divided by four; `None` for no vector or a text with other
/// characters.
fn first_width(answer: &Value) -> Option<u64> {
    match answer.get("data")?.get(0)?.get("embedding")? {
        Value::Array(numbers) => u64::try_from(numbers.len()).ok(),
        Value::String(text) => {
            let text = text.trim_end_matches('=');
            let valid = text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/');
            let bytes = u64::try_from(text.len()).ok()? * 3 / 4;
            valid.then_some(bytes / 4)
        }
        _ => None,
    }
}

use crate::chat::on_request;
use crate::llama::loads::idle::auto_layers;
use crate::settings::EmbeddingDevice;
/// The helper's name, adding it first when there is none. The fixed layers
/// are those of the first request to add it (S-15.37).
pub(crate) async fn name(gate: &Gate, clock: &Clock) -> Result<String, ApiError> {
    // A helper an apply just replaced is still going: the new one is
    // added once it has gone (S-15.37).
    // It waits within the request's first-word limit (S-8.5).
    let gone = async {
        let mut changes = gate.models.changes();
        loop {
            changes.borrow_and_update();
            if !gate.models.is_replaced(&gate.loads.embedding_names().name)
                || changes.changed().await.is_err()
            {
                break;
            }
        }
    };
    match clock.first_by() {
        Some(by) => tokio::time::timeout_at(by, gone)
            .await
            .map_err(|_| clock.late_headers())?,
        None => gone.await,
    }
    if let Some(name) = gate.models.helper_name() {
        return Ok(name);
    }
    let layers = match gate.loads.loading().embedding_device {
        EmbeddingDevice::Cpu => 0,
        EmbeddingDevice::Gpu => -1,
        EmbeddingDevice::Auto => auto_layers(&gate.system.card_list().await),
    };
    Ok(gate.loads.add_helper(layers))
}

/// The helper `name` loaded, or the refusal of its load (S-10.28); the
/// wait counts against the first-word limit like any load a request waits
/// for (S-8.5).
pub(crate) async fn loaded(gate: &Gate, clock: &Clock, name: &str) -> Result<(), ApiError> {
    if gate.models.is_ready(name) && !gate.models.has_died(name) {
        return Ok(());
    }
    // A request still holding a helper a setting change just replaced
    // would have to start it again (S-10.13).
    if gate.models.is_replaced(name) {
        return Err(replaced(name));
    }
    let waited = on_request::wait(&gate.loads, clock, name).await;
    if waited.is_err() && gate.models.is_replaced(name) {
        return Err(replaced(name));
    }
    waited
}

/// S-10.13's refusal of a request holding a helper that was replaced.
fn replaced(name: &str) -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "model_busy",
        format!("`{name}` was just removed or replaced; try again"),
    )
}

/// The message of an `input` that is neither text nor a list.
const NOT_TEXT_OR_LIST: &str = "'input' must be a string or array.";

/// The message of a missing or empty `input`.
const REQUIRED: &str = "'input' is required for embeddings.";

/// The message of an item that is not non-empty text or tokens.
const BAD_ITEM: &str = "'input' must be a non-empty string or an array of non-empty strings.";

/// Checks `input`, `encoding_format` and `truncate` of `request`.
pub(crate) fn check(request: &Map<String, Value>) -> Result<(), ApiError> {
    match request.get("input") {
        None | Some(Value::Null) => return Err(ApiError::malformed(REQUIRED)),
        Some(Value::String(text)) if text.is_empty() => {
            return Err(ApiError::malformed(REQUIRED));
        }
        Some(Value::String(_)) => {}
        Some(Value::Array(items)) => items_ok(items)?,
        Some(_) => return Err(ApiError::malformed(NOT_TEXT_OR_LIST)),
    }
    match request.get("encoding_format") {
        None | Some(Value::Null) => {}
        Some(Value::String(format)) if format == "float" || format == "base64" => {}
        Some(_) => {
            return Err(ApiError::malformed(
                "'encoding_format' must be 'float' or 'base64'.",
            ));
        }
    }
    match request.get("truncate") {
        None | Some(Value::Bool(_)) => Ok(()),
        Some(_) => Err(ApiError::malformed("'truncate' must be a boolean.")),
    }
}

/// The items of a list `input`: a list of whole numbers is one item of
/// tokens; otherwise each element must be non-empty text or a non-empty
/// list of whole numbers.
fn items_ok(items: &[Value]) -> Result<(), ApiError> {
    if items.is_empty() {
        return Err(ApiError::malformed(REQUIRED));
    }
    if items.iter().all(is_whole) {
        return Ok(());
    }
    let fine = |item: &Value| match item {
        Value::String(text) => !text.is_empty(),
        Value::Array(tokens) => !tokens.is_empty() && tokens.iter().all(is_whole),
        _ => false,
    };
    if items.iter().all(fine) {
        Ok(())
    } else {
        Err(ApiError::malformed(BAD_ITEM))
    }
}

/// Whether `value` is a whole number.
fn is_whole(value: &Value) -> bool {
    value.is_i64() || value.is_u64()
}

use crate::chat::Chosen;
use crate::chat::chosen;
use crate::chat::with_known;
use crate::library::names::Forms;
/// The model that answers.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    /// An online model.
    Online(String),
    /// A local model, started as any other is.
    Local(String),
    /// The default embedding helper, to be added if it is not there.
    Helper,
}

/// The model that answers `request`, whose empty `model` has been taken
/// out (S-15.32).
pub(crate) fn pick(gate: &Gate, request: &Map<String, Value>) -> Result<Picked, ApiError> {
    let default = || default_model(gate);
    if let Some(Value::String(model)) = request.get("model") {
        if gate.loads.embedding_names().is_form(model) && !exactly_named(gate, model) {
            return Ok(default());
        }
        return Ok(match chosen(gate, request, true, Forms::Aliases)? {
            Chosen::Local(name) => local(gate, name),
            Chosen::Online(name) => Picked::Online(name),
        });
    }
    if let Some(first) = first_embedding(gate) {
        return Ok(local(gate, first));
    }
    let Some(only) = only_known(gate) else {
        return Ok(default());
    };
    Ok(match only {
        Chosen::Local(name) => local(gate, name),
        Chosen::Online(name)
            if online_kind(gate, &name).is_some_and(|kind| kind != "embedding") =>
        {
            default()
        }
        Chosen::Online(name) => Picked::Online(name),
    })
}

/// The local model `name` chosen: the default embedding model instead when
/// it is known not to make embeddings, the helper when it is the helper.
fn local(gate: &Gate, name: String) -> Picked {
    if makes_no_embeddings(gate, &name) {
        default_model(gate)
    } else if gate.models.helper_layers(&name).is_some() {
        Picked::Helper
    } else {
        Picked::Local(name)
    }
}

/// The default embedding model (S-15.36): a configured model with exactly
/// its name, else the helper.
fn default_model(gate: &Gate) -> Picked {
    if gate.loads.embedding_configured() {
        Picked::Local(gate.loads.embedding_names().name)
    } else {
        Picked::Helper
    }
}

/// Whether a model, local or online, has exactly the name `name`.
fn exactly_named(gate: &Gate, name: &str) -> bool {
    gate.chat.providers.has(name)
        || gate
            .models
            .known_in(&gate.library.order())
            .iter()
            .any(|known| known == name)
}

/// The one model the Gateway knows, local or online, when it knows exactly
/// one. The helper is nobody's model to know: the answer never depends on
/// whether it was added earlier (S-15.32).
fn only_known(gate: &Gate) -> Option<Chosen> {
    with_known(gate, true, |(local, online, ..)| {
        let mut names: Vec<Chosen> = local
            .iter()
            .filter(|name| gate.models.helper_layers(name).is_none())
            .map(|name| Chosen::Local(name.clone()))
            .chain(online.iter().map(|name| Chosen::Online(name.clone())))
            .collect();
        if names.len() == 1 { names.pop() } else { None }
    })
}

/// The first loaded, `ready` local model that makes embeddings.
fn first_embedding(gate: &Gate) -> Option<String> {
    gate.models
        .running()
        .into_iter()
        .find(|name| kind_of(gate, name) == Some(ModelKind::Embedding))
}

/// Whether the local model `name` is known not to make embeddings: its
/// kind is known and is another (a model whose file cannot be read yet is
/// asked as named).
fn makes_no_embeddings(gate: &Gate, name: &str) -> bool {
    kind_of(gate, name).is_some_and(|kind| kind != ModelKind::Embedding)
}

/// The kind of the local model `name` when it is known now: as listed
/// while it is ready (its file read at the load, S-9.16), else as its
/// entry's `kind` says; `None` when neither tells (nothing is read from
/// disk, decision 505).
pub(in crate::chat) fn kind_of(gate: &Gate, name: &str) -> Option<ModelKind> {
    gate.models.listed_kind(name).or_else(|| {
        gate.library
            .local_models()
            .iter()
            .find(|entry| entry.name == name)
            .and_then(|entry| entry.kind.as_deref())
            .map(|kind| ModelKind::of(Some(kind)))
    })
}

/// The kind of the online model `name`.
fn online_kind(gate: &Gate, name: &str) -> Option<String> {
    gate.chat
        .providers
        .get()
        .models
        .iter()
        .find(|model| model.name == name)
        .map(|model| model.kind.clone())
}

use crate::chat::Ask;
use crate::chat::count::STEP_LIMIT;
use crate::chat::count::step;
use crate::chat::llama_routes::TOKENIZE;
use crate::chat::ready;
use crate::chat::relayed;
use serde_json::json;
/// How many times the inputs are sent again.
const RETRIES: usize = 2;

/// `request`'s answer from the model `name`, shortened and sent again
/// while the model server refuses an input as too large (S-15.34). The
/// model server's refusals are errors here, as S-4.18 makes them.
pub(crate) async fn send(
    gate: &Gate,
    name: &str,
    request: &mut Map<String, Value>,
    truncate: bool,
) -> Result<Response, ApiError> {
    let mut outcome = relayed(gate, name, Ask::Post(PATH, request, None)).await;
    if !truncate {
        return outcome;
    }
    let original = request.get("input").cloned().unwrap_or(Value::Null);
    let mut shortening = Shortening::new(&original);
    let mut limit: Option<usize> = None;
    for _ in 0..RETRIES {
        let Err(refusal) = &outcome else {
            break;
        };
        if refusal.status() != StatusCode::BAD_REQUEST
            && refusal.status() != StatusCode::INTERNAL_SERVER_ERROR
        {
            break;
        }
        let Some(seen) = limit_of(refusal.message()) else {
            break;
        };
        let smallest = limit.map_or(seen, |limit| limit.min(seen));
        limit = Some(smallest);
        let Some(input) = shortening.cut(gate, name, smallest).await else {
            break;
        };
        request.insert("input".to_owned(), input);
        outcome = relayed(gate, name, Ask::Post(PATH, request, None)).await;
    }
    outcome
}

/// The limit a refusal's message gives, in tokens (S-15.34): the batch
/// size, the context size, or the available context size less one.
fn limit_of(text: &str) -> Option<usize> {
    let after = |marker: &str| {
        let rest = &text[text.find(marker)? + marker.len()..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<usize>().ok()
    };
    after(
        " tokens) is too large to process. increase the physical batch size (current batch size: ",
    )
    .or_else(|| after(" tokens) is larger than the max context size ("))
    .or_else(|| {
        after(" tokens) exceeds the available context size (").map(|size| size.saturating_sub(1))
    })
}

/// What one item of the original input is.
enum Item {
    /// Text, which may be tokenized and cut; its tokens as the model
    /// makes them (with and without the special tokens) once asked, kept
    /// across retries.
    Text {
        text: String,
        full: Option<Vec<i64>>,
        plain: Option<Vec<i64>>,
    },
    /// A list, which is kept.
    Kept(Value),
}

/// The items of the original input and how they are put together again.
struct Shortening {
    /// `None` when the input holds anything but text and lists: it is not
    /// cut.
    items: Option<Vec<Item>>,
    /// Whether the input was one text (then one item gives the input).
    single: bool,
}

impl Shortening {
    fn new(input: &Value) -> Self {
        let item = |value: &Value| match value {
            Value::String(text) => Some(Item::Text {
                text: text.clone(),
                full: None,
                plain: None,
            }),
            Value::Array(_) => Some(Item::Kept(value.clone())),
            _ => None,
        };
        match input {
            Value::String(_) => Self {
                items: item(input).map(|item| vec![item]),
                single: true,
            },
            // A list of whole numbers is one item of tokens (S-15.31).
            Value::Array(list) if list.iter().all(Value::is_i64) => Self {
                items: Some(vec![Item::Kept(input.clone())]),
                single: false,
            },
            Value::Array(list) => Self {
                items: list.iter().map(item).collect(),
                single: false,
            },
            _ => Self {
                items: None,
                single: false,
            },
        }
    }

    /// The input cut to `limit` tokens, or `None` when nothing was cut or
    /// a tokenize call failed.
    async fn cut(&mut self, gate: &Gate, name: &str, limit: usize) -> Option<Value> {
        let single = self.single;
        let items = self.items.as_mut()?;
        let mut cut_any = false;
        let mut out = Vec::with_capacity(items.len());
        for item in items.iter_mut() {
            match item {
                Item::Kept(value) => out.push(value.clone()),
                Item::Text { text, full, plain } => {
                    match cut_text(gate, name, (text, full, plain), limit).await? {
                        Some(tokens) => {
                            cut_any = true;
                            out.push(json!(tokens));
                        }
                        None => out.push(Value::String(text.clone())),
                    }
                }
            }
        }
        if !cut_any {
            return None;
        }
        if single {
            out.pop()
        } else {
            Some(Value::Array(out))
        }
    }
}

/// The text cut to `limit` tokens: `Some(Some(tokens))` when it was cut,
/// `Some(None)` when it is kept as it is, `None` when a tokenize call
/// failed.
async fn cut_text(
    gate: &Gate,
    name: &str,
    (text, full, plain): (&str, &mut Option<Vec<i64>>, &mut Option<Vec<i64>>),
    limit: usize,
) -> Option<Option<Vec<i64>>> {
    // The shortcut: ASCII text no longer than the limit less 8 is kept.
    if text.is_ascii() && text.len() + 8 <= limit {
        return Some(None);
    }
    if full.is_none() {
        *full = Some(tokenize(gate, name, text, true).await?);
    }
    let all = full.as_deref().unwrap_or_default();
    if all.len() <= limit {
        return Some(None);
    }
    if plain.is_none() {
        *plain = Some(tokenize(gate, name, text, false).await?);
    }
    let bare = plain.as_deref().unwrap_or_default();
    let special = all.len().saturating_sub(bare.len());
    // The plain tokens must appear inside the full ones, starting at a
    // position from 0 up to the number of special tokens.
    let at = (0..=special).find(|&at| all.get(at..at + bare.len()) == Some(bare));
    match at {
        Some(at) if limit > special => {
            let mut tokens = all[..at].to_vec();
            tokens.extend_from_slice(&bare[..limit - special]);
            tokens.extend_from_slice(&all[at + bare.len()..]);
            Some(Some(tokens))
        }
        _ => Some(None),
    }
}

/// `text` as the model makes tokens of it, `special` for its special
/// tokens; `None` when the call failed.
async fn tokenize(gate: &Gate, name: &str, text: &str, special: bool) -> Option<Vec<i64>> {
    let (upstream, _) = ready(&gate.models, name).ok()?;
    let asked = json!({"content": text, "add_special": special});
    let (status, answer) = step(&gate.chat, &upstream, TOKENIZE, &asked, STEP_LIMIT).await?;
    if !(200..=299).contains(&status) {
        return None;
    }
    answer
        .get("tokens")?
        .as_array()?
        .iter()
        .map(Value::as_i64)
        .collect()
}

#[cfg(test)]
#[path = "embeddings/helper-tests.rs"]
mod helper_tests;

#[cfg(test)]
#[path = "embeddings/retry-tests.rs"]
mod retry_tests;
