//! `POST /v1/rerank` (S-15.43, C-15.2): Jina's and Cohere's rerank shape
//! for key and sign-in cookie holders (the route's access, S-3.2, S-3.6).
//!
//! The body is checked first (`input`), before any model is chosen. The
//! model is named as on `POST /v1/embeddings` (S-9.11) and must be of kind
//! `classifier` (C-11.3): a local model whose entry says so, started in
//! rerank mode (S-15.44), or an online model of that kind, whose request
//! goes to its provider (S-16.5). The request goes on as it came; the
//! answer's results are checked and its `model` is the name the request
//! used ([`checked`]), other fields passing through.
//!
//! Not built yet (feature 21's later milestones): the wait for a request
//! slot (S-8.12).

use crate::chat::Ask;
use crate::chat::Chosen;
use crate::chat::chosen;
use crate::chat::embeddings::kind_mismatch;
use crate::chat::embeddings::kind_of;
use crate::chat::embeddings::rebuilt;
use crate::chat::embeddings::whole;
use crate::chat::held;
use crate::chat::online;
use crate::chat::online::Route;
use crate::chat::read_body;
use crate::chat::relayed;
use crate::chat::stream::Shape;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::library::hide::public_name;
use crate::library::names::Forms;
use crate::llama::models::ModelKind;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;
/// The route's path.
const PATH: &str = "/v1/rerank";

/// Answers `POST /v1/rerank`.
pub(in crate::chat) async fn handle(gate: &Gate, request: Request) -> Response {
    let answered = match read_body(request).await {
        Ok(bytes) => answer(gate, &bytes).await,
        Err(error) => Err(error),
    };
    answered.unwrap_or_else(ApiError::into_response)
}

/// The answer to the body `bytes`, or the failure before any reply started.
async fn answer(gate: &Gate, bytes: &[u8]) -> Result<Response, ApiError> {
    let request = self::parse(bytes)?;
    // Checked to be text.
    let asked = request
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let name = match chosen(gate, &request, true, Forms::Aliases)? {
        Chosen::Online(name) => {
            let started = tokio::time::Instant::now();
            let route = Route::Passed(PATH, Shape::Chat);
            let reply = online::answer(&gate.chat, &name, request, false, started, route).await?;
            return match reply.status() {
                StatusCode::OK => checked(reply, &asked).await,
                _ => Ok(reply),
            };
        }
        Chosen::Local(name) => name,
    };
    let kind = kind_of(gate, &name).unwrap_or_default();
    if kind != ModelKind::Classifier {
        return Err(kind_mismatch(
            &public_name(&name),
            kind,
            ModelKind::Classifier,
        ));
    }
    // In progress from the moment its model is chosen (S-10.10).
    let in_progress = gate.models.request(&name);
    let reply = relayed(gate, &name, Ask::Post(PATH, &request, None)).await?;
    if reply.status() != StatusCode::OK {
        return Ok(held(reply, in_progress));
    }
    let checked = checked(reply, &asked).await;
    drop(in_progress);
    checked
}

/// `reply` (a 200) as it is when every result is an object with an `index`
/// and a `relevance_score`, its `model` set to `asked`; else the 502
/// (S-15.43). A body that breaks or stalls is cut off ([`whole`]).
async fn checked(reply: Response, asked: &str) -> Result<Response, ApiError> {
    let (parts, bytes) = match whole(reply).await {
        Ok(read) => read,
        Err(cut) => return Ok(*cut),
    };
    let scored = |result: &Value| {
        let given = |field: &str| result.get(field).is_some_and(|value| !value.is_null());
        given("index") && given("relevance_score")
    };
    let mut answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let fine = answer
        .get("results")
        .and_then(Value::as_array)
        .is_some_and(|results| results.iter().all(scored));
    let Some(fields) = answer.as_object_mut().filter(|_| fine) else {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorType::Server,
            "upstream_protocol",
            format!(
                "The reply for model {asked} is not a rerank answer: it needs a list `results` of objects with `index` and `relevance_score`."
            ),
        ));
    };
    fields.insert("model".to_owned(), Value::String(asked.to_owned()));
    Ok(rebuilt(parts, answer.to_string().into()))
}

use crate::chat::object_of;
use serde::Deserializer as _;
use serde::de::IgnoredAny;
use serde::de::MapAccess;
use serde::de::Visitor;
use serde_json::Map;
/// The names a body may not repeat.
const NAMES: [&str; 4] = ["model", "query", "documents", "top_n"];

/// The body `bytes` as its object, once its fields are checked.
pub(crate) fn parse(bytes: &[u8]) -> Result<Map<String, Value>, ApiError> {
    let body = object_of(bytes)?;
    if repeated(bytes) {
        return Err(ApiError::malformed(
            "'model', 'query', 'documents' and 'top_n' may each be given only once.",
        ));
    }
    check(&body)?;
    Ok(body)
}

/// Checks the four fields of `body`.
fn check(body: &Map<String, Value>) -> Result<(), ApiError> {
    let text = |field: &str| body.get(field).and_then(Value::as_str);
    if text("model").is_none_or(str::is_empty) {
        return Err(ApiError::malformed("'model' must be a non-empty string."));
    }
    if text("query").is_none_or(|query| query.trim().is_empty()) {
        return Err(ApiError::malformed("'query' must be a non-empty string."));
    }
    let documents = body.get("documents").and_then(Value::as_array);
    if documents.is_none_or(|list| list.is_empty() || !list.iter().all(Value::is_string)) {
        return Err(ApiError::malformed(
            "'documents' must be a non-empty array of strings.",
        ));
    }
    match body.get("top_n") {
        None => Ok(()),
        Some(wanted) if wanted.is_u64() => Ok(()),
        Some(_) => Err(ApiError::malformed(
            "'top_n' must be a whole number, 0 or more.",
        )),
    }
}

/// Whether the object in `bytes` holds one of [`NAMES`] twice.
fn repeated(bytes: &[u8]) -> bool {
    struct Twice;
    impl<'de> Visitor<'de> for Twice {
        type Value = bool;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
            let mut seen: Vec<String> = Vec::new();
            let mut twice = false;
            while let Some(key) = map.next_key::<String>()? {
                map.next_value::<IgnoredAny>()?;
                if NAMES.contains(&key.as_str()) {
                    twice |= seen.contains(&key);
                    seen.push(key);
                }
            }
            Ok(twice)
        }
    }
    serde_json::Deserializer::from_slice(bytes)
        .deserialize_map(Twice)
        .unwrap_or(false)
}
