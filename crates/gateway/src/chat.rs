//! Inference relay for `POST /v1/chat/completions`, `POST /v1/completions`,
//! `POST /v1/responses`, and `POST /v1/messages`, dispatching local models to
//! `llama-server` (with on-request load/restart and SSE timeout enforcement)
//! and online models to [`online`] behind the narrow [`ChatServices`] trait.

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
mod stream;
mod thinking;
mod upstream;
pub(crate) mod web_search;

pub(crate) use self::limits::Limits;
use self::on_request::Held;
use self::on_request::Sent;
use self::stream::Shape;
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
use std::sync::Arc;
use std::time::Duration;

/// Narrow capability trait decoupling `chat` from `AppState` and unrelated areas
/// (`HttpPolicy`, `tunnel`, `settings`, `speech`, `hf`, `downloads`, `sheets`, `logs`).
pub(crate) trait ChatServices: Send + Sync {
    fn relay(&self) -> &Relay;
    fn models(&self) -> &Models;
    fn loads(&self) -> &Arc<crate::llama::loads::Loads>;
    fn library(&self) -> &Arc<crate::library::Library>;
    fn monitor(&self) -> &Arc<crate::log::monitor::Monitor>;
    fn system(&self) -> &Arc<gateway_platform::System>;
}

impl<T: ChatServices> ChatServices for Arc<T> {
    fn relay(&self) -> &Relay {
        (**self).relay()
    }
    fn models(&self) -> &Models {
        (**self).models()
    }
    fn loads(&self) -> &Arc<crate::llama::loads::Loads> {
        (**self).loads()
    }
    fn library(&self) -> &Arc<crate::library::Library> {
        (**self).library()
    }
    fn monitor(&self) -> &Arc<crate::log::monitor::Monitor> {
        (**self).monitor()
    }
    fn system(&self) -> &Arc<gateway_platform::System> {
        (**self).system()
    }
}
/// How long connecting to a model server may take.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);

/// How long an unused connection to a model server is kept.
const IDLE_LIMIT: Duration = Duration::from_secs(2);

/// What the chat route needs; one per Gateway.
#[derive(Debug)]
pub(crate) struct Relay {
    /// The client for model servers: no proxy, no redirects.
    client: reqwest::Client,
    /// The keep-alive interval and the reply limits,
    /// replaced at apply and read at each request.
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
async fn completions(gate: &impl ChatServices, request: Request) -> Response {
    monitored(gate, request, Round::Chat).await
}

/// A model-round route the request monitor records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Round {
    /// `POST /v1/chat/completions`.
    Chat,
    /// `POST /v1/completions`.
    Completions,
    /// `POST /v1/responses`.
    Responses,
    /// `POST /v1/messages`, its errors in Anthropic's shape.
    Messages,
}

/// Answers a request on the model-round route `round`. A body that is a
/// JSON object is recorded in the request monitor while it is on, refused
/// or not, and its reply carries the row's id;
/// recording never changes the answer.
async fn monitored(gate: &impl ChatServices, request: Request, round: Round) -> Response {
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
    let tracked = gate.monitor().track(&route, &body, with_key, arrived);
    let keyless = credential == Some(Credential::Nothing);
    let recording = tracked.recording();
    let answered = match round {
        Round::Chat => answer(gate, credential, body, recording).await,
        Round::Completions => {
            self::completions::answer(gate, (keyless, with_key), body, recording).await
        }
        Round::Responses => {
            self::responses::answer(gate, (keyless, with_key), body, recording).await
        }
        Round::Messages => self::messages::answer(gate, (keyless, with_key), body, recording).await,
    };
    let response = answered.unwrap_or_else(refusal);
    tracked.reply(response)
}

/// The request's body, which must be a JSON object.
async fn read_object(request: Request) -> Result<Map<String, Value>, ApiError> {
    object_of(&read_body(request).await?)
}

/// `bytes` as the JSON object a body must be.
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
    gate: &impl ChatServices,
    credential: Option<Credential>,
    mut request: Map<String, Value>,
    recording: Option<&crate::log::monitor::Recording>,
) -> Result<Response, ApiError> {
    let keyless = credential == Some(Credential::Nothing);
    // Forgiving names only with the key or the cookie.
    let forgiving = matches!(
        credential,
        Some(Credential::Key | Credential::NamedKey(..) | Credential::Cookie)
    );
    // `n` comes right after the body, before the model.
    self::online::count(&mut request)?;
    let name = match chosen(gate, &request, forgiving, Forms::Aliases)? {
        Chosen::Local(name) => name,
        Chosen::Online(name) => {
            let started = tokio::time::Instant::now();
            return self::online::answer(
                gate.relay(),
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
    // model's kind.
    self::checks::kind(gate, &name)?;
    self::checks::before_switch(&request)?;
    self::checks::before_load(&request)?;
    self::checks::tools_refused(gate, &name, &request).await?;
    // In progress from the moment its model is chosen.
    let in_progress = gate.models().request(&name);
    // Several answers are asked one after another; the model
    // counts one request in progress throughout.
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
async fn relayed(gate: &impl ChatServices, name: &str, ask: Ask<'_>) -> Result<Response, ApiError> {
    // The first-word clock starts here.
    let started = tokio::time::Instant::now();
    let sent = send(gate, name, ask, started).await;
    match sent {
        Err(error) if error.code() == CONNECT_FAILED => send(gate, name, ask, started).await,
        sent => sent,
    }
    .map_err(|error| named_as(error, name))
}

/// The model `request` names, matched against
/// the local models the library and the states know, the online models, the
/// aliases in effect and, with `forgiving` (the key or the cookie), the
/// library's keys for forgiving names, all read from memory.
fn chosen(
    gate: &impl ChatServices,
    request: &Map<String, Value>,
    forgiving: bool,
    forms: Forms,
) -> Result<Chosen, ApiError> {
    with_known(gate, forgiving, |known| {
        self::choose(gate.models(), known, request, forms)
    })
}

/// `then` given what a name is matched against: the local models
/// in the library's order, the online models, the aliases and, with
/// `forgiving`, the library's keys for forgiving names.
fn with_known<T>(
    gate: &impl ChatServices,
    forgiving: bool,
    then: impl FnOnce(self::Known<'_>) -> T,
) -> T {
    let local = gate.models().known_in(&gate.library().order());
    let online: Vec<String> = gate
        .relay()
        .providers
        .get()
        .models
        .iter()
        .map(|model| model.name.clone())
        .collect();
    let aliases = gate.library().aliases();
    let keyed = forgiving.then(|| gate.library().keyed());
    then((&local, &online, &aliases, keyed.as_deref()))
}

/// `error` about the model `name` as a caller sees it: a
/// model named by its file's location is named by its public name,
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
/// died, its first-word clock started at `started`.
async fn send(
    gate: &impl ChatServices,
    name: &str,
    ask: Ask<'_>,
    started: tokio::time::Instant,
) -> Result<Response, ApiError> {
    if self::on_request::needs(gate, name) {
        // A request that streams waits inside its early stream,
        // unless its load downloads.
        if let Some(held) = Held::of(ask)
            && !gate.loads().would_download(name).await
        {
            return self::on_request::send_early(gate, name, held, started).await;
        }
        let clock = self::limits::Clock::start(gate.relay().limits(), started);
        self::on_request::wait(gate.loads(), &clock, name).await?;
    }
    self::on_request::installing(gate.loads(), gate.models(), name)?;
    let (upstream, own_parallel) = ready(gate.models(), name)?;
    // Its errors, mid-stream ones included, name it by its public name.
    let shown = public_name(name);
    let words = self::on_request::words_of(gate.library(), name, ask, &upstream).await;
    match self::on_request::sent(
        gate.models(),
        name,
        ask,
        (&upstream, own_parallel),
        words.as_deref(),
    ) {
        Sent::Post(path, body) => {
            let shape = ask.shape();
            self::upstream::send(
                gate.relay(),
                &shown,
                &upstream,
                (path, &body, shape),
                started,
            )
            .await
        }
        Sent::Get(path) => {
            self::upstream::get(gate.relay(), &shown, &upstream, path, started).await
        }
    }
}

/// `response`, still counted in progress until its body's last byte has
/// been sent or dropped.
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
/// `parallel_tool_calls`, or the 503 for a model that is not
/// ready.
fn ready(models: &Models, name: &str) -> Result<(Upstream, Option<bool>), ApiError> {
    use crate::http::error::ErrorCode;
    let unavailable = |code: ErrorCode, message: String| {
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
            ErrorCode::ModelNotLoaded,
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
            ErrorCode::ModelLoading,
            format!("model is loading: {name}"),
        )),
        State::Downloading => {
            let mut message = format!("model is downloading: {name}");
            if let Some((done, total)) = found.download.filter(|(_, total)| *total > 0) {
                let _ = write!(message, " ({}% done)", percent(done, total));
            }
            Err(unavailable(ErrorCode::ModelProvisioning, message))
        }
        // A start-up model waiting for its turn is still starting.
        State::Unloaded if found.waiting => Err(unavailable(
            ErrorCode::ModelLoading,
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
    /// A local model, by its own name, which is what goes on.
    Local(String),
    /// An online model, by its name (section 16).
    Online(String),
}

/// What a name is matched against: every local model's name in the
/// library's order (the states' other models after them), the online
/// models' names, the aliases in effect, and the library's keys for
/// forgiving names when the caller may use them.
pub(crate) type Known<'a> = (&'a [String], &'a [String], &'a [Alias], Option<&'a [Keyed]>);

/// The model `request` names among `known` on a route
/// taking `forms`, the states `models` saying which are loaded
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
/// `forms`, or the 404 when it reaches none.
pub(crate) fn reached(
    models: &Models,
    (local, online, aliases, forgiving): Known<'_>,
    name: &str,
    forms: Forms,
) -> Result<Chosen, ApiError> {
    let loaded = |name: &str| models.is_ready(name);
    let no_code = |_: &str| None;
    let matcher = match forgiving {
        Some(keyed) => {
            Matcher::new(local, online, aliases, &loaded, &no_code).with_forgiving(keyed)
        }
        None => Matcher::new(local, online, aliases, &loaded, &no_code),
    };
    let reached = matcher.reach(name, forms);
    let chosen = match &reached {
        Reached::Local(found) => Chosen::Local(found.clone()),
        Reached::Online(found) => Chosen::Online(found.clone()),
        Reached::QuantMissing(quant) => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::ModelNotFound,
                quant.message(),
            ));
        }
        Reached::Dangling(_) | Reached::Nothing => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::ModelNotFound,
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
/// The seed value that means "random".
const RANDOM: i128 = 4_294_967_295;

/// The most a plain answer may be, as the reply of one model server.
const LIMIT: usize = 64 << 20;

/// How many answers `request` asks for: its `n` (S-5.2 wrote it back as a
/// plain whole number), else 1.
pub(crate) fn wanted(request: &Map<String, Value>) -> u64 {
    request.get("n").and_then(Value::as_u64).unwrap_or(1)
}

/// The `seed` of answer `index` (counting from 0) when the request's own is
/// `seed`: the first as sent, a random one always the same, else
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

/// The reply made of `answers`, or `None` when one has no choice.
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

/// The answers to `request`, `wanted` of them, as one reply. An
/// error reply to any answer is the whole reply.
pub(crate) async fn several_answer(
    gate: &impl ChatServices,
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
