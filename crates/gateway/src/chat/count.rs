//! Counting a chat's tokens: `POST /v1/chat/completions/count_tokens`,
//! on a loaded local model, without loading, switching or
//! queueing anything.
//!
//! The checks come first, in order, and nothing is asked before they
//! pass: content parts the Gateway does not know,
//! the fields' kinds, pictures, sound and video, and an empty prompt. The
//! model is then the loaded one `model` names (exact name, alias or public
//! name, S-9.11), else the only one loaded. Its model server is asked
//! `POST /apply-template` with the cleaned-up chat (a `developer` turn
//! counts as `system`, a tool with a `function` but no `type` gets
//! `"type": "function"`), then `POST /tokenize` with the prompt it gave,
//! each within 30 seconds. A template that answers 500 for no messages or
//! a lone `assistant` turn is tried once more with an empty user turn in
//! front. The count takes no request slot; the model counts as having a
//! request in progress until the answer. Counts are not recorded
//! in the request monitor.

use crate::chat as choose;
use crate::chat::ChatServices;
use crate::chat::Chosen;
use crate::chat::Relay;
use crate::chat::online;
use crate::chat::read_object;
use crate::chat::upstream::read_bounded;
use crate::chat::with_known;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json as json_response;
use crate::library::hide::public_name;
use crate::library::names::Forms;
use crate::llama::models::Upstream;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::time::Duration;
/// How long each of the two steps may take.
pub(super) const STEP_LIMIT: Duration = Duration::from_secs(30);

/// The most of a step's answer that is read, in bytes.
const STEP_BODY_LIMIT: usize = 16 * 1024 * 1024;

/// The fields passed to `/apply-template` when sent, beside `messages` and
/// `tools`.
const TEMPLATE_FIELDS: [&str; 4] = [
    "tool_choice",
    "parallel_tool_calls",
    "response_format",
    "chat_template_kwargs",
];

/// Answers `POST /v1/chat/completions/count_tokens`.
pub(super) async fn count_tokens(gate: &impl ChatServices, request: Request) -> Response {
    answer(gate, request)
        .await
        .unwrap_or_else(ApiError::into_response)
}

/// The count for `request`, or its refusal.
async fn answer(gate: &impl ChatServices, request: Request) -> Result<Response, ApiError> {
    let request = read_object(request).await?;
    online::unknown_parts(&request)?;
    checked(&request)?;
    let name = counting_model(gate, request.get("model"))?;
    // In progress until the answer.
    let _in_progress = gate.models().request(&name);
    let Some(upstream) = gate.models().find(&name).and_then(|found| found.upstream) else {
        return Err(none_loaded());
    };
    let Some(tokens) = counted(gate.relay(), &upstream, template_body(&request)).await else {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorType::Server,
            crate::http::error::ErrorCode::TokenCountFailed,
            "Unable to count tokens with the loaded model tokenizer.",
        ));
    };
    let body = json!({"input_tokens": tokens, "model": public_name(&name)});
    Ok(json_response(StatusCode::OK, body.to_string().into_bytes()))
}

/// The refusal of the first problem in `request`'s fields.
fn checked(request: &Map<String, Value>) -> Result<(), ApiError> {
    if !matches!(
        request.get("model"),
        None | Some(Value::Null | Value::String(_))
    ) {
        return Err(ApiError::malformed("`model` must be a string"));
    }
    let Some(Value::Array(messages)) = request.get("messages") else {
        return Err(ApiError::malformed(
            "`messages` is required and must be a list",
        ));
    };
    if !messages.iter().all(Value::is_object) {
        return Err(ApiError::malformed("each message must be an object"));
    }
    let tools = match request.get("tools") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(tools)) => tools.as_slice(),
        Some(_) => return Err(ApiError::malformed("`tools` must be a list")),
    };
    if let Some(what) = media(messages) {
        return Err(refused(
            crate::http::error::ErrorCode::UnsupportedContent,
            format!("Cannot count tokens for messages containing {what}."),
        ));
    }
    if messages.is_empty() && tools.is_empty() {
        return Err(refused(
            crate::http::error::ErrorCode::EmptyPrompt,
            "Cannot count tokens for an empty prompt.".to_owned(),
        ));
    }
    Ok(())
}

/// A 400 with `code` and `message`.
fn refused(code: crate::http::error::ErrorCode, message: String) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        code,
        message,
    )
}

/// What the first picture, sound or video part in `messages` is, in
/// message order: `images`, `audio` or `video`.
fn media(messages: &[Value]) -> Option<&'static str> {
    messages
        .iter()
        .filter_map(|message| message.get("content")?.as_array())
        .flatten()
        .filter_map(|part| part.get("type")?.as_str())
        .find_map(|kind| match kind {
            "image_url" | "input_image" | "image" => Some("images"),
            "audio" | "input_audio" => Some("audio"),
            "video_url" | "input_video" | "video" => Some("video"),
            _ => None,
        })
}

/// The loaded local model that counts: the one `model` names by
/// exact name, alias or public name, else the only one loaded.
fn counting_model(gate: &impl ChatServices, model: Option<&Value>) -> Result<String, ApiError> {
    for name in gate.models().running() {
        crate::llama::load::notice_if_exited(gate.models(), &name);
    }
    let running = gate.models().running();
    if let Some(Value::String(given)) = model {
        let chosen = with_known(gate, false, |known| {
            choose::reached(gate.models(), known, given, Forms::Aliases)
        });
        if let Ok(Chosen::Local(name)) = chosen
            && running.contains(&name)
        {
            return Ok(name);
        }
    }
    match running.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(none_loaded()),
        _ => Err(ApiError::malformed(
            "`model` must name a loaded model when more than one model is loaded",
        )),
    }
}

/// The 503 when no local model is loaded.
fn none_loaded() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        crate::http::error::ErrorCode::ModelNotLoaded,
        "No GGUF model loaded. Load a GGUF model first.",
    )
    .retry_after()
}

/// The body for `/apply-template`: the cleaned-up `messages`, `tools` when
/// not empty, and the other fields of [`TEMPLATE_FIELDS`] that were sent.
fn template_body(request: &Map<String, Value>) -> Map<String, Value> {
    let mut body = Map::new();
    let messages = match request.get("messages") {
        Some(Value::Array(messages)) => messages.iter().map(as_counted).collect(),
        _ => Vec::new(),
    };
    body.insert("messages".to_owned(), Value::Array(messages));
    if let Some(Value::Array(tools)) = request.get("tools")
        && !tools.is_empty()
    {
        let tools = tools.iter().map(typed).collect();
        body.insert("tools".to_owned(), Value::Array(tools));
    }
    for field in TEMPLATE_FIELDS {
        if let Some(value) = request.get(field).filter(|value| !value.is_null()) {
            body.insert(field.to_owned(), value.clone());
        }
    }
    body
}

/// `message`, a `developer` turn counted as `system`.
fn as_counted(message: &Value) -> Value {
    let mut message = message.clone();
    if let Some(role) = message.get_mut("role")
        && *role == "developer"
    {
        *role = Value::String("system".to_owned());
    }
    message
}

/// `tool`, with `"type": "function"` added when it has a `function`
/// object and no `type`.
fn typed(tool: &Value) -> Value {
    let mut tool = tool.clone();
    if let Value::Object(fields) = &mut tool
        && fields.get("function").is_some_and(Value::is_object)
        && !fields.contains_key("type")
    {
        fields.insert("type".to_owned(), Value::String("function".to_owned()));
    }
    tool
}

/// The number of tokens of `body`'s chat on the model server at
/// `upstream`; `None` when either step fails.
async fn counted(relay: &Relay, upstream: &Upstream, body: Map<String, Value>) -> Option<usize> {
    let lone = match body.get("messages") {
        Some(Value::Array(messages)) => match messages.as_slice() {
            [] => true,
            [only] => only.get("role").is_some_and(|role| role == "assistant"),
            _ => false,
        },
        _ => false,
    };
    let template = "/apply-template";
    let applied = match step(
        relay,
        upstream,
        template,
        &Value::Object(body.clone()),
        STEP_LIMIT,
    )
    .await
    {
        Some((500, _)) if lone => {
            let mut again = body;
            if let Some(Value::Array(messages)) = again.get_mut("messages") {
                messages.insert(0, json!({"role": "user", "content": ""}));
            }
            step(relay, upstream, template, &Value::Object(again), STEP_LIMIT).await
        }
        applied => applied,
    };
    let prompt = match applied? {
        (200..=299, applied) => applied.get("prompt")?.as_str()?.to_owned(),
        _ => return None,
    };
    let asked = json!({"content": prompt, "add_special": true});
    match step(
        relay,
        upstream,
        crate::chat::llama_routes::TOKENIZE,
        &asked,
        STEP_LIMIT,
    )
    .await?
    {
        (200..=299, tokenized) => Some(tokenized.get("tokens")?.as_array()?.len()),
        _ => None,
    }
}

/// `body` posted to `path` on the model server at `upstream` with its key,
/// sent once more when it certainly never left: the answer's
/// status and JSON (`null` when it is not JSON), or `None` when no whole
/// answer came within `limit`.
pub(super) async fn step(
    relay: &Relay,
    upstream: &Upstream,
    path: &str,
    body: &Value,
    limit: Duration,
) -> Option<(u16, Value)> {
    let url = format!("http://127.0.0.1:{}{path}", upstream.port);
    let bytes = serde_json::to_vec(body).ok()?;
    let asked = async {
        let send = || {
            relay
                .client
                .post(url.as_str())
                .bearer_auth(&upstream.key)
                .header(CONTENT_TYPE, "application/json")
                .body(bytes.clone())
                .send()
        };
        let reply = match send().await {
            Err(error) if error.is_connect() => send().await,
            other => other,
        }
        .ok()?;
        let status = reply.status().as_u16();
        let answer = read_bounded(reply, STEP_BODY_LIMIT).await.ok()?;
        Some((
            status,
            serde_json::from_slice(&answer).unwrap_or(Value::Null),
        ))
    };
    tokio::time::timeout(limit, asked).await.ok().flatten()
}
