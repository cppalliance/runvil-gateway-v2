//! Sending a chat to its model server and turning its answer into the
//! caller's (S-4.2): a 2xx reply is passed on as it arrives ([`super::stream`]);
//! the model server's own error answer keeps its status and message
//! (S-4.18); a model server that cannot be reached is 502 (S-1.13's
//! errors).
//!
//! A streamed request (`"stream": true`) whose reply or error has not come
//! within `keepalive_seconds` gets its stream at once (S-8.2): 200 with an
//! event stream of `: keep-alive` comments while the model server is
//! still answering, then its stream, or its error as one event and
//! `data: [DONE]` ([`stream::early`]).
//!
//! The model server's headers must come within the first-word limit
//! (S-8.5): when they do not, the request to it is dropped and the answer
//! is 504 `first_token_timeout`, or, once the early stream has started,
//! that error as its one event.

use crate::chat::Relay;
use crate::chat::limits::Clock;
use crate::chat::stream;
use crate::chat::stream::Shape;
use crate::chat::stream::Translation;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::llama::models::Upstream;
use axum::body::Body;
use axum::body::Bytes;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use gateway_platform::causes;
use serde_json::Map;
use serde_json::Value;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::Instant;
/// The longest message taken from a model server's error answer, in
/// characters (S-4.18).
const MESSAGE_LIMIT: usize = 4096;

/// The most of a model server's error answer that is read, in bytes:
/// plenty for the message kept.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// A model server's or provider's 2xx reply.
#[derive(Debug)]
pub(super) enum Fetched {
    /// Passed on as it arrives, its body not read yet.
    Passed {
        /// The reply.
        reply: reqwest::Response,
        /// Whether it is an event stream.
        streamed: bool,
    },
    /// An event stream translated as it arrives (S-16.17).
    Translated {
        /// The reply, its body not read yet.
        reply: reqwest::Response,
        /// The translation its stream goes through.
        translation: Box<dyn Translation>,
    },
    /// A plain reply read whole and translated (S-16.16): the JSON sent
    /// with status 200.
    Whole(Bytes),
}

/// A request to a model server still on its way, on a task of its own; it
/// is dropped (so the model server stops working on it) when this is.
#[derive(Debug)]
pub(super) struct Pending {
    task: JoinHandle<Result<Fetched, ApiError>>,
    name: String,
}

impl Pending {
    /// Its reply or error, if it comes within `limit`.
    pub(super) async fn wait(&mut self, limit: Duration) -> Option<Result<Fetched, ApiError>> {
        let joined = tokio::time::timeout(limit, &mut self.task).await.ok()?;
        Some(joined.unwrap_or_else(|error| Err(transport(&self.name, &error.to_string()))))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Sends `body` to `path` on the model server of the model `name` at
/// `upstream` and answers with its reply, its first-word clock started at
/// `started`; only a route that streams (its `shape` given) honours the
/// body's `"stream": true` with an early stream (S-8.2), and its reply is
/// changed as the shape says.
pub(super) async fn send(
    relay: &Relay,
    name: &str,
    upstream: &Upstream,
    (path, body, shape): (&str, &Map<String, Value>, Option<Shape>),
    started: Instant,
) -> Result<Response, ApiError> {
    let request = post_to(&relay.client, upstream, path, body);
    let streamed = shape.is_some() && body.get("stream") == Some(&Value::Bool(true));
    let shape = shape.unwrap_or(Shape::Chat);
    let chat = is_chat(path);
    relay_from(
        relay,
        name,
        upstream,
        request,
        (streamed, shape, chat),
        started,
    )
    .await
}

/// `POST path` with `body` to the model server at `upstream`, without its
/// key.
pub(super) fn post_to(
    client: &reqwest::Client,
    upstream: &Upstream,
    path: &str,
    body: &Map<String, Value>,
) -> reqwest::RequestBuilder {
    let url = format!("http://127.0.0.1:{}{path}", upstream.port);
    let bytes = serde_json::to_vec(body).unwrap_or_default();
    client
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .body(bytes)
}

/// `GET path` (no query) to the model server at `upstream`, without its key.
pub(super) fn get_to(
    client: &reqwest::Client,
    upstream: &Upstream,
    path: &str,
) -> reqwest::RequestBuilder {
    client.get(format!("http://127.0.0.1:{}{path}", upstream.port))
}

/// Asks `GET path` (no query) of the model server of the model `name` at
/// `upstream` and answers with its reply, as [`send`] does.
pub(super) async fn get(
    relay: &Relay,
    name: &str,
    upstream: &Upstream,
    path: &str,
    started: Instant,
) -> Result<Response, ApiError> {
    let request = get_to(&relay.client, upstream, path);
    relay_from(
        relay,
        name,
        upstream,
        request,
        (false, Shape::Chat, false),
        started,
    )
    .await
}

/// Sends `request` with the model server's key and nothing else of the
/// caller's (S-4.2), and relays its reply within the limits.
async fn relay_from(
    relay: &Relay,
    name: &str,
    upstream: &Upstream,
    request: reqwest::RequestBuilder,
    (streamed, shape, chat): (bool, Shape, bool),
    started: Instant,
) -> Result<Response, ApiError> {
    let request = request.bearer_auth(&upstream.key);
    let clock = Clock::start(relay.limits(), started);
    let fetching = within(fetch_now(request, name.to_owned(), chat), clock.clone());
    let reach = format!("llama-server for model {name}");
    relay_reply(fetching, (streamed, shape), clock, reach).await
}

/// The answer passing on the reply `fetching` gives (S-4.2, S-16.7): at
/// once for a plain request; for a streamed one (`streamed`), an early
/// stream (S-8.2) when it has not come within the keep-alive interval.
/// `reach` names what is reached, for the error event of a broken stream;
/// `shape` is the route's ([`Shape`]).
pub(super) async fn relay_reply<F>(
    fetching: F,
    (streamed, shape): (bool, Shape),
    clock: Clock,
    reach: String,
) -> Result<Response, ApiError>
where
    F: Future<Output = Result<Fetched, ApiError>> + Send + 'static,
{
    if !streamed {
        return Ok(respond(fetching.await?, clock, &reach, shape));
    }
    let mut pending = Pending {
        task: tokio::spawn(fetching),
        name: reach.clone(),
    };
    if let Some(fetched) = pending.wait(clock.keepalive()).await {
        return Ok(respond(fetched?, clock, &reach, shape));
    }
    let mut response = Response::new(stream::early(pending, clock, &reach, shape));
    set_stream_headers(
        response.headers_mut(),
        HeaderValue::from_static("text/event-stream"),
    );
    Ok(response)
}

/// `fetching`'s reply, or the 504 when it has not come by `clock`'s
/// first-word deadline (S-8.5), the request then dropped.
pub(super) async fn within<F>(fetching: F, clock: Clock) -> Result<Fetched, ApiError>
where
    F: Future<Output = Result<Fetched, ApiError>>,
{
    match clock.first_by() {
        Some(by) => tokio::time::timeout_at(by, fetching)
            .await
            .unwrap_or_else(|_| Err(clock.late_headers())),
        None => fetching.await,
    }
}

/// The model server's route for chat completions, one of the three whose
/// grammar error has its own message (S-5.20, S-5.32).
pub(super) const CHAT_PATH: &str = "/v1/chat/completions";

/// Whether `path` is the model server's chat completions, Messages or
/// Responses route.
pub(super) fn is_chat(path: &str) -> bool {
    path == CHAT_PATH || crate::chat::body::is_cleaned(path)
}

/// What a chat to a local model is told when the model server cannot
/// compile its grammar (S-5.20).
const GRAMMAR_MESSAGE: &str = "The model couldn't compile a grammar for this request. A tool or response_format schema in it carries a constraint llama-server's grammar engine cannot compile, which does not depend on the model or quant. Update the Gateway, which drops the constraints known to break it, and report the schemas if it still fails.";

/// Sends `request`, for the model `name`: its 2xx reply, or the error
/// answer for it; `chat` for a chat completion, whose grammar error has
/// its own message (S-5.20).
pub(super) async fn fetch_now(
    request: reqwest::RequestBuilder,
    name: String,
    chat: bool,
) -> Result<Fetched, ApiError> {
    let reply = request
        .send()
        .await
        .map_err(|error| unreachable(&name, &error))?;
    let status = reply.status();
    if !status.is_success() {
        let text = read_bounded(reply, ERROR_BODY_LIMIT)
            .await
            .map_err(|error| unreachable(&name, &error))?;
        if chat && String::from_utf8_lossy(&text).contains("failed to parse grammar") {
            return Err(error_envelope(status, GRAMMAR_MESSAGE.to_owned()));
        }
        return Err(own_error(status, &text));
    }
    let streamed = reply
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));
    Ok(Fetched::Passed { reply, streamed })
}

/// The answer passing `fetched` on with its own status and headers, its
/// body within `clock`'s limits and changed as `shape` says (a changed
/// plain body loses its length).
fn respond(fetched: Fetched, clock: Clock, name: &str, shape: Shape) -> Response {
    let (reply, streamed) = match fetched {
        Fetched::Passed { reply, streamed } => (reply, streamed),
        Fetched::Translated { reply, translation } => {
            let body = stream::events(reply, clock, name, Some(translation), shape);
            let mut response = Response::new(body);
            set_stream_headers(
                response.headers_mut(),
                HeaderValue::from_static("text/event-stream"),
            );
            return response;
        }
        Fetched::Whole(bytes) => {
            let mut response = Response::new(Body::from(bytes));
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            return response;
        }
    };
    let status = reply.status();
    let shape = shape.for_status(status.as_u16());
    let content_type = reply.headers().get(CONTENT_TYPE).cloned();
    let length = reply.headers().get(CONTENT_LENGTH).cloned();
    let mut response = if streamed {
        Response::new(stream::events(reply, clock, name, None, shape))
    } else {
        Response::new(stream::plain(reply, clock, shape))
    };
    *response.status_mut() = status;
    let headers = response.headers_mut();
    if streamed {
        if let Some(content_type) = content_type {
            set_stream_headers(headers, content_type);
        }
    } else {
        if let Some(content_type) = content_type {
            headers.insert(CONTENT_TYPE, content_type);
        }
        if let Some(length) = length.filter(|_| !shape.changes_plain()) {
            headers.insert(CONTENT_LENGTH, length);
        }
    }
    response
}

/// An event stream's headers (S-4.2, S-8.2).
fn set_stream_headers(headers: &mut HeaderMap, content_type: HeaderValue) {
    headers.insert(CONTENT_TYPE, content_type);
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
}

/// The 502 `upstream_transport` with `detail`, `reach` naming what
/// could not be reached.
pub(super) fn transport(reach: &str, detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_transport",
        format!("could not reach {reach}: {detail}"),
    )
}

/// The 502 for a model server that could not be reached
/// (`upstream_connect`) or whose answer broke off (`upstream_transport`).
fn unreachable(name: &str, error: &reqwest::Error) -> ApiError {
    let code = if error.is_connect() {
        "upstream_connect"
    } else {
        "upstream_transport"
    };
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        code,
        format!(
            "could not reach llama-server for model {name}: {}",
            causes(error)
        ),
    )
}

/// The model server's own error answer `status` with body `body`, in the
/// envelope (S-4.18).
pub(super) fn own_error(status: StatusCode, body: &[u8]) -> ApiError {
    let message = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(|error| error.get("message"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    let message: String = message
        .replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .chars()
        .take(MESSAGE_LIMIT)
        .collect();
    error_envelope(status, message)
}

/// The envelope for the model server's error `status` with `message`:
/// type and code follow the status (S-4.18).
fn error_envelope(status: StatusCode, message: String) -> ApiError {
    let (kind, code) = match status.as_u16() {
        429 => (ErrorType::RateLimit, "upstream_rate_limited"),
        401 | 403 => (ErrorType::Authentication, "upstream_client_error"),
        400..=499 => (ErrorType::InvalidRequest, "upstream_client_error"),
        _ => (ErrorType::Server, "upstream_error"),
    };
    ApiError::new(status, kind, code, message).without_challenge()
}

/// At most `limit` bytes of `reply`'s body; the rest is not read.
pub(super) async fn read_bounded(
    mut reply: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, reqwest::Error> {
    let mut bytes = Vec::new();
    while bytes.len() < limit {
        match reply.chunk().await? {
            Some(chunk) => bytes.extend_from_slice(&chunk),
            None => break,
        }
    }
    bytes.truncate(limit);
    Ok(bytes)
}
