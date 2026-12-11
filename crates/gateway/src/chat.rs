//! `POST /v1/chat/completions` for the local models (C-4.1 to C-4.5,
//! S-4.2, S-4.3), and the other model-round routes that share its relay:
//! old-style completions ([`mod@completions`], S-4.4), Responses
//! ([`responses`], S-4.9) and Anthropic Messages ([`messages`], S-4.6 to
//! S-4.8).
//!
//! The body must be a JSON object (S-4.2); its key order is kept (S-5.16).
//! The model is chosen by its exact name, an alias, a model file's public
//! name or, with the key or the cookie, a forgiving name ([`choose`], S-9.10,
//! S-9.13), or, with no `model`, as S-4.1 says; a model the
//! library found on disk and never loaded is `model_not_loaded`. A known model that is not
//! ready is answered at once, before any stream starts (S-10.3): 503 `model_provisioning` while it downloads
//! (S-18.34) and, for a start-up model, while llama.cpp is installed
//! automatically (S-13.41), `model_loading` while it starts, `model_not_loaded`
//! otherwise, each with `Retry-After: 5` (C-11.3). A ready model's server
//! gets the body S-5.13 builds, with thinking switched for its chat
//! template (S-6.13, S-6.15), and its reply is passed on
//! ([`upstream`], [`stream`]) within the first-word and stall limits
//! ([`limits`], S-8.5, S-8.6).
//!
//! A model whose model server died is loaded again first, and the request
//! then goes to the new model server (S-1.17); with `[local]
//! load_on_request` a model that is not ready is loaded for the request
//! the same way ([`mod@on_request`], S-10.2). A request that could not
//! connect at all is sent once more, after that same check (S-1.13).
//!
//! A chat to a local model is checked first ([`checks`], S-5.1: the model's
//! kind, S-5.3, S-5.8 to S-5.12). Not built yet (LATER.md): the clean-up of
//! section 5 (S-5.13 on), waiting for
//! a request slot and its time limit (S-8.12, S-8.14), the early stream's
//! `: queued`, `: admitted` and request id (S-8.2), prompt progress
//! (S-8.3). A chat naming an online model, or an alias of one, goes to its
//! provider instead ([`online`]).

mod body;
mod checks;
mod completions;
mod count;
mod embeddings;
mod limits;
mod llama_props;
mod llama_routes;
mod messages;
mod on_request;
pub(crate) mod online;
mod rerank;
mod responses;
mod routes;
mod sse;
mod stream;
mod thinking;
mod upstream;
pub(crate) mod web_search;

pub(crate) use self::limits::Limits;
use self::on_request::Held;
use self::on_request::Sent;
use self::stream::Shape;
use crate::http::Gate;
use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::registry::Credential;
use crate::library::hide::hide_paths;
use crate::library::hide::is_location;
use crate::library::hide::public_name;
use crate::library::names::Forms;
use crate::llama::install::percent;
use crate::llama::models::InProgress;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::StreamExt as _;
use serde_json::Map;
use serde_json::Value;
use std::fmt::Write as _;
use std::time::Duration;
/// How long connecting to a model server may take.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);

/// How long an unused connection to a model server is kept (S-1.13).
const IDLE_LIMIT: Duration = Duration::from_secs(2);

/// What the chat route needs; one per Gateway.
#[derive(Debug)]
pub(crate) struct Relay {
    /// The client for model servers: no proxy, no redirects.
    client: reqwest::Client,
    /// The keep-alive interval and the reply limits (S-8.1, S-8.5, S-8.6),
    /// replaced at apply and read at each request (S-2.9).
    limits: std::sync::RwLock<Limits>,
    /// The connections and online models, and the client for providers
    /// (section 16).
    pub(crate) providers: self::online::Providers,
    /// The web search in effect and the client for its provider
    /// (`POST /v1/tools/web_search`, S-23.9).
    pub(crate) search: self::web_search::Search,
}

impl Relay {
    /// A relay keeping to `limits`.
    pub(crate) fn new(limits: Limits) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_LIMIT)
            .pool_idle_timeout(IDLE_LIMIT)
            .build()
            .map_err(|error| format!("cannot make an HTTP client ({error})"))?;
        Ok(Self {
            client,
            limits: std::sync::RwLock::new(limits),
            providers: self::online::Providers::new()?,
            search: self::web_search::Search::new()?,
        })
    }

    /// The limits in effect, for a request starting now.
    pub(crate) fn limits(&self) -> Limits {
        *self
            .limits
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Takes `limits` from the next request on (an apply, S-2.9).
    pub(crate) fn set_limits(&self, limits: Limits) {
        *self
            .limits
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = limits;
    }
}

/// Answers `POST /v1/chat/completions` ([`monitored`]).
async fn completions(gate: &Gate, request: Request) -> Response {
    monitored(gate, request, Round::Chat).await
}

/// A model-round route the request monitor records (S-21.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Round {
    /// `POST /v1/chat/completions`.
    Chat,
    /// `POST /v1/completions`.
    Completions,
    /// `POST /v1/responses`.
    Responses,
    /// `POST /v1/messages`, its errors in Anthropic's shape (S-4.8).
    Messages,
}

/// Answers a request on the model-round route `round`. A body that is a
/// JSON object is recorded in the request monitor while it is on, refused
/// or not, and its reply carries the row's id (S-21.14, S-21.24);
/// recording never changes the answer.
async fn monitored(gate: &Gate, request: Request, round: Round) -> Response {
    let arrived = std::time::Instant::now();
    let credential = request.extensions().get::<Credential>().copied();
    let route = request.uri().path().to_owned();
    let refusal = |error: ApiError| match round {
        Round::Messages => self::messages::response(error),
        _ => error.into_response(),
    };
    let body = match read_object(request).await {
        Ok(body) => body,
        Err(error) => return refusal(error),
    };
    let with_key = matches!(
        credential,
        Some(Credential::Key | Credential::NamedKey(..) | Credential::Cookie)
    );
    let recording = gate.monitor.start(&route, &body, with_key, arrived);
    let keyless = credential == Some(Credential::Nothing);
    let answered = match round {
        Round::Chat => answer(gate, credential, body, recording.as_ref()).await,
        Round::Completions => {
            self::completions::answer(gate, (keyless, with_key), body, recording.as_ref()).await
        }
        Round::Responses => {
            self::responses::answer(gate, (keyless, with_key), body, recording.as_ref()).await
        }
        Round::Messages => {
            self::messages::answer(gate, (keyless, with_key), body, recording.as_ref()).await
        }
    };
    let response = answered.unwrap_or_else(refusal);
    match recording {
        Some(recording) => recording.reply(response),
        None => response,
    }
}

/// The request's body, which must be a JSON object (S-4.2).
async fn read_object(request: Request) -> Result<Map<String, Value>, ApiError> {
    object_of(&read_body(request).await?)
}

/// `bytes` as the JSON object a body must be (S-4.2).
fn object_of(bytes: &[u8]) -> Result<Map<String, Value>, ApiError> {
    let request: Value = serde_json::from_slice(bytes)
        .map_err(|error| ApiError::malformed(format!("request body is not valid JSON: {error}")))?;
    match request {
        Value::Object(request) => Ok(request),
        _ => Err(ApiError::malformed("request body must be a JSON object")),
    }
}

/// The answer to `request`, let in by `credential`, or the failure before
/// any reply started; `recording` learns the local model chosen.
async fn answer(
    gate: &Gate,
    credential: Option<Credential>,
    mut request: Map<String, Value>,
    recording: Option<&crate::log::monitor::Recording>,
) -> Result<Response, ApiError> {
    let keyless = credential == Some(Credential::Nothing);
    // Forgiving names only with the key or the cookie (S-9.11, S-3.2).
    let forgiving = matches!(
        credential,
        Some(Credential::Key | Credential::NamedKey(..) | Credential::Cookie)
    );
    // `n` comes right after the body, before the model (S-5.2).
    self::online::count(&mut request)?;
    let name = match chosen(gate, &request, forgiving, Forms::Aliases)? {
        Chosen::Local(name) => name,
        Chosen::Online(name) => {
            let started = tokio::time::Instant::now();
            return self::online::answer(
                &gate.chat,
                &name,
                request,
                keyless,
                started,
                self::online::Route::Chat,
            )
            .await;
        }
    };
    if let Some(recording) = recording {
        recording.chose_local(&name);
    }
    // S-5.1 steps 4 and 5, before anything is loaded or switched, and the
    // model's kind (C-11.3).
    self::checks::kind(gate, &name)?;
    self::checks::before_switch(&request)?;
    self::checks::before_load(&request)?;
    self::checks::tools_refused(gate, &name, &request).await?;
    // In progress from the moment its model is chosen (S-10.10).
    let in_progress = gate.models.request(&name);
    // Several answers are asked one after another (S-5.27); the model
    // counts one request in progress throughout (S-5.30).
    let response = if self::wanted(&request) > 1 {
        self::several_answer(gate, &name, &request).await?
    } else {
        relayed(gate, &name, Ask::Chat(&request)).await?
    };
    Ok(held(response, in_progress))
}

/// What a request asks of its model's server.
#[derive(Debug, Clone, Copy)]
enum Ask<'a> {
    /// A chat, its body built as S-5.13 says.
    Chat(&'a Map<String, Value>),
    /// An old-style completion, its body as S-4.4 says.
    Completions(&'a Map<String, Value>),
    /// `POST` to the path with the body as S-4.2 says
    /// ([`llama_routes::passed`]); a route that streams gives its shape.
    Post(&'static str, &'a Map<String, Value>, Option<Shape>),
    /// `GET` the path, without the caller's query.
    Get(&'static str),
}

impl Ask<'_> {
    /// The shape of its route, when it has one: the error events and reply
    /// changes of a route that streams.
    fn shape(self) -> Option<Shape> {
        match self {
            Self::Chat(_) => Some(Shape::Chat),
            Self::Completions(request) => Some(Shape::Completions {
                usage: self::completions::wants_usage(request),
            }),
            Self::Post(_, _, shape) => shape,
            Self::Get(_) => None,
        }
    }
}

/// The answer of `name`'s model server to `ask`, its errors naming the
/// model as a caller sees it. A request that certainly never left is sent
/// once more, to a model server started again if this one died (S-1.13,
/// S-1.17).
async fn relayed(gate: &Gate, name: &str, ask: Ask<'_>) -> Result<Response, ApiError> {
    // The first-word clock starts here (S-8.5).
    let started = tokio::time::Instant::now();
    let sent = send(gate, name, ask, started).await;
    match sent {
        Err(error) if error.code() == CONNECT_FAILED => send(gate, name, ask, started).await,
        sent => sent,
    }
    .map_err(|error| named_as(error, name))
}

/// The model `request` names (S-4.1, `choose::choose`), matched against
/// the local models the library and the states know, the online models, the
/// aliases in effect and, with `forgiving` (the key or the cookie), the
/// library's keys for forgiving names (S-9.11), all read from memory
/// (decision 505).
fn chosen(
    gate: &Gate,
    request: &Map<String, Value>,
    forgiving: bool,
    forms: Forms,
) -> Result<Chosen, ApiError> {
    with_known(gate, forgiving, |known| {
        self::choose(&gate.models, known, request, forms)
    })
}

/// `then` given what a name is matched against (S-9.10): the local models
/// in the library's order, the online models, the aliases and, with
/// `forgiving`, the library's keys for forgiving names.
fn with_known<T>(gate: &Gate, forgiving: bool, then: impl FnOnce(self::Known<'_>) -> T) -> T {
    let local = gate.models.known_in(&gate.library.order());
    let online: Vec<String> = gate
        .chat
        .providers
        .get()
        .models
        .iter()
        .map(|model| model.name.clone())
        .collect();
    let aliases = gate.library.aliases();
    let keyed = forgiving.then(|| gate.library.keyed());
    then((&local, &online, &aliases, keyed.as_deref()))
}

/// `error` about the model `name` as a caller sees it (S-3.9, S-3.10): a
/// model named by its file's location is named by its public name (S-9.9),
/// and no path is shown; other errors are kept as they are.
fn named_as(error: ApiError, name: &str) -> ApiError {
    if !is_location(name) {
        return error;
    }
    let shown = public_name(name);
    error.map_message(|message| hide_paths(&message.replace(name, &shown)))
}

/// The code of a request that could not connect to its model server.
const CONNECT_FAILED: &str = "upstream_connect";

/// Sends `ask` to the model server of `name`, started again first if it
/// died (S-1.17), its first-word clock started at `started` (S-8.5).
async fn send(
    gate: &Gate,
    name: &str,
    ask: Ask<'_>,
    started: tokio::time::Instant,
) -> Result<Response, ApiError> {
    if self::on_request::needs(gate, name) {
        // A request that streams waits inside its early stream (S-8.2),
        // unless its load downloads (S-8.2's exception, S-18).
        if let Some(held) = Held::of(ask)
            && !gate.loads.would_download(name).await
        {
            return self::on_request::send_early(gate, name, held, started).await;
        }
        let clock = self::limits::Clock::start(gate.chat.limits(), started);
        self::on_request::wait(&gate.loads, &clock, name).await?;
    }
    self::on_request::installing(&gate.loads, &gate.models, name)?;
    let (upstream, own_parallel) = ready(&gate.models, name)?;
    // Its errors, mid-stream ones included, name it by its public name.
    let shown = public_name(name);
    let words = self::on_request::words_of(&gate.library, name, ask, &upstream).await;
    match self::on_request::sent(
        &gate.models,
        name,
        ask,
        (&upstream, own_parallel),
        words.as_deref(),
    ) {
        Sent::Post(path, body) => {
            let shape = ask.shape();
            self::upstream::send(&gate.chat, &shown, &upstream, (path, &body, shape), started).await
        }
        Sent::Get(path) => self::upstream::get(&gate.chat, &shown, &upstream, path, started).await,
    }
}

/// `response`, still counted in progress until its body's last byte has
/// been sent or dropped (S-10.10).
fn held(response: Response, in_progress: InProgress) -> Response {
    let (parts, body) = response.into_parts();
    let body = body.into_data_stream().map(move |chunk| {
        let _counted = &in_progress;
        chunk
    });
    Response::from_parts(parts, Body::from_stream(body))
}

/// The request's JSON body ([`read_json`]).
async fn read_body(request: Request) -> Result<Vec<u8>, ApiError> {
    let (parts, body) = request.into_parts();
    read_json(&parts, body).await
}

/// How to reach `name`'s model server, with its entry's own
/// `parallel_tool_calls` (S-5.13), or the 503 for a model that is not
/// ready (S-10.3, S-18.34, C-11.3).
fn ready(models: &Models, name: &str) -> Result<(Upstream, Option<bool>), ApiError> {
    let unavailable = |code: &'static str, message: String| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorType::Server,
            code,
            message,
        )
        .retry_after()
    };
    let not_loaded = || {
        unavailable(
            "model_not_loaded",
            format!(
                "The model `{name}` is not loaded, and loading the model a request names is turned off ([local] load_on_request). Load it first with POST /admin/load-model, or turn load_on_request on."
            ),
        )
    };
    let Some(found) = models.find(name) else {
        return Err(not_loaded());
    };
    match found.state {
        State::Ready => found
            .upstream
            .map(|upstream| (upstream, found.parallel_tool_calls))
            .ok_or_else(not_loaded),
        State::Loading => Err(unavailable(
            "model_loading",
            format!("model is loading: {name}"),
        )),
        State::Downloading => {
            let mut message = format!("model is downloading: {name}");
            if let Some((done, total)) = found.download.filter(|(_, total)| *total > 0) {
                let _ = write!(message, " ({}% done)", percent(done, total));
            }
            Err(unavailable("model_provisioning", message))
        }
        // A start-up model waiting for its turn is still starting (S-1.2, C-11.3).
        State::Unloaded if found.waiting => Err(unavailable(
            "model_loading",
            format!("model is loading: {name}"),
        )),
        State::Unloaded | State::Failed => Err(not_loaded()),
    }
}

use crate::library::names::Keyed;
use crate::library::names::Matcher;
use crate::library::names::Reached;
use crate::library::names::missing;
use crate::settings::Alias;
/// The model a request chooses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// A local model, by its own name, which is what goes on (S-9.10).
    Local(String),
    /// An online model, by its name (section 16).
    Online(String),
}

/// What a name is matched against: every local model's name in the
/// library's order (the states' other models after them), the online
/// models' names, the aliases in effect, and the library's keys for
/// forgiving names when the caller may use them (S-9.11).
pub(crate) type Known<'a> = (&'a [String], &'a [String], &'a [Alias], Option<&'a [Keyed]>);

/// The model `request` names among `known` (S-4.1, S-9.10) on a route
/// taking `forms` (S-9.11), the states `models` saying which are loaded
/// and running; the log says which model another name matched.
pub(crate) fn choose(
    models: &Models,
    known: Known<'_>,
    request: &Map<String, Value>,
    forms: Forms,
) -> Result<Chosen, ApiError> {
    let (local, online, _, _) = known;
    match request.get("model") {
        Some(Value::String(name)) => reached(models, known, name, forms),
        None | Some(Value::Null) => {
            if local.len() + online.len() == 1 {
                if let Some(only) = local.first() {
                    return Ok(Chosen::Local(only.clone()));
                }
                if let Some(only) = online.first() {
                    return Ok(Chosen::Online(only.clone()));
                }
            }
            let mut running = models.running();
            match running.len() {
                1 => Ok(Chosen::Local(running.remove(0))),
                0 => Err(ApiError::malformed(
                    "No model loaded. Load one with POST /admin/load-model first, or name one in `model`.",
                )),
                _ => Err(ApiError::malformed(
                    "`model` is required when more than one model is loaded",
                )),
            }
        }
        Some(_) => Err(ApiError::malformed("`model` must be a string")),
    }
}

/// The model the name `name` reaches among `known` on a route taking
/// `forms` (S-9.10, S-9.11), or the 404 when it reaches none.
pub(crate) fn reached(
    models: &Models,
    (local, online, aliases, forgiving): Known<'_>,
    name: &str,
    forms: Forms,
) -> Result<Chosen, ApiError> {
    let loaded = |name: &str| models.is_ready(name);
    let matcher = Matcher {
        local,
        online,
        aliases,
        loaded: &loaded,
        code: &|_| None,
        forgiving,
    };
    let reached = matcher.reach(name, forms);
    let chosen = match &reached {
        Reached::Local(found) => Chosen::Local(found.clone()),
        Reached::Online(found) => Chosen::Online(found.clone()),
        Reached::QuantMissing(quant) => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "model_not_found",
                quant.message(),
            ));
        }
        Reached::Dangling(_) | Reached::Nothing => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "model_not_found",
                format!("The model `{}` does not exist.", missing(name, &reached)),
            ));
        }
    };
    let (Chosen::Local(found) | Chosen::Online(found)) = &chosen;
    if found != name {
        tracing::info!("model \"{name}\" matched model \"{found}\"");
    }
    Ok(chosen)
}

/// The reason for a number with a fractional part.
pub(crate) const FRACTION: &str = "must be a whole number, not a fraction";

/// The reason for anything else that is not a whole number.
pub(crate) const NOT_WHOLE: &str = "must be a whole number";

/// The reason for a value that is not a boolean.
pub(crate) const NOT_BOOLEAN: &str = "must be true or false";

/// The texts that are booleans, false ones first.
const FALSE_TEXTS: [&str; 6] = ["0", "off", "f", "false", "n", "no"];
const TRUE_TEXTS: [&str; 6] = ["1", "on", "t", "true", "y", "yes"];

/// `value` as a whole number, or the reason it is not one. A number too
/// large for `i64` counts as `i64::MAX` (or `i64::MIN` below zero): only
/// its side of any limit matters.
pub(crate) fn whole(value: &Value) -> Result<i64, &'static str> {
    match value {
        Value::Bool(flag) => Ok(i64::from(*flag)),
        Value::Number(number) => {
            if let Some(n) = number.as_i64() {
                return Ok(n);
            }
            if number.as_u64().is_some() {
                return Ok(i64::MAX);
            }
            match number.as_f64() {
                Some(float) if float.fract() != 0.0 => Err(FRACTION),
                Some(float) if float.abs() < 1e15 => {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "a whole number well inside i64's range"
                    )]
                    let n = float as i64;
                    Ok(n)
                }
                Some(float) if float > 0.0 => Ok(i64::MAX),
                Some(_) => Ok(i64::MIN),
                None => Err(NOT_WHOLE),
            }
        }
        Value::String(text) => whole_text(text.trim()).ok_or(NOT_WHOLE),
        _ => Err(NOT_WHOLE),
    }
}

/// Text holding only digits with an optional sign, as a number; too large
/// to hold counts as far beyond any limit.
fn whole_text(text: &str) -> Option<i64> {
    let (negative, digits) = match text.strip_prefix(['-', '+']) {
        Some(digits) => (text.starts_with('-'), digits),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse::<i64>().unwrap_or(i64::MAX);
    Some(if negative { -n } else { n })
}

/// `value` as a boolean, or the reason it is not one.
pub(crate) fn boolean(value: &Value) -> Result<bool, &'static str> {
    match value {
        Value::Bool(flag) => Ok(*flag),
        Value::Number(number) => match (number.as_u64(), number.as_f64()) {
            (Some(0), _) => Ok(false),
            (Some(1), _) => Ok(true),
            (None, Some(n)) if n.abs() < f64::EPSILON => Ok(false),
            (None, Some(n)) if (n - 1.0).abs() < f64::EPSILON => Ok(true),
            _ => Err(NOT_BOOLEAN),
        },
        Value::String(text) => {
            let text = text.trim().to_ascii_lowercase();
            if FALSE_TEXTS.contains(&text.as_str()) {
                Ok(false)
            } else if TRUE_TEXTS.contains(&text.as_str()) {
                Ok(true)
            } else {
                Err(NOT_BOOLEAN)
            }
        }
        _ => Err(NOT_BOOLEAN),
    }
}

use axum::http::HeaderValue;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::CONTENT_TYPE;
/// The seed value that means "random" (S-5.15).
const RANDOM: i128 = 4_294_967_295;

/// The most a plain answer may be, as the reply of one model server.
const LIMIT: usize = 64 << 20;

/// How many answers `request` asks for: its `n` (S-5.2 wrote it back as a
/// plain whole number), else 1.
pub(crate) fn wanted(request: &Map<String, Value>) -> u64 {
    request.get("n").and_then(Value::as_u64).unwrap_or(1)
}

/// The `seed` of answer `index` (counting from 0) when the request's own is
/// `seed` (S-5.28): the first as sent, a random one always the same, else
/// the 32-bit value plus `index`, modulo 4294967295.
pub(crate) fn seed_of(seed: &Value, index: u64) -> Value {
    let Some(whole) = self::body::whole(seed) else {
        return seed.clone();
    };
    let bits = whole.rem_euclid(1 << 32);
    if index == 0 || bits == RANDOM {
        return seed.clone();
    }
    let next = (bits + i128::from(index)) % RANDOM;
    Value::from(u64::try_from(next).unwrap_or(0))
}

/// The reply made of `answers` (S-5.29), or `None` when one has no choice.
pub(crate) fn combine(answers: &[Value]) -> Option<Value> {
    let mut reply = answers.first()?.clone();
    let mut choices = Vec::new();
    for (index, answer) in answers.iter().enumerate() {
        let mut choice = answer.get("choices")?.as_array()?.first()?.clone();
        choice
            .as_object_mut()?
            .insert("index".to_owned(), Value::from(index));
        choices.push(choice);
    }
    let count = |answer: &Value, key: &str| {
        answer
            .get("usage")
            .and_then(|usage| usage.get(key))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    };
    let prompt = answers
        .iter()
        .map(|answer| count(answer, "prompt_tokens"))
        .rfind(|tokens| *tokens > 0)
        .unwrap_or(0);
    let completion: u64 = answers
        .iter()
        .map(|answer| count(answer, "completion_tokens"))
        .sum();
    let mut usage = Map::new();
    usage.insert("prompt_tokens".to_owned(), Value::from(prompt));
    usage.insert("completion_tokens".to_owned(), Value::from(completion));
    usage.insert("total_tokens".to_owned(), Value::from(prompt + completion));
    if let Some(details) = reply
        .get("usage")
        .and_then(|usage| usage.get("prompt_tokens_details"))
    {
        usage.insert("prompt_tokens_details".to_owned(), details.clone());
    }
    let object = reply.as_object_mut()?;
    object.insert("choices".to_owned(), Value::Array(choices));
    object.insert("usage".to_owned(), Value::Object(usage));
    object.remove("timings");
    Some(reply)
}

/// The answers to `request`, `wanted` of them, as one reply (S-5.27). An
/// error reply to any answer is the whole reply (S-5.30).
pub(crate) async fn several_answer(
    gate: &Gate,
    name: &str,
    request: &Map<String, Value>,
) -> Result<Response, ApiError> {
    let cut = || {
        upstream::transport(
            &format!("llama-server for model {name}"),
            "its reply was cut off",
        )
    };
    let mut answers = Vec::new();
    let mut first = None;
    for index in 0..wanted(request) {
        let mut asked = request.clone();
        asked.remove("n");
        if let Some(seed) = request.get("seed").filter(|seed| !seed.is_null()) {
            asked.insert("seed".to_owned(), seed_of(seed, index));
        }
        let response = relayed(gate, name, Ask::Chat(&asked)).await?;
        let (parts, body) = response.into_parts();
        let bytes = axum::body::to_bytes(body, LIMIT).await.map_err(|_| cut())?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(json) if parts.status.is_success() && json.get("choices").is_some() => {
                answers.push(json);
                first.get_or_insert(parts);
            }
            // An error, or anything that is not a chat reply, is the whole
            // reply.
            _ => return Ok(Response::from_parts(parts, Body::from(bytes))),
        }
    }
    let (Some(mut parts), Some(reply)) = (first, combine(&answers)) else {
        return Err(cut());
    };
    parts.headers.remove(CONTENT_LENGTH);
    parts
        .headers
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(Response::from_parts(parts, Body::from(reply.to_string())))
}

#[cfg(test)]
#[path = "chat-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "chat/monitor-tests.rs"]
mod monitor_tests;

#[cfg(test)]
#[path = "chat/fake-server-tests.rs"]
mod fake_server;

#[cfg(test)]
#[path = "chat/serving-tests.rs"]
mod serving_tests;

#[cfg(test)]
#[path = "chat/count-tests.rs"]
mod count_tests;

#[cfg(test)]
#[path = "chat/embeddings-tests.rs"]
mod embeddings_tests;

#[cfg(test)]
#[path = "chat/rerank-tests.rs"]
mod rerank_tests;

#[cfg(test)]
#[path = "chat-choose-tests.rs"]
mod choose_tests;

#[cfg(test)]
#[path = "chat-read-tests.rs"]
mod read_tests;

#[cfg(test)]
#[path = "chat-several-tests.rs"]
mod several_tests;
