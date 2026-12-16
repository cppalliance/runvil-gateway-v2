//! The model server's own routes for one local model (S-4.10, S-4.12;
//! `GET /props`, S-4.11, in `props`).
//!
//! `POST /tokenize` and `POST /detokenize` choose their model as chat does,
//! by exact or public name, and with the key or the cookie by a
//! forgiving name, and pass the body on as S-4.2 says: the
//! Gateway's own fields removed, `model` set to the name its model server
//! was started with. An online model is refused, a keyless caller first by
//! S-3.7 (so it learns nothing about online models), any other with
//! `model_not_local`. They take no request slot.
//!
//! `GET /metrics` and `GET /slots` (also with a trailing `/`) need the key
//! or the sign-in cookie, checked before the model is chosen, and
//! use only a loaded and ready local model, named in the `model` query
//! parameter by exact name, alias or public name, else the only one
//! loaded; they never load one. The model server's path (without a
//! trailing `/`) is asked with its key and the query without its `model`
//! pairs, within 30 seconds, and its status, `Content-Type` and body pass
//! on unchanged.

use crate::chat as choose;
use crate::chat::Ask;
use crate::chat::ChatServices;
use crate::chat::Chosen;
use crate::chat::held;
use crate::chat::online;
use crate::chat::read_object;
use crate::chat::relayed;
use crate::chat::with_known;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::registry::Credential;
use crate::library::hide::public_name;
use crate::library::names::Forms;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use gateway_platform::causes;
use gateway_platform::form_decode as decode;
use serde_json::Map;
use serde_json::Value;
use std::time::Duration;
/// The Gateway's own fields, which never reach a model server (S-4.3's
/// list, S-8.17's among them; the conductor's ruling 2 of feature 14).
const OWN_FIELDS: [&str; 7] = [
    "tool_call_retry",
    "trim_context",
    "tool_call_repair",
    "cancel_token",
    "conversation_id",
    "client_thread_id",
    "client_run_id",
];

/// The model server's tokenizer path, which the chat count also asks.
pub(in crate::chat) const TOKENIZE: &str = "/tokenize";

/// How long `/metrics` and `/slots` may take.
const STATISTICS_LIMIT: Duration = Duration::from_secs(30);

/// The most of a `/metrics` or `/slots` answer that is read, in bytes.
const STATISTICS_BODY_LIMIT: usize = 16 * 1024 * 1024;

/// Whether `credential` is the key or the sign-in cookie.
pub(in crate::chat) fn with_key(credential: Option<Credential>) -> bool {
    matches!(
        credential,
        Some(Credential::Key | Credential::NamedKey(..) | Credential::Cookie)
    )
}

/// Answers `POST /tokenize` or `POST /detokenize` (`path`).
pub(in crate::chat) async fn tokenizer(
    gate: &impl ChatServices,
    request: Request,
    path: &'static str,
) -> Response {
    let credential = request.extensions().get::<Credential>().copied();
    let answer = async {
        let body = read_object(request).await?;
        let forgiving = with_key(credential);
        let name = local_model(gate, credential, &body, (Forms::Plain, forgiving))?;
        // In progress while it runs.
        let in_progress = gate.models().request(&name);
        let response = relayed(gate, &name, Ask::Post(path, &body, None)).await?;
        Ok::<_, ApiError>(held(response, in_progress))
    };
    answer.await.unwrap_or_else(ApiError::into_response)
}

/// The local model `request` names on a route taking `forms`, forgiving
/// names only when `forgiving`; an online model is
/// refused, a keyless caller by S-3.7, others with `model_not_local`.
pub(in crate::chat) fn local_model(
    gate: &impl ChatServices,
    credential: Option<Credential>,
    request: &Map<String, Value>,
    (forms, forgiving): (Forms, bool),
) -> Result<String, ApiError> {
    match crate::chat::chosen(gate, request, forgiving, forms)? {
        Chosen::Local(name) => Ok(name),
        Chosen::Online(_) if !with_key(credential) => Err(online::needs_the_key()),
        Chosen::Online(name) => Err(online::not_local(&name, false)),
    }
}

/// The body sent on for `request`: the Gateway's own fields
/// removed, every other field kept in its place, and `model` set to
/// `started_as`, where it was or last.
pub(in crate::chat) fn passed(
    request: &Map<String, Value>,
    started_as: &str,
) -> Map<String, Value> {
    let mut body = request.clone();
    for field in OWN_FIELDS {
        body.shift_remove(field);
    }
    let model = Value::String(started_as.to_owned());
    match body.get_mut("model") {
        Some(value) => *value = model,
        None => {
            body.insert("model".to_owned(), model);
        }
    }
    body
}

/// Answers `GET /metrics` or `GET /slots` (`path`, without any trailing
/// `/`).
pub(in crate::chat) async fn statistics(
    gate: &impl ChatServices,
    request: Request,
    path: &'static str,
) -> Response {
    let query = request.uri().query().unwrap_or_default().to_owned();
    statistics_within(gate, &query, path, STATISTICS_LIMIT)
        .await
        .unwrap_or_else(ApiError::into_response)
}

/// The answer to `path` with the query `query`, asked of the model
/// server within `limit`.
pub(in crate::chat) async fn statistics_within(
    gate: &impl ChatServices,
    query: &str,
    path: &'static str,
    limit: Duration,
) -> Result<Response, ApiError> {
    let name = loaded(gate, model_asked(query))?;
    let Some(upstream) = gate.models().find(&name).and_then(|found| found.upstream) else {
        return Err(not_loaded(Some(&public_name(&name))));
    };
    let rest = without_model(query);
    let mut url = format!("http://127.0.0.1:{}{path}", upstream.port);
    if !rest.is_empty() {
        url = format!("{url}?{rest}");
    }
    let asked = async {
        let send = || {
            gate.relay()
                .client
                .get(url.as_str())
                .bearer_auth(&upstream.key)
                .send()
        };
        // Sent once more when it certainly never left.
        let reply = match send().await {
            Err(error) if error.is_connect() => send().await,
            other => other,
        };
        let reply = reply.map_err(|error| {
            if error.is_connect() {
                ApiError::new(
                    StatusCode::BAD_GATEWAY,
                    ErrorType::Server,
                    crate::http::error::ErrorCode::UpstreamConnect,
                    "llama.cpp server is not reachable",
                )
            } else {
                broke(path, &causes(&error))
            }
        })?;
        let status = reply.status();
        let content_type = reply.headers().get(CONTENT_TYPE).cloned();
        let body = whole(reply).await.map_err(|reason| broke(path, &reason))?;
        let mut response = Response::new(Body::from(body));
        *response.status_mut() = status;
        if let Some(content_type) = content_type {
            response.headers_mut().insert(CONTENT_TYPE, content_type);
        }
        Ok(response)
    };
    tokio::time::timeout(limit, asked)
        .await
        .unwrap_or_else(|_| {
            Err(broke(
                path,
                &format!("no whole reply within {} s", limit.as_secs()),
            ))
        })
}

/// The loaded and ready local model `asked` names, else the only one;
/// a model server found exited no longer counts.
fn loaded(gate: &impl ChatServices, asked: Option<String>) -> Result<String, ApiError> {
    for name in gate.models().running() {
        crate::llama::load::notice_if_exited(gate.models(), &name);
    }
    let running = gate.models().running();
    let Some(given) = asked else {
        return match running.as_slice() {
            [only] => Ok(only.clone()),
            [] => Err(not_loaded(None)),
            _ => Err(ApiError::malformed(
                "`model` is required when more than one model is loaded",
            )),
        };
    };
    let chosen = with_known(gate, false, |known| {
        choose::reached(gate.models(), known, &given, Forms::Aliases)
    })?;
    match chosen {
        Chosen::Local(name) if running.contains(&name) => Ok(name),
        Chosen::Local(name) => Err(not_loaded(Some(&public_name(&name)))),
        Chosen::Online(name) => Err(online::not_local(&name, false)),
    }
}

/// The 503 for a statistics request with no loaded model to ask: `name`
/// not loaded, or none at all.
fn not_loaded(name: Option<&str>) -> ApiError {
    let message = match name {
        Some(name) => format!("The model `{name}` is not loaded"),
        None => "No llama.cpp model is loaded".to_owned(),
    };
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        crate::http::error::ErrorCode::ModelNotLoaded,
        message,
    )
    .retry_after()
}

/// The 502 for a `path` answer that broke off for `reason`.
fn broke(path: &str, reason: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamTransport,
        format!("reading llama-server's {path} reply failed: {reason}"),
    )
}

/// The `model` query parameter: its first value, decoded; a value
/// that does not decode is kept as written, so it names no model (404)
/// rather than counting as absent.
pub(in crate::chat) fn model_asked(query: &str) -> Option<String> {
    query.split('&').find_map(|field| {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        (decode(name).as_deref() == Some("model"))
            .then(|| decode(value).unwrap_or_else(|| value.to_owned()))
    })
}

/// `query` without its `model` pairs, the others kept as written and in
/// order.
fn without_model(query: &str) -> String {
    query
        .split('&')
        .filter(|field| !field.is_empty())
        .filter(|field| {
            let name = field.split_once('=').map_or(*field, |(name, _)| name);
            decode(name).as_deref() != Some("model")
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// The whole body of `reply`, at most [`STATISTICS_BODY_LIMIT`] bytes.
async fn whole(mut reply: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(|error| causes(&error))? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > STATISTICS_BODY_LIMIT {
            return Err("the reply is larger than 16 MiB".to_owned());
        }
    }
    Ok(bytes)
}
