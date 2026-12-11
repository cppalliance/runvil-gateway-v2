//! `POST /v1/completions`, old-style completions (S-4.4).
//!
//! The model is chosen as a chat's is (S-4.1). An online model's request
//! goes to its provider ([`super::online`], S-16.4 to S-16.6). For a local
//! model, before it is loaded or anything is sent, the request is checked
//! ([`check`]): `prompt`, the options the model server would ignore, and
//! `max_tokens`. The body sent is S-4.2's, with a missing or `null`
//! `max_tokens` set to the context the model runs with, else 32,768
//! ([`body`]). The reply's chat ids become `cmpl-` ids, and a stream loses
//! its usage unless the request asked for it ([`super::stream::Shape`]).

use crate::chat::Ask;
use crate::chat::Chosen;
use crate::chat::chosen;
use crate::chat::held;
use crate::chat::online;
use crate::chat::online::Route;
use crate::chat::relayed;
use crate::chat::stream::Shape;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::library::names::Forms;
use crate::log::monitor::Recording;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
/// The route's path.
pub(crate) const PATH: &str = "/v1/completions";

/// The reply length when the model's context is not known (S-4.4).
const DEFAULT_LENGTH: u64 = 32_768;

/// The answer to an old-style completion `request`, `keyless` when the
/// caller came in by loopback trust alone, `forgiving` when it may use
/// forgiving names; `recording` learns the local model chosen.
pub(crate) async fn answer(
    gate: &Gate,
    (keyless, forgiving): (bool, bool),
    request: Map<String, Value>,
    recording: Option<&Recording>,
) -> Result<Response, ApiError> {
    let name = match chosen(gate, &request, forgiving, Forms::Aliases)? {
        Chosen::Local(name) => name,
        Chosen::Online(name) => {
            let started = tokio::time::Instant::now();
            // Passed on as it comes (S-16.7).
            let route = Route::Passed(PATH, Shape::Chat);
            return online::answer(&gate.chat, &name, request, keyless, started, route).await;
        }
    };
    if let Some(recording) = recording {
        recording.chose_local(&name);
    }
    crate::chat::checks::kind(gate, &name)?;
    check(&request)?;
    // In progress from the moment its model is chosen (S-10.10).
    let in_progress = gate.models.request(&name);
    let response = relayed(gate, &name, Ask::Completions(&request)).await?;
    Ok(held(response, in_progress))
}

/// S-4.4's checks, in order; the first problem is the answer.
pub(crate) fn check(request: &Map<String, Value>) -> Result<(), ApiError> {
    match request.get("prompt") {
        None | Some(Value::Null) => return Err(no_prompt()),
        Some(Value::String(text)) if text.is_empty() => return Err(no_prompt()),
        Some(Value::Array(items)) if items.is_empty() => return Err(no_prompt()),
        Some(Value::String(_) | Value::Array(_)) => {}
        Some(Value::Object(object)) if object.contains_key("prompt_string") => {}
        Some(_) => {
            return Err(ApiError::malformed(
                "'prompt' must be a string, an array or a {\"prompt_string\": ...} object.",
            ));
        }
    }
    for option in ["echo", "suffix"] {
        if request.get(option).is_some_and(truthy) {
            return Err(ignored(option));
        }
    }
    if let Some(best_of) = request.get("best_of").filter(|value| !value.is_null()) {
        let answers = request
            .get("n_cmpl")
            .filter(|value| !value.is_null())
            .or_else(|| request.get("n").filter(|value| !value.is_null()));
        let one = Value::from(1);
        if !same_number(best_of, &one) && !answers.is_some_and(|n| same_number(best_of, n)) {
            return Err(ignored("best_of"));
        }
    }
    match request.get("max_tokens") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(n) if n < 0 => Err(ApiError::malformed("'max_tokens' must be at least 0.")),
            Some(_) => Ok(()),
            None if number.as_u64().is_some() => Ok(()),
            None => match number.as_f64() {
                Some(float) if float.fract() == 0.0 && float >= 0.0 => Ok(()),
                Some(float) if float.fract() == 0.0 => {
                    Err(ApiError::malformed("'max_tokens' must be at least 0."))
                }
                _ => Err(not_integer()),
            },
        },
        Some(_) => Err(not_integer()),
    }
}

/// Whether `value` is "true" as S-4.4 reads `echo` and `suffix`: `true`, a
/// number other than 0, a non-empty string, list or object.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(object) => !object.is_empty(),
    }
}

/// Whether `a` and `b` are the same number, or the same value.
fn same_number(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() < f64::EPSILON,
        _ => a == b,
    }
}

/// The body sent for `request` to the model started as `started_as`,
/// whose model server runs with `context` (S-4.2, S-4.4).
pub(crate) fn body(
    request: &Map<String, Value>,
    started_as: &str,
    context: Option<u32>,
) -> Map<String, Value> {
    let mut body = crate::chat::llama_routes::passed(request, started_as);
    let length = context.map_or(DEFAULT_LENGTH, u64::from);
    match body.get_mut("max_tokens") {
        Some(slot) if slot.is_null() => *slot = Value::from(length),
        Some(_) => {}
        None => {
            body.insert("max_tokens".to_owned(), Value::from(length));
        }
    }
    body
}

/// Whether `request` asked for its stream's usage.
pub(crate) fn wants_usage(request: &Map<String, Value>) -> bool {
    request
        .get("stream_options")
        .and_then(|options| options.get("include_usage"))
        == Some(&Value::Bool(true))
}

/// The refusal of a missing or empty `prompt`.
fn no_prompt() -> ApiError {
    ApiError::malformed("'prompt' is required for completions.")
}

/// The refusal of a `max_tokens` that is not a whole number.
fn not_integer() -> ApiError {
    ApiError::malformed("'max_tokens' must be an integer.")
}

/// The refusal of `option`, which the model server would ignore.
fn ignored(option: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "unsupported_parameter",
        format!("{option} is not supported for completions."),
    )
}

#[cfg(test)]
#[path = "completions-tests.rs"]
mod tests;
