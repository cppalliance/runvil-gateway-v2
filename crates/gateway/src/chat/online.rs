//! Online provider relay for OpenAI, Anthropic, and Gemini endpoints, delegating
//! format and SSE stream translation to [`gateway_providers`] while enforcing
//! same-origin credential stripping on redirects and Gateway timeout/keepalive
//! limits.

use crate::chat::Relay;
use crate::chat::limits::Clock;
use crate::chat::stream::Shape;
use crate::chat::upstream;
use crate::chat::upstream::Fetched;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::settings::online::Endpoint;
use crate::settings::online::Online;
use crate::settings::online::OnlineModel;
use crate::settings::online::Protocol;
use crate::settings::online::address;
use crate::settings::online::is_nearby;
use axum::http::HeaderMap;
use axum::http::HeaderName;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::header::CONTENT_TYPE;
use axum::http::header::RETRY_AFTER;
use axum::response::Response;
use gateway_platform::MAX_REDIRECTS;
use gateway_platform::causes;
use gateway_platform::follow_redirect as redirect;
use gateway_platform::same_place;
use gateway_providers::{
    AnthropicStream, GeminiStream, anthropic_request, gemini_address, gemini_request, wants_usage,
};
use reqwest::Url;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use tokio::time::Instant;
/// How long connecting to a provider may take.
const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// The most of a provider's error answer that is read, in bytes.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// Anthropic's API version, sent unless the endpoint's `headers` set one.
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// S-8.17's fields, removed before the request is sent.
const OWN_FIELDS: [&str; 4] = [
    "cancel_token",
    "conversation_id",
    "client_thread_id",
    "client_run_id",
];

/// The connections and online models in effect, and the client that
/// reaches them.
#[derive(Debug)]
pub(crate) struct Providers {
    /// The client for providers: the system's proxy settings, no
    /// compression asked for, redirects followed by [`fetch`].
    client: reqwest::Client,
    /// The connections and online models, replaced as a whole.
    online: RwLock<Arc<Online>>,
}

impl Providers {
    /// No connections yet.
    pub(super) fn new() -> Result<Self, String> {
        let client = gateway_platform::outside_client()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(CONNECT_LIMIT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("cannot make an HTTP client ({error})"))?;
        Ok(Self {
            client,
            online: RwLock::new(Arc::new(Online::default())),
        })
    }

    /// The connections and online models in effect.
    pub(crate) fn get(&self) -> Arc<Online> {
        Arc::clone(&self.online.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Uses `online` from the next request on.
    pub(crate) fn set(&self, online: Online) {
        *self.online.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(online);
    }

    /// Whether `name` is an online model in effect.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.get().models.iter().any(|model| model.name == name)
    }
}

/// The load routes' refusal of an online model:
/// `nothing` for the load and unload routes, else the local-only wording.
pub(crate) fn not_local(name: &str, nothing: bool) -> ApiError {
    let rest = if nothing {
        "there is nothing to load or unload"
    } else {
        "this route is only for local models"
    };
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::ModelNotLocal,
        format!("`{name}` is an online model; {rest}"),
    )
}

/// The model-round route of a request to an online model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    /// `POST /v1/chat/completions`.
    Chat,
    /// A route an `openai` connection passes on as it is, by its path
    /// (`/v1/completions` or `/v1/responses`, S-16.4), its reply relayed
    /// with the route's shape.
    Passed(&'static str, Shape),
    /// `/v1/messages` or `/v1/messages/count_tokens` (the path), passed on
    /// to an `anthropic` connection in its own format.
    Native(&'static str),
}

/// Answers a request on `route` naming the online model `name`, `keyless`
/// when the caller came in by loopback trust alone; its first-word clock
/// started at `started`.
pub(super) async fn answer(
    relay: &Relay,
    name: &str,
    request: Map<String, Value>,
    keyless: bool,
    started: Instant,
    route: Route,
) -> Result<Response, ApiError> {
    let online = relay.providers.get();
    let Some((model, endpoint)) = online.find(name) else {
        return Err(self::not_found(name));
    };
    // The path after `base_url`: the route's own without its `/v1`.
    let (tail, shape) = match route {
        Route::Chat => {
            self::check(&request, model, keyless)?;
            ("chat/completions", Shape::Chat)
        }
        Route::Passed(path, shape) => {
            let protocols = (endpoint.protocol, Protocol::OpenAi);
            self::check_passed(path, model, protocols, keyless)?;
            (path.splitn(3, '/').nth(2).unwrap_or_default(), shape)
        }
        Route::Native(path) => {
            let protocols = (endpoint.protocol, Protocol::Anthropic);
            self::check_passed(path, model, protocols, keyless)?;
            (
                path.splitn(3, '/').nth(2).unwrap_or_default(),
                Shape::Messages,
            )
        }
    };
    // The count is never streamed.
    let streamed = request.get("stream") == Some(&Value::Bool(true))
        && !matches!(route, Route::Native(path) if path.ends_with("count_tokens"));
    let clock = Clock::start(relay.limits(), started);
    let reach = format!("the provider for model {name}");
    let job = |address, body: &Map<String, Value>| Job {
        client: relay.providers.client.clone(),
        endpoint: endpoint.clone(),
        name: name.to_owned(),
        address,
        bytes: serde_json::to_vec(body).unwrap_or_default(),
        keep_error: matches!(route, Route::Native(_)),
    };
    let base = &endpoint.base_url;
    if matches!(route, Route::Native(_)) {
        let job = job(format!("{base}/{tail}"), &outgoing(request, model));
        let fetching = upstream::within(fetch(job), clock.clone());
        return upstream::relay_reply(fetching, (streamed, shape), clock, reach).await;
    }
    match endpoint.protocol {
        Protocol::OpenAi => {
            let job = job(format!("{base}/{tail}"), &outgoing(request, model));
            let fetching = upstream::within(fetch(job), clock.clone());
            upstream::relay_reply(fetching, (streamed, shape), clock, reach).await
        }
        Protocol::Anthropic => {
            let job = job(
                format!("{base}/messages"),
                &anthropic_request(&request, &model.upstream),
            );
            let fetching = self::translated::<AnthropicStream, _>(
                upstream::within(fetch(job), clock.clone()),
                clock.clone(),
                name.to_owned(),
                wants_usage(&request),
            );
            upstream::relay_reply(fetching, (streamed, shape), clock, reach).await
        }
        Protocol::Gemini => {
            // A name that would leave `<base_url>/models/`: nothing is sent.
            let address = gemini_address(base, &model.upstream, streamed)
                .map_err(|error| unreachable(name, &error.to_string()))?;
            let job = job(address, &gemini_request(&request));
            let fetching = self::translated::<GeminiStream, _>(
                upstream::within(fetch(job), clock.clone()),
                clock.clone(),
                name.to_owned(),
                wants_usage(&request),
            );
            upstream::relay_reply(fetching, (streamed, shape), clock, reach).await
        }
    }
}

/// The body sent: `model` replaced by `upstream`, S-8.17's fields removed,
/// the rest in order.
fn outgoing(mut request: Map<String, Value>, model: &OnlineModel) -> Map<String, Value> {
    for field in OWN_FIELDS {
        request.shift_remove(field);
    }
    if let Some(slot) = request.get_mut("model") {
        *slot = Value::String(model.upstream.clone());
    } else {
        request.insert("model".to_owned(), Value::String(model.upstream.clone()));
    }
    request
}

/// One request to a provider.
struct Job {
    client: reqwest::Client,
    endpoint: Endpoint,
    name: String,
    /// Where it goes: `base_url` and the path, such as `/messages`.
    address: String,
    bytes: Vec<u8>,
    /// Whether the provider's own error body is kept.
    keep_error: bool,
}

/// Sends `job`, following redirects: the 2xx reply, or the error answer.
async fn fetch(job: Job) -> Result<Fetched, ApiError> {
    let Job {
        client,
        endpoint,
        name,
        address,
        bytes,
        keep_error,
    } = job;
    let base = Url::parse(&endpoint.base_url).ok();
    let mut url = Url::parse(&address).map_err(|error| unreachable(&name, &error.to_string()))?;
    let (mut method, mut body, mut carry) = (Method::POST, Some(bytes), true);
    for _ in 0..=MAX_REDIRECTS {
        carry = carry && base.as_ref().is_some_and(|base| same_place(base, &url));
        let mut request = client
            .request(method.clone(), url.clone())
            .headers(outgoing_headers(&endpoint, carry, body.is_some()));
        if let Some(body) = &body {
            request = request.body(body.clone());
        }
        let reply = request
            .send()
            .await
            .map_err(|error| failed(&name, &error))?;
        if let Some(next) = redirect(&url, &reply) {
            if !allowed(base.as_ref(), &next) {
                return Err(unreachable(
                    &name,
                    "it redirected to an address that is not allowed",
                ));
            }
            if !matches!(reply.status().as_u16(), 307 | 308) {
                (method, body) = (Method::GET, None);
            }
            url = next;
            continue;
        }
        return checked(reply, &name, keep_error).await;
    }
    Err(unreachable(
        &name,
        &format!("more than {MAX_REDIRECTS} redirects"),
    ))
}

/// The headers of one request to `endpoint`, `carry`
/// when it goes to the endpoint's own place, `body` when it has
/// one: `Content-Type`; inside the place, the endpoint's `headers` and its
/// key in its style, marked sensitive; for Anthropic, `anthropic-version`.
/// The Gateway's `Content-Type` and the endpoint's key replace a
/// header of the same name in `headers`, so each goes once;
/// an `anthropic-version` in `headers` replaces the default inside the
/// place only. Gemini's key goes as `x-goog-api-key`.
fn outgoing_headers(endpoint: &Endpoint, carry: bool, body: bool) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if carry {
        for (name, value) in &endpoint.headers {
            if let (Ok(name), Ok(value)) = (
                HeaderName::from_bytes(name.as_bytes()),
                HeaderValue::from_str(value),
            ) {
                headers.append(name, value);
            }
        }
        let key = endpoint.api_key.as_deref().and_then(|key| {
            let (name, value) = match endpoint.protocol {
                Protocol::Anthropic => (HeaderName::from_static("x-api-key"), key.to_owned()),
                Protocol::Gemini => (HeaderName::from_static("x-goog-api-key"), key.to_owned()),
                Protocol::OpenAi => (AUTHORIZATION, format!("Bearer {key}")),
            };
            // A key no header can carry is not sent; the provider refuses.
            let mut value = HeaderValue::from_str(&value).ok()?;
            value.set_sensitive(true);
            Some((name, value))
        });
        if let Some((name, value)) = key {
            headers.insert(name, value);
        }
    }
    if body {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }
    if endpoint.protocol == Protocol::Anthropic && !headers.contains_key("anthropic-version") {
        headers.insert(
            "anthropic-version",
            HeaderValue::from_static(ANTHROPIC_VERSION),
        );
    }
    headers
}

/// Whether a provider may redirect to `next`: an address
/// S-16.24 allows, and one on this computer or the home network only on
/// the server written by hand (`base`'s scheme, host and port). The cloud
/// sheet's redirects use it too.
pub(crate) fn allowed(base: Option<&Url>, next: &Url) -> bool {
    if address(next.as_str()).is_err() {
        return false;
    }
    !is_nearby(next.as_str())
        || base.is_some_and(|base| {
            base.scheme() == next.scheme()
                && base.host_str() == next.host_str()
                && base.port_or_known_default() == next.port_or_known_default()
        })
}

/// `reply`, when 2xx; else the provider's error answer,
/// its body kept when `keep`.
async fn checked(reply: reqwest::Response, name: &str, keep: bool) -> Result<Fetched, ApiError> {
    let status = reply.status();
    if !status.is_success() {
        let wait = reply
            .headers()
            .get(RETRY_AFTER)
            .filter(|_| matches!(status.as_u16(), 429 | 503))
            .cloned();
        let text = upstream::read_bounded(reply, ERROR_BODY_LIMIT)
            .await
            .map_err(|error| failed(name, &error))?;
        let error = upstream::own_error(status, &text);
        let error = if keep {
            error.with_passed_body(text)
        } else {
            error
        };
        return Err(match wait {
            Some(wait) => error.with_retry_after(wait),
            None => error,
        });
    }
    let streamed = reply
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));
    Ok(Fetched::Passed { reply, streamed })
}

/// The 502 for a request that failed: `upstream_connect` when no
/// connection could be made, else `upstream_transport`.
fn failed(name: &str, error: &reqwest::Error) -> ApiError {
    if error.is_connect() {
        return unreachable(name, &causes(error));
    }
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamTransport,
        format!(
            "could not reach the provider for model {name}: {}",
            causes(error)
        ),
    )
}

/// The 502 `upstream_connect` with `detail`.
fn unreachable(name: &str, detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamConnect,
        format!("could not reach the provider for model {name}: {detail}"),
    )
}

use crate::chat::limits::{Expired, sleep_until};
use crate::chat::stream::Translation;
use crate::chat::whole;
use axum::body::Bytes;
use gateway_providers::{Provider, ProviderError, ProviderStream};
use serde_json::Number;
use std::time::{SystemTime, UNIX_EPOCH};

/// The most of a plain reply read for translation.
const WHOLE_LIMIT: usize = 16 * 1024 * 1024;

/// The most answers `n` may ask for.
const MOST_ANSWERS: i64 = 128;

/// The content part types the Gateway knows.
const KNOWN_PARTS: [&str; 8] = [
    "text",
    "image_url",
    "video_url",
    "input_audio",
    "input_document",
    "reasoning",
    "image_generation_call",
    "compaction",
];

#[derive(Debug)]
struct StreamAdapter<P>(ProviderStream<P>);

impl<P: Provider> Translation for StreamAdapter<P> {
    fn push(&mut self, bytes: &[u8]) -> Result<(bool, Vec<String>), ProviderError> {
        self.0.push(bytes)
    }

    fn end(&mut self) -> Result<Vec<String>, ProviderError> {
        self.0.end()
    }

    fn finished(&self) -> bool {
        self.0.finished()
    }
}

/// The reply `fetching` gives for the public model `name`, translated from
/// `P`'s format within `clock`'s limits; `usage` when the chat asked for
/// the usage chunk.
pub(super) async fn translated<P: Provider, F>(
    fetching: F,
    clock: Clock,
    name: String,
    usage: bool,
) -> Result<Fetched, ApiError>
where
    F: Future<Output = Result<Fetched, ApiError>>,
{
    let created = now();
    match fetching.await? {
        Fetched::Passed {
            reply,
            streamed: true,
        } => Ok(Fetched::Translated {
            reply,
            translation: Box::new(StreamAdapter(ProviderStream::<P>::start(
                &name, created, usage,
            ))),
        }),
        Fetched::Passed { reply: body, .. } => {
            let bytes = read_whole(body, clock, &name).await?;
            let answer: Value = serde_json::from_slice(&bytes)
                .map_err(|error| unreadable(&name, &error.to_string()))?;
            Ok(Fetched::Whole(Bytes::from(
                P::reply(&answer, &name, created).to_string(),
            )))
        }
        other => Ok(other),
    }
}

/// `reply`'s whole body for the model `name`, within `clock`'s limits.
async fn read_whole(
    mut reply: reqwest::Response,
    mut clock: Clock,
    name: &str,
) -> Result<Vec<u8>, ApiError> {
    let mut bytes = Vec::new();
    loop {
        let limit = clock.next();
        tokio::select! {
            chunk = reply.chunk() => match chunk {
                Ok(Some(chunk)) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    clock.first_word(Instant::now());
                    if bytes.len().saturating_add(chunk.len()) > WHOLE_LIMIT {
                        return Err(unreadable(name, "the reply is larger than 16 MiB"));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => return Ok(bytes),
                Err(error) => return Err(failed(name, &error)),
            },
            () = sleep_until(limit.map(|(at, _)| at)) => {
                return Err(match limit.map_or(Expired::Stall, |(_, which)| which) {
                    Expired::FirstWord => clock.late_headers(),
                    Expired::Stall => {
                        let (message, code) = clock.message(Expired::Stall);
                        ApiError::new(StatusCode::GATEWAY_TIMEOUT, ErrorType::Server, code, message)
                    }
                });
            }
        }
    }
}

/// The 502 `upstream_protocol` with `detail`.
fn unreadable(name: &str, detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamProtocol,
        format!("could not read the reply from the provider for model {name}: {detail}"),
    )
}

/// Now, in Unix seconds.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The 404 for a model that does not exist.
pub(super) fn not_found(name: &str) -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::ModelNotFound,
        format!("The model `{name}` does not exist."),
    )
}

/// Reads `request`'s `n` and writes it back as a plain whole
/// number; the refusal when it is not one from 1 to 128.
pub(crate) fn count(request: &mut Map<String, Value>) -> Result<(), ApiError> {
    if let Some(n) = answers(request.get("n"))? {
        request.insert("n".to_owned(), Value::Number(Number::from(n)));
    }
    Ok(())
}

/// Checks `request` (its `n` already read by [`count`]) for `model`,
/// `keyless` when the caller has neither the key nor the cookie.
pub(super) fn check(
    request: &Map<String, Value>,
    model: &OnlineModel,
    keyless: bool,
) -> Result<(), ApiError> {
    let n = request.get("n").and_then(Value::as_i64);
    if !matches!(
        request.get("logprobs"),
        None | Some(Value::Null | Value::Bool(false))
    ) {
        return Err(unsupported(
            "logprobs is not supported for chat completions.",
            None,
        ));
    }
    if !matches!(request.get("top_logprobs"), None | Some(Value::Null)) {
        return Err(unsupported(
            "top_logprobs is not supported for chat completions.",
            None,
        ));
    }
    if keyless {
        return Err(needs_the_key());
    }
    if n.is_some_and(|n| n > 1) {
        return Err(unsupported(
            "n > 1 is not supported for external provider chat completions.",
            Some("n"),
        ));
    }
    unknown_parts(request)?;
    kind(model, "chat")
}

/// The checks on a request passed on as it is (`path`: old-style
/// completions and Responses to `openai` connections, Anthropic Messages
/// and their count to `anthropic` ones, the protocol `wanted`) to `model`
/// on a connection of `protocol`, in order: the key, the route
/// and the model's kind. The key comes first, so a
/// keyless caller learns nothing more about online models.
pub(super) fn check_passed(
    path: &str,
    model: &OnlineModel,
    (protocol, wanted): (Protocol, Protocol),
    keyless: bool,
) -> Result<(), ApiError> {
    if keyless {
        return Err(needs_the_key());
    }
    if protocol != wanted {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::RouteUnsupported,
            format!(
                "`{path}` is not available for the online model `{}`",
                model.name
            ),
        ));
    }
    let wanted = match path.rsplit('/').next() {
        Some("embeddings") => "embedding",
        Some("rerank") => "classifier",
        _ => "chat",
    };
    kind(model, wanted)
}

/// The refusal of a model whose kind is not `wanted`.
fn kind(model: &OnlineModel, wanted: &str) -> Result<(), ApiError> {
    if model.kind == wanted {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::KindMismatch,
        format!(
            "The model `{}` is a {} model; this route needs a {wanted} model.",
            model.name, model.kind
        ),
    ))
}

/// The number of answers `n` asks for, `None` when missing or `null`,
/// read as a whole number as S-5.6 says ([`whole`]).
fn answers(value: Option<&Value>) -> Result<Option<i64>, ApiError> {
    let refused = |reason: &str| Err(ApiError::malformed(format!("n: {reason}")).with_param("n"));
    let n = match value {
        None | Some(Value::Null) => return Ok(None),
        Some(value) => match whole(value) {
            Ok(n) => n,
            Err(reason) => return refused(reason),
        },
    };
    if n < 1 {
        return refused("must be at least 1");
    }
    if n > MOST_ANSWERS {
        return refused("must be at most 128");
    }
    Ok(Some(n))
}

/// S-3.7's refusal of a keyless request naming an online model.
pub(crate) fn needs_the_key() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        ErrorType::Authentication,
        crate::http::error::ErrorCode::Unauthorized,
        "Online models need the Gateway's API key: send Authorization: Bearer <key>.",
    )
}

/// The refusal of the first content part, in message order, whose `type`
/// is a string the Gateway does not know: on an online chat and on
/// a chat's token count.
pub(crate) fn unknown_parts(request: &Map<String, Value>) -> Result<(), ApiError> {
    match unknown_part(request) {
        Some(kind) => Err(unsupported(
            &format!("Message content parts of type '{kind}' are not supported."),
            Some("messages"),
        )),
        None => Ok(()),
    }
}

/// The first content part, in message order, whose `type` is a string the
/// Gateway does not know.
fn unknown_part(request: &Map<String, Value>) -> Option<String> {
    request
        .get("messages")?
        .as_array()?
        .iter()
        .filter_map(|message| message.get("content")?.as_array())
        .flatten()
        .filter_map(|part| part.get("type")?.as_str())
        .find(|kind| !KNOWN_PARTS.contains(kind))
        .map(str::to_owned)
}

/// A 400 `unsupported_parameter` with `message`, naming `param`.
pub(in crate::chat) fn unsupported(message: &str, param: Option<&'static str>) -> ApiError {
    let error = ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::UnsupportedParameter,
        message.to_owned(),
    );
    match param {
        Some(param) => error.with_param(param),
        None => error,
    }
}

#[cfg(test)]
#[path = "online-tests.rs"]
mod tests;
