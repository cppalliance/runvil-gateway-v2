//! `POST /v1/chat/completions` to an online model on an OpenAI-style
//! connection (S-16.4, S-16.6 to S-16.13, S-16.21).
//!
//! After S-16.9's checks (`checks`), the request goes to `<base_url>`
//! plus `/chat/completions` with `model` replaced by the model's
//! `upstream` and S-8.17's four fields removed, every other field as sent,
//! in the caller's order (S-16.8). It carries `Content-Type`, the
//! endpoint's `headers` and its key as `Authorization: Bearer`, and nothing
//! of the caller's (S-16.11); no key header when it has no usable key
//! (S-16.13). Redirects are followed by the Gateway, and once one leaves
//! the endpoint's place the key and headers are not sent again (S-16.12,
//! decision 432). The provider's reply is passed on as S-16.7 says, within
//! the keep-alive and time limits (S-8.1, S-8.2, S-8.5, S-8.6); its error
//! answer as S-16.21 says, with its `Retry-After` on a 429 or 503 (S-8.31).
//! No request slot or line is taken (S-16.10).
//!
//! On an `anthropic` connection the chat is translated ([`translate`],
//! S-16.15 to S-16.17) and sent to `<base_url>/messages` with the key as
//! `x-api-key` and `anthropic-version` (S-16.1, S-16.6, S-16.14's headers);
//! the version names the format, so it goes on every hop, while a value from
//! the endpoint's own `headers` stays inside its place (decision 461).
//! On a `gemini` connection the chat is translated likewise (S-16.18 to
//! S-16.20) and sent to `<base_url>/models/<upstream>:generateContent`, or
//! `:streamGenerateContent?alt=sse` when streamed, with the key as
//! `x-goog-api-key` (S-16.6).
//!
//! Old-style completions and Responses ([`Route::Passed`]) are refused to a
//! keyless caller first (S-3.7), then on a connection that is not `openai`
//! (`route_unsupported`, S-16.4) and for a model that is not a chat model
//! (S-16.5), before anything is sent; otherwise they are passed on to
//! `<base_url>` plus the route's path without `/v1` exactly as a chat is
//! (S-16.6), its reply as it comes (S-16.7). A Responses stream ends well at
//! its own ending event, and an early stream's error is `response.failed`
//! (S-8.2; [`super::stream::Shape`]).
//!
//! Anthropic Messages and their count ([`Route::Native`]) pass the same
//! checks, wanting an `anthropic` connection, and go to `<base_url>/messages`
//! or `<base_url>/messages/count_tokens` in Anthropic's own format with
//! `x-api-key` and `anthropic-version` (S-16.14). The reply comes back as
//! it came, the count never as an early stream; the provider's own error
//! body is kept, so one already in Anthropic's shape passes as it came
//! (S-4.8).

mod anthropic;
mod gemini;
mod translate;

pub(super) use self::translate::count;
pub(super) use self::translate::needs_the_key;
pub(super) use self::translate::unknown_parts;
pub(in crate::chat) use self::translate::unsupported;
use crate::chat::Relay;
use crate::chat::limits::Clock;
use crate::chat::stream::Shape;
use crate::chat::upstream;
use crate::chat::upstream::Fetched;
use crate::download::hub::MAX_REDIRECTS;
use crate::download::hub::redirect;
use crate::download::hub::same_place;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::settings::online::Endpoint;
use crate::settings::online::Online;
use crate::settings::online::OnlineModel;
use crate::settings::online::Protocol;
use crate::settings::online::address;
use crate::settings::online::is_nearby;
use crate::startup::causes;
use axum::http::HeaderMap;
use axum::http::HeaderName;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::header::CONTENT_TYPE;
use axum::http::header::RETRY_AFTER;
use axum::response::Response;
use reqwest::Url;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use tokio::time::Instant;
/// How long connecting to a provider may take (S-16.6).
const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// The most of a provider's error answer that is read, in bytes.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// Anthropic's API version, sent unless the endpoint's `headers` set one
/// (S-16.1).
const ANTHROPIC_VERSION: &str = "2023-06-01";

/// S-8.17's fields, removed before the request is sent (decision 431).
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
        let client = crate::llama::github::outside_client()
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

/// The load routes' refusal of an online model (S-10.5, S-10.8, S-10.28):
/// `nothing` for the load and unload routes, else the local-only wording
/// (S-10.22, S-9.17).
pub(crate) fn not_local(name: &str, nothing: bool) -> ApiError {
    let rest = if nothing {
        "there is nothing to load or unload"
    } else {
        "this route is only for local models"
    };
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "model_not_local",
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
    /// to an `anthropic` connection in its own format (S-16.14).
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
        return Err(self::translate::not_found(name));
    };
    // The path after `base_url`: the route's own without its `/v1` (S-16.6).
    let (tail, shape) = match route {
        Route::Chat => {
            self::translate::check(&request, model, keyless)?;
            ("chat/completions", Shape::Chat)
        }
        Route::Passed(path, shape) => {
            let protocols = (endpoint.protocol, Protocol::OpenAi);
            self::translate::check_passed(path, model, protocols, keyless)?;
            (path.splitn(3, '/').nth(2).unwrap_or_default(), shape)
        }
        Route::Native(path) => {
            let protocols = (endpoint.protocol, Protocol::Anthropic);
            self::translate::check_passed(path, model, protocols, keyless)?;
            (
                path.splitn(3, '/').nth(2).unwrap_or_default(),
                Shape::Messages,
            )
        }
    };
    // The count is never streamed (S-16.14).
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
                &self::anthropic::request(&request, &model.upstream),
            );
            let fetching = self::translate::translated::<self::anthropic::Translator, _>(
                upstream::within(fetch(job), clock.clone()),
                clock.clone(),
                name.to_owned(),
                self::translate::wants_usage(&request),
            );
            upstream::relay_reply(fetching, (streamed, shape), clock, reach).await
        }
        Protocol::Gemini => {
            // A name that would leave `<base_url>/models/`: nothing is sent.
            let address =
                self::gemini::address(base, &model.upstream, streamed).ok_or_else(|| {
                    unreachable(
                        name,
                        "its upstream name leads outside the endpoint's address",
                    )
                })?;
            let job = job(address, &self::gemini::request(&request));
            let fetching = self::translate::translated::<self::gemini::Translator, _>(
                upstream::within(fetch(job), clock.clone()),
                clock.clone(),
                name.to_owned(),
                self::translate::wants_usage(&request),
            );
            upstream::relay_reply(fetching, (streamed, shape), clock, reach).await
        }
    }
}

/// The body sent: `model` replaced by `upstream`, S-8.17's fields removed,
/// the rest in order (S-16.6, S-16.8).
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
    /// Whether the provider's own error body is kept (S-4.8, S-16.14).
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

/// The headers of one request to `endpoint` (S-16.6, S-16.14), `carry`
/// when it goes to the endpoint's own place (S-16.12), `body` when it has
/// one: `Content-Type`; inside the place, the endpoint's `headers` and its
/// key in its style, marked sensitive; for Anthropic, `anthropic-version`
/// (S-16.1). The Gateway's `Content-Type` and the endpoint's key replace a
/// header of the same name in `headers`, so each goes once (decision 476);
/// an `anthropic-version` in `headers` replaces the default inside the
/// place only (decision 461). Gemini's key goes as `x-goog-api-key`.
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

/// Whether a provider may redirect to `next` (decision 439): an address
/// S-16.24 allows, and one on this computer or the home network only on
/// the server written by hand (`base`'s scheme, host and port). The cloud
/// sheet's redirects use it too (decision 442).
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

/// `reply`, when 2xx; else the provider's error answer (S-16.21, S-8.31),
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
/// connection could be made, else `upstream_transport` (S-16.21).
fn failed(name: &str, error: &reqwest::Error) -> ApiError {
    if error.is_connect() {
        return unreachable(name, &causes(error));
    }
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_transport",
        format!(
            "could not reach the provider for model {name}: {}",
            causes(error)
        ),
    )
}

/// The 502 `upstream_connect` with `detail` (S-16.21).
fn unreachable(name: &str, detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_connect",
        format!("could not reach the provider for model {name}: {detail}"),
    )
}

#[cfg(test)]
#[path = "online-tests.rs"]
mod tests;
