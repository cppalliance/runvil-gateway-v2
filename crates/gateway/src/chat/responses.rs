//! `POST /v1/responses`, OpenAI's Responses format (S-4.9).
//!
//! The model is chosen as a chat's is (S-4.1). An online model's request
//! goes to its provider ([`super::online`], S-16.4 to S-16.6). For a local
//! model, S-5.5's checks come first (`checks`), before anything is
//! loaded; the body is then passed to the model server's own
//! `/v1/responses` as S-4.2 says, and its reply comes back plain or
//! streamed. A stream ends well at `response.completed`,
//! `response.incomplete` or `response.failed`, as at `data: [DONE]` (the
//! conductor's ruling); an early stream's error is `response.failed`
//! (S-8.2). The Gateway's own errors in a stream that has started are
//! S-8.7's `data: {"error": ...}` (KNOWN-ISSUES.md K-33; PLAN-14.md
//! question B).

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
use crate::library::names::Forms;
use crate::log::monitor::Recording;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
/// The route's path.
pub(crate) const PATH: &str = "/v1/responses";

/// The answer to a Responses `request`, as [`super::completions::answer`]
/// answers its own.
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
            let route = Route::Passed(PATH, Shape::Responses);
            return online::answer(&gate.chat, &name, request, keyless, started, route).await;
        }
    };
    if let Some(recording) = recording {
        recording.chose_local(&name);
    }
    crate::chat::checks::kind(gate, &name)?;
    self::check(&request)?;
    let in_progress = gate.models.request(&name);
    let response = relayed(
        gate,
        &name,
        Ask::Post(PATH, &request, Some(Shape::Responses)),
    )
    .await?;
    Ok(held(response, in_progress))
}

use crate::chat::boolean;
use crate::chat::whole;
use crate::http::error::ErrorType;
use axum::http::StatusCode;
/// The statuses a call item may have.
const STATUSES: [&str; 3] = ["in_progress", "completed", "incomplete"];

/// The roles a message item may have.
const ROLES: [&str; 4] = ["system", "user", "assistant", "developer"];

/// Checks `request` as S-5.5 says.
pub(in crate::chat) fn check(request: &Map<String, Value>) -> Result<(), ApiError> {
    let input = present(request, "input");
    if let Some(input) = input
        && !valid_input(input)
    {
        return Err(malformed(
            "input: must be a string or a list of input items",
            Some("input"),
        ));
    }
    kinds(request)?;
    for field in ["previous_response_id", "conversation"] {
        if present(request, field).is_some() {
            return Err(unsupported(
                format!(
                    "'{field}' is not supported. Send the full conversation history in 'input'."
                ),
                field,
            ));
        }
    }
    let items = input
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if items
        .iter()
        .any(|item| item.get("type") == Some(&Value::from("item_reference")))
    {
        return Err(unsupported(
            "Responses input items of type 'item_reference' are not supported. Send the full conversation history in 'input', for example with 'store' set to false."
                .to_owned(),
            "input",
        ));
    }
    conversation(request, input, items)?;
    tools_named(request)
}

/// `field` of `request` when present and not `null`.
fn present<'a>(request: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    request.get(field).filter(|value| !value.is_null())
}

/// Whether `input` is a string or a list of items S-5.5 accepts.
fn valid_input(input: &Value) -> bool {
    match input {
        Value::String(_) => true,
        Value::Array(items) => items.iter().all(valid_item),
        _ => false,
    }
}

/// Whether `item` is an input item S-5.5 accepts.
fn valid_item(item: &Value) -> bool {
    let Value::Object(item) = item else {
        return false;
    };
    let text = |field: &str| item.get(field).is_some_and(Value::is_string);
    let output = || matches!(item.get("output"), Some(Value::String(_) | Value::Array(_)));
    let status = || match item.get("status") {
        None | Some(Value::Null) => true,
        Some(Value::String(status)) => STATUSES.contains(&status.as_str()),
        Some(_) => false,
    };
    let kind = item.get("type");
    match kind.and_then(Value::as_str) {
        Some("function_call") => text("call_id") && text("name") && text("arguments") && status(),
        Some("function_call_output" | "custom_tool_call_output") => {
            text("call_id") && output() && status()
        }
        Some("custom_tool_call") => text("call_id") && text("name") && text("input") && status(),
        _ => {
            let message = item.get("role").is_some_and(|role| !role.is_null())
                || kind == Some(&Value::from("message"));
            if !message {
                return kind.is_some_and(Value::is_string);
            }
            let typed =
                matches!(kind, None | Some(Value::Null)) || kind == Some(&Value::from("message"));
            let role = item
                .get("role")
                .and_then(Value::as_str)
                .is_some_and(|role| ROLES.contains(&role));
            let content = matches!(
                item.get("content"),
                Some(Value::String(_) | Value::Array(_))
            );
            typed && role && content
        }
    }
}

/// S-5.5's second step: each field's kind, when present and not `null`.
fn kinds(request: &Map<String, Value>) -> Result<(), ApiError> {
    if present(request, "instructions").is_some_and(|value| !value.is_string()) {
        return Err(malformed(
            "instructions: must be a string",
            Some("instructions"),
        ));
    }
    if let Some(value) = present(request, "max_output_tokens") {
        match whole(value) {
            Err(reason) => {
                return Err(malformed(
                    &format!("max_output_tokens: {reason}"),
                    Some("max_output_tokens"),
                ));
            }
            Ok(n) if n < 1 => {
                return Err(malformed(
                    "max_output_tokens: must be at least 1",
                    Some("max_output_tokens"),
                ));
            }
            Ok(_) => {}
        }
    }
    flag(request, "stream")?;
    if let Some(tools) = present(request, "tools") {
        let Value::Array(tools) = tools else {
            return Err(malformed("tools: must be a list", Some("tools")));
        };
        if let Some(at) = tools.iter().position(|tool| !tool.is_object()) {
            return Err(malformed(
                &format!("tools.{at}: must be an object"),
                Some("tools"),
            ));
        }
    }
    flag(request, "parallel_tool_calls")?;
    flag(request, "store")?;
    for field in ["previous_response_id", "user"] {
        if present(request, field).is_some_and(|value| !value.is_string()) {
            return Err(malformed(
                &format!("{field}: must be a string"),
                Some(field),
            ));
        }
    }
    if present(request, "metadata").is_some_and(|value| !value.is_object()) {
        return Err(malformed("metadata: must be an object", Some("metadata")));
    }
    Ok(())
}

/// The refusal of `field` when present, not `null` and not a boolean.
fn flag(request: &Map<String, Value>, field: &'static str) -> Result<(), ApiError> {
    match present(request, field).map(boolean) {
        Some(Err(reason)) => Err(malformed(&format!("{field}: {reason}"), Some(field))),
        _ => Ok(()),
    }
}

/// S-5.5's fourth step: the refusal of a request with no conversation, or
/// with system turns only. `items` are `input`'s items, when it is a list.
fn conversation(
    request: &Map<String, Value>,
    input: Option<&Value>,
    items: &[Value],
) -> Result<(), ApiError> {
    let custom: Vec<&str> = present(request, "tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|tool| tool.get("type") == Some(&Value::from("custom")))
        .filter_map(|tool| tool.get("name")?.as_str())
        .collect();
    let custom_calls: Vec<&str> = items
        .iter()
        .filter(|item| item.get("type") == Some(&Value::from("custom_tool_call")))
        .filter(|item| {
            item.get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| custom.contains(&name))
        })
        .filter_map(|item| item.get("call_id")?.as_str())
        .collect();
    let mut turn = matches!(input, Some(Value::String(text)) if !text.is_empty());
    let mut system = present(request, "instructions")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty());
    for item in items {
        let kind = item.get("type").and_then(Value::as_str);
        let role = item.get("role").and_then(Value::as_str);
        match (kind, role) {
            (_, Some("system" | "developer")) if kind.is_none_or(|kind| kind == "message") => {
                system = true;
            }
            (_, Some(_)) if kind.is_none_or(|kind| kind == "message") => turn = true,
            (Some("function_call" | "function_call_output"), _) => turn = true,
            (Some("custom_tool_call"), _) => {
                turn |= item
                    .get("call_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| custom_calls.contains(&id));
            }
            (Some("custom_tool_call_output"), _) => {
                turn |= item
                    .get("call_id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| custom_calls.contains(&id));
            }
            _ => {}
        }
    }
    match (turn, system) {
        (true, _) => Ok(()),
        (false, false) => Err(malformed("No input provided.", None)),
        (false, true) => Err(malformed(
            "At least one non-system message is required.",
            None,
        )),
    }
}

/// S-5.5's fifth step: every function tool names its function, and a
/// forced function names one (S-5.3; `name` or `function.name`).
fn tools_named(request: &Map<String, Value>) -> Result<(), ApiError> {
    let named = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .is_some_and(|name| !name.trim().is_empty())
    };
    let tools = present(request, "tools").and_then(Value::as_array);
    let unnamed = tools
        .into_iter()
        .flatten()
        .any(|tool| tool.get("type") == Some(&Value::from("function")) && !named(tool.get("name")));
    if unnamed {
        return Err(malformed(
            "Invalid 'tools': each function tool must have a 'name'.",
            Some("tools"),
        ));
    }
    if let Some(Value::Object(choice)) = request.get("tool_choice") {
        let forced = choice.get("type") == Some(&Value::from("function"));
        let name = choice
            .get("function")
            .and_then(|function| function.get("name"));
        if forced && !named(choice.get("name")) && !named(name) {
            return Err(malformed(
                "Invalid 'tool_choice': the forced function must have a 'name'.",
                Some("tool_choice"),
            ));
        }
    }
    Ok(())
}

/// A 400 `malformed_request` with `message`, naming `param` when given.
fn malformed(message: &str, param: Option<&'static str>) -> ApiError {
    let error = ApiError::malformed(message.to_owned());
    match param {
        Some(param) => error.with_param(param),
        None => error,
    }
}

/// A 400 `unsupported_parameter` with `message`, naming `param`.
fn unsupported(message: String, param: &'static str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "unsupported_parameter",
        message,
    )
    .with_param(param)
}

#[cfg(test)]
#[path = "responses-checks-tests.rs"]
mod checks_tests;
