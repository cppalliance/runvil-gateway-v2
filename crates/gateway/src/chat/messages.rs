//! Anthropic Messages, `POST /v1/messages` (S-4.6), and their token count,
//! `POST /v1/messages/count_tokens` (S-4.7).
//!
//! Before anything else, `system` turns inside `messages` are moved
//! (`system`, S-5.7), for local and online models alike. The model is
//! then chosen as a chat's is (S-4.1). An online model's request goes to
//! its `anthropic` connection in Anthropic's own format
//! ([`super::online`], S-16.14). For a local model, S-5.4's checks come
//! first (`checks`), before anything is loaded; a count's picture links
//! become a 1×1 PNG ([`swap`], S-14.12; pictures on `/v1/messages` pass as
//! they are until feature 19). The body is then passed to the model
//! server's own route as S-4.2 says, the Gateway's fields removed and
//! `thinking` as sent (S-6.13). A Messages stream ends well at
//! `message_stop` (the conductor's ruling for 19.13); the count is never
//! streamed and takes no request slot. Every answer that is not 2xx, and
//! every error event, is in Anthropic's shape (`errors`, S-4.8).

use crate::chat::Ask;
use crate::chat::Chosen;
use crate::chat::chosen;
use crate::chat::held;
use crate::chat::online;
use crate::chat::online::Route;
use crate::chat::read_object;
use crate::chat::relayed;
pub(in crate::chat) use crate::chat::routes::COUNT_PATH;
pub(in crate::chat) use crate::chat::routes::PATH;
use crate::chat::stream::Shape;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::registry::Credential;
use crate::library::names::Forms;
use crate::log::monitor::Recording;
use axum::extract::Request;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
/// The answer to an Anthropic Messages `request`, `keyless` when the
/// caller came in by loopback trust alone, `forgiving` when it may use
/// forgiving names; `recording` learns the local model chosen.
pub(crate) async fn answer(
    gate: &Gate,
    (keyless, forgiving): (bool, bool),
    mut request: Map<String, Value>,
    recording: Option<&Recording>,
) -> Result<Response, ApiError> {
    self::moved(&mut request);
    let name = match chosen(gate, &request, forgiving, Forms::Aliases)? {
        Chosen::Local(name) => name,
        Chosen::Online(name) => {
            let started = tokio::time::Instant::now();
            let route = Route::Native(PATH);
            return online::answer(&gate.chat, &name, request, keyless, started, route).await;
        }
    };
    if let Some(recording) = recording {
        recording.chose_local(&name);
    }
    crate::chat::checks::kind(gate, &name)?;
    self::check(&request, false)?;
    // In progress from the moment its model is chosen (S-10.10).
    let in_progress = gate.models.request(&name);
    let asked = Ask::Post(PATH, &request, Some(Shape::Messages));
    let response = relayed(gate, &name, asked).await?;
    Ok(held(response, in_progress))
}

/// Answers `POST /v1/messages/count_tokens` (S-4.7), its errors in
/// Anthropic's shape.
pub(crate) async fn count_tokens(gate: &Gate, request: Request) -> Response {
    let credential = request.extensions().get::<Credential>().copied();
    let keyless = credential == Some(Credential::Nothing);
    let forgiving = crate::chat::llama_routes::with_key(credential);
    let answer = async {
        let mut body = read_object(request).await?;
        self::moved(&mut body);
        let name = match chosen(gate, &body, forgiving, Forms::Aliases)? {
            Chosen::Local(name) => name,
            Chosen::Online(name) => {
                let started = tokio::time::Instant::now();
                let route = Route::Native(COUNT_PATH);
                return online::answer(&gate.chat, &name, body, keyless, started, route).await;
            }
        };
        crate::chat::checks::kind(gate, &name)?;
        self::check(&body, true)?;
        self::swapped(&mut body)?;
        // In progress while it runs, with no request slot (S-4.2, S-10.10).
        let in_progress = gate.models.request(&name);
        let response = relayed(gate, &name, Ask::Post(COUNT_PATH, &body, None)).await?;
        Ok::<_, ApiError>(held(response, in_progress))
    };
    answer.await.unwrap_or_else(response)
}

use crate::chat::boolean;
use crate::chat::whole;
/// The block types a message that is not the assistant's may hold.
const USER_BLOCKS: [&str; 6] = [
    "text",
    "image",
    "tool_use",
    "tool_result",
    "search_result",
    "document",
];

/// The document sources the model server can read.
const DOCUMENT_SOURCES: [&str; 2] = ["text", "content"];

/// The server tools that still need a `name` without an `input_schema`.
const NAMED_TOOLS: [&str; 4] = ["bash_", "text_editor_", "computer_", "memory_"];

/// S-5.4's checks on `request`; `counting` on `/v1/messages/count_tokens`.
pub(crate) fn check(request: &Map<String, Value>, counting: bool) -> Result<(), ApiError> {
    if let Some(Err(reason)) = present(request, "max_tokens").map(whole) {
        return refused(&format!("max_tokens: {reason}"));
    }
    let turns = match request.get("messages") {
        None => return refused("messages: required field is missing"),
        Some(Value::Array(turns)) => turns,
        Some(_) => return refused("messages: must be a list"),
    };
    for (at, turn) in turns.iter().enumerate() {
        message(at, turn)?;
    }
    if present(request, "system").is_some_and(|system| !system.is_string() && !system.is_array()) {
        return refused("system: must be a string or a list");
    }
    let tools = match present(request, "tools") {
        None => &Vec::new(),
        Some(Value::Array(tools)) => tools,
        Some(_) => return refused("tools: must be a list"),
    };
    for (at, tool) in tools.iter().enumerate() {
        tool_fields(at, tool)?;
    }
    if let Some(Err(reason)) = present(request, "stream").map(boolean) {
        return refused(&format!("stream: {reason}"));
    }
    if !counting && present(request, "max_tokens").is_none() {
        return refused("max_tokens: required field is missing");
    }
    tools.iter().try_for_each(tool_needs)
}

/// The checks on the message at `at`.
fn message(at: usize, turn: &Value) -> Result<(), ApiError> {
    let Some(turn) = turn.as_object() else {
        return refused(&format!("messages.{at}: must be an object"));
    };
    let role = turn.get("role");
    if role.and_then(Value::as_str) != Some("assistant") {
        for block in turn
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = block.get("type").and_then(Value::as_str);
            if !kind.is_some_and(|kind| USER_BLOCKS.contains(&kind)) {
                return refused(&format!(
                    "messages.{at}: content block type {} is not supported in a user message",
                    named(kind)
                ));
            }
            if kind == Some("document") {
                let source = block
                    .get("source")
                    .and_then(|source| source.get("type"))
                    .and_then(Value::as_str);
                if !source.is_some_and(|source| DOCUMENT_SOURCES.contains(&source)) {
                    return refused(&format!(
                        "messages.{at}: document source type {} is not supported; only text and content documents can be read",
                        named(source)
                    ));
                }
            }
        }
    }
    match role {
        None => return refused(&format!("messages.{at}.role: required field is missing")),
        Some(Value::String(role)) if role == "user" || role == "assistant" => {}
        Some(_) => {
            return refused(&format!(
                "messages.{at}.role: must be one of user, assistant"
            ));
        }
    }
    match turn.get("content") {
        None => refused(&format!("messages.{at}.content: required field is missing")),
        Some(Value::String(_) | Value::Array(_)) => Ok(()),
        Some(Value::Null) if role.and_then(Value::as_str) == Some("assistant") => Ok(()),
        Some(_) => refused(&format!(
            "messages.{at}.content: must be a string or a list"
        )),
    }
}

/// The checks on the fields of the tool at `at`.
fn tool_fields(at: usize, tool: &Value) -> Result<(), ApiError> {
    let Some(tool) = tool.as_object() else {
        return refused(&format!("tools.{at}: must be an object"));
    };
    for field in ["type", "name", "description"] {
        if present(tool, field).is_some_and(|value| !value.is_string()) {
            return refused(&format!("tools.{at}.{field}: must be a string"));
        }
    }
    if present(tool, "input_schema").is_some_and(|schema| !schema.is_object()) {
        return refused(&format!("tools.{at}.input_schema: must be an object"));
    }
    Ok(())
}

/// What a tool needs: an `input_schema` unless it is a server tool (a
/// string `type`), and a `name` when it is a client tool.
fn tool_needs(tool: &Value) -> Result<(), ApiError> {
    let schema = tool.get("input_schema").filter(|schema| !schema.is_null());
    let kind = tool.get("type").and_then(Value::as_str);
    let name = tool.get("name").and_then(Value::as_str);
    if schema.is_none() && kind.is_none() {
        return refused(&format!(
            "Tool {} is missing required field 'input_schema'.",
            named(name)
        ));
    }
    let client = schema.is_some() || kind.is_some_and(named_server_tool);
    if client && name.is_none_or(str::is_empty) {
        return refused("Client tool is missing required field 'name'.");
    }
    Ok(())
}

/// Whether `kind` is one of the server tools that still take a name: a
/// known prefix followed by 8 digits.
fn named_server_tool(kind: &str) -> bool {
    NAMED_TOOLS.iter().any(|prefix| {
        kind.strip_prefix(prefix)
            .is_some_and(|date| date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

/// `value` in single quotes, or `(none)`.
fn named(value: Option<&str>) -> String {
    value.map_or_else(|| "(none)".to_owned(), |value| format!("'{value}'"))
}

/// `object`'s `field`, unless missing or `null`.
fn present<'a>(object: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    object.get(field).filter(|value| !value.is_null())
}

/// The 400 with `message`.
fn refused<T>(message: &str) -> Result<T, ApiError> {
    Err(ApiError::malformed(message))
}

use axum::body::Bytes;
use serde_json::json;
/// The Anthropic error type for `status` (S-4.8).
fn kind(status: u16) -> &'static str {
    match status {
        400 => "invalid_request_error",
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        409 => "conflict_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    }
}

/// Anthropic's error body with `kind` and `message`.
fn body_of(kind: &str, message: &str) -> Value {
    json!({"type": "error", "request_id": null, "error": {"type": kind, "message": message}})
}

/// Whether `value` is already an Anthropic error body.
fn is_anthropic(value: &Value) -> bool {
    value.get("type").and_then(Value::as_str) == Some("error")
        && value.get("error").is_some_and(Value::is_object)
}

/// The provider's own body of `error`, when it is already Anthropic's.
fn passed(error: &ApiError) -> Option<(&[u8], Value)> {
    let bytes = error.passed_body()?;
    let value: Value = serde_json::from_slice(bytes).ok()?;
    is_anthropic(&value).then_some((bytes, value))
}

/// The answer for `error` in Anthropic's shape.
pub(in crate::chat) fn response(error: ApiError) -> Response {
    let body = match passed(&error) {
        Some((bytes, _)) => bytes.to_vec(),
        None => body_of(kind(error.status().as_u16()), error.message())
            .to_string()
            .into_bytes(),
    };
    error.into_response_with(body)
}

/// An early stream's one error event for `error` (S-8.2).
pub(in crate::chat) fn early_event(error: &ApiError) -> Bytes {
    let body = match passed(error) {
        Some((_, value)) => value,
        None => body_of(kind(error.status().as_u16()), error.message()),
    };
    Bytes::from(format!("event: error\ndata: {body}\n\n"))
}

/// `event`, whose data is `data`, as sent on when it is an error event
/// (its data an object with `error`): unchanged when already Anthropic's,
/// else `event: error` with Anthropic's body (S-4.8, S-8.8); `None` for
/// any other event.
pub(in crate::chat) fn stream_event(event: &[u8], data: &str) -> Option<Vec<u8>> {
    let value: Value = serde_json::from_str(data).ok()?;
    let error = value.as_object()?.get("error")?;
    if is_anthropic(&value) {
        return Some(event.to_vec());
    }
    let named = error.get("type").and_then(Value::as_str);
    let numeric = error.get("code").and_then(Value::as_u64);
    let kind = match named {
        Some("invalid_request_error" | "exceed_context_size_error") => "invalid_request_error",
        _ if numeric == Some(400) => "invalid_request_error",
        Some("rate_limit_error") => "rate_limit_error",
        _ => "api_error",
    };
    let message = match error.get("message") {
        Some(Value::String(message)) => message.clone(),
        Some(other) => other.to_string(),
        None => match error {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        },
    };
    Some(format!("event: error\ndata: {}\n\n", body_of(kind, &message)).into_bytes())
}

/// The Gateway's own error event with `message` (S-8.7): its type is
/// `server_error`, so Anthropic's `api_error`.
pub(in crate::chat) fn own_event(message: &str) -> String {
    format!("event: error\ndata: {}\n\n", body_of("api_error", message))
}

/// A 1×1 PNG, as base64.
pub(crate) const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/// How many characters of a link are read for bare base64 (S-14.13).
const BARE_HEAD: usize = 64;

/// The most characters of a link's scheme kept (S-14.13).
const SCHEME_LIMIT: usize = 16;

/// Swaps every `https` picture link of `request`'s `system` and messages
/// for the pixel; the refusal of a link with another scheme.
pub(crate) fn swapped(request: &mut Map<String, Value>) -> Result<(), ApiError> {
    for field in ["system", "messages"] {
        if let Some(value) = request.get_mut(field) {
            walk(value)?;
        }
    }
    Ok(())
}

/// Swaps the links of `value` and of everything inside it, in order.
fn walk(value: &mut Value) -> Result<(), ApiError> {
    match value {
        Value::Array(items) => items.iter_mut().try_for_each(walk),
        Value::Object(object) => {
            // By shape, whatever the object's own `type` (the review's fix).
            image(object)?;
            image_url(object)?;
            object.values_mut().try_for_each(walk)
        }
        _ => Ok(()),
    }
}

/// An object whose `source` is a `url` one (an Anthropic image block, or
/// any other): an `https` link becomes the pixel's `base64` source.
fn image(block: &mut Map<String, Value>) -> Result<(), ApiError> {
    let Some(source) = block.get_mut("source") else {
        return Ok(());
    };
    if source.get("type").and_then(Value::as_str) != Some("url") {
        return Ok(());
    }
    let Some(link) = source.get("url").and_then(Value::as_str) else {
        return Ok(());
    };
    if swap(link)? {
        *source = json!({"type": "base64", "media_type": "image/png", "data": PIXEL});
    }
    Ok(())
}

/// An object with an `image_url` key (OpenAI's style: a string or an
/// object with `url`): an `https` link becomes the pixel as a data link.
fn image_url(block: &mut Map<String, Value>) -> Result<(), ApiError> {
    let slot = match block.get_mut("image_url") {
        Some(Value::Object(inner)) => inner.get_mut("url"),
        other => other,
    };
    let Some(slot) = slot else {
        return Ok(());
    };
    let Some(link) = slot.as_str() else {
        return Ok(());
    };
    if swap(link)? {
        *slot = Value::String(format!("data:image/png;base64,{PIXEL}"));
    }
    Ok(())
}

/// Whether `link` is to be swapped for the pixel (`https`); `false` for a
/// data link or bare base64; the refusal of any other scheme.
fn swap(link: &str) -> Result<bool, ApiError> {
    match scheme(link).as_deref() {
        None | Some("data") => Ok(false),
        Some("https") => Ok(true),
        Some(other) => Err(ApiError::malformed(format!(
            "Unsupported image URL scheme ('{other}:'). Send the image over https, or as a base64 data URL."
        ))),
    }
}

/// `link`'s scheme in lower case, as S-14.13 reads it; `None` for bare
/// base64.
fn scheme(link: &str) -> Option<String> {
    let link =
        link.trim_start_matches(|character: char| character.is_control() || character == ' ');
    let head: String = link.chars().take(BARE_HEAD).collect();
    let bare = !head.contains(':')
        && head
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "+/=_- ".contains(character));
    if bare {
        return None;
    }
    let scheme = link.split(':').next().unwrap_or_default();
    Some(
        scheme
            .chars()
            .take(SCHEME_LIMIT)
            .collect::<String>()
            .to_lowercase(),
    )
}

use std::fmt::Write as _;
/// The end of Claude Code's output-style reminder, after the style's name.
const STYLE_REMINDER: &str =
    " output style is active. Remember to follow the specific guidelines for this style.";

/// Where the walk is: the turns written, the notes held and the texts for
/// `system`.
#[derive(Debug, Default)]
struct Walk {
    out: Vec<Value>,
    held: Vec<String>,
    to_system: Vec<String>,
}

/// Moves the `system` turns of `request`'s `messages` (S-5.7); a request
/// with none is left as it is.
pub(in crate::chat) fn moved(request: &mut Map<String, Value>) {
    let Some(Value::Array(turns)) = request.get_mut("messages") else {
        return;
    };
    if !turns.iter().any(is_system) {
        return;
    }
    let turns = std::mem::take(turns);
    let mut kept: Vec<String> = Vec::new();
    if let Some(system) = request.get("system").filter(|value| !value.is_null()) {
        kept.push(text_of(Some(system)));
    }
    let mut walk = Walk::default();
    for mut turn in turns {
        if is_system(&turn) {
            let text = text_of(turn.get("content"));
            if repeated_reminder(&text, &kept) {
                continue;
            }
            kept.push(text.clone());
            walk.place(text);
            continue;
        }
        if role(&turn) == Some("user") && !walk.held.is_empty() {
            let held = std::mem::take(&mut walk.held);
            let note = held.iter().map(|text| wrap(text)).collect::<Vec<_>>();
            if !put(&mut turn, &note.join("\n"), true) {
                walk.to_system.extend(held);
            }
        }
        walk.out.push(turn);
    }
    let Walk {
        out,
        held,
        mut to_system,
    } = walk;
    to_system.extend(held);
    request.insert("messages".to_owned(), Value::Array(out));
    add_to_system(request, to_system);
}

impl Walk {
    /// Places one kept text.
    fn place(&mut self, text: String) {
        if text.trim().is_empty() {
            self.to_system.push(text);
            return;
        }
        let Some(last) = self.out.last_mut() else {
            self.to_system.push(text);
            return;
        };
        if role(last) == Some("user") {
            if !put(last, &wrap(&text), false) {
                self.to_system.push(text);
            }
        } else {
            self.held.push(text);
        }
    }
}

/// Whether `turn` is an object with `role` `"system"`.
fn is_system(turn: &Value) -> bool {
    role(turn) == Some("system")
}

/// `turn`'s role, when a string.
fn role(turn: &Value) -> Option<&str> {
    turn.get("role").and_then(Value::as_str)
}

/// `text` as a reminder note: itself when it already starts with one.
fn wrap(text: &str) -> String {
    if text.trim_start().starts_with("<system-reminder>") {
        text.to_owned()
    } else {
        format!("<system-reminder>\n{text}\n</system-reminder>")
    }
}

/// A text block.
fn block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// Puts the note `note` into the user turn `turn`: at its start when
/// `first`, else at its end; inside its first (or last) tool result when
/// it holds only those. `false` when its content is of another kind.
fn put(turn: &mut Value, note: &str, first: bool) -> bool {
    let Some(content) = turn.get_mut("content") else {
        return false;
    };
    let Some(blocks) = as_blocks(content) else {
        return false;
    };
    let only_results = !blocks.is_empty()
        && blocks
            .iter()
            .all(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"));
    if only_results {
        let result = if first {
            blocks.first_mut()
        } else {
            blocks.last_mut()
        };
        return result.is_some_and(|result| into_result(result, note));
    }
    if first {
        blocks.insert(0, block(note));
    } else {
        blocks.push(block(note));
    }
    true
}

/// `content` as a list of blocks: a string becomes one text block (an
/// empty one an empty list); `None` for content of another kind.
fn as_blocks(content: &mut Value) -> Option<&mut Vec<Value>> {
    if let Value::String(text) = content {
        let text = std::mem::take(text);
        *content = Value::Array(if text.is_empty() {
            Vec::new()
        } else {
            vec![block(&text)]
        });
    }
    content.as_array_mut()
}

/// Puts `note` first inside the tool result `result`'s content, its own
/// content kept after it; `false` when that content is of another kind.
fn into_result(result: &mut Value, note: &str) -> bool {
    let Some(result) = result.as_object_mut() else {
        return false;
    };
    let content = result
        .entry("content")
        .or_insert_with(|| Value::Array(Vec::new()));
    if content.is_null() {
        *content = Value::Array(Vec::new());
    }
    match as_blocks(content) {
        Some(blocks) => {
            blocks.insert(0, block(note));
            true
        }
        None => false,
    }
}

/// Whether `text` is Claude Code's output-style reminder for a style whose
/// heading line a kept text holds, and a kept text already holds it.
fn repeated_reminder(text: &str, kept: &[String]) -> bool {
    let text = text.trim();
    let Some(style) = text.strip_suffix(STYLE_REMINDER) else {
        return false;
    };
    if style.is_empty() || style.contains('\n') {
        return false;
    }
    let heading = format!("# Output Style: {style}");
    kept.iter()
        .any(|kept| kept.lines().any(|line| line.trim_end() == heading))
        && kept
            .iter()
            .any(|kept| kept.split("\n\n").any(|part| part.trim() == text))
}

/// A system turn's text (S-5.7): a string as it is, nothing for a missing
/// or `null` content; a list's text blocks and its other items written
/// out, empty parts left out, joined by blank lines; any other value
/// written out.
fn text_of(content: Option<&Value>) -> String {
    match content {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .filter(|item| !item.is_null())
            .map(|item| match item {
                Value::String(text) => text.clone(),
                Value::Object(object)
                    if object.get("type").and_then(Value::as_str) == Some("text")
                        && object.get("text").is_some_and(Value::is_string) =>
                {
                    object
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                }
                other => written(other),
            })
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        Some(other) => written(other),
    }
}

/// `value` written out in the style S-5.7 gives (Python's): single quotes,
/// `True`, `False` and `None`.
fn written(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => quoted(text),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(written).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(object) => {
            let pairs: Vec<String> = object
                .iter()
                .map(|(key, value)| format!("{}: {}", quoted(key), written(value)))
                .collect();
            format!("{{{}}}", pairs.join(", "))
        }
    }
}

/// `text` quoted as Python quotes a string: in single quotes, or double
/// ones when it holds a single quote and no double one.
fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for character in text.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if other == quote => {
                out.push('\\');
                out.push(other);
            }
            other if other.is_control() => {
                let _ = write!(out, "\\x{:02x}", u32::from(other));
            }
            other => out.push(other),
        }
    }
    out.push(quote);
    out
}

/// Adds `texts` (only those holding something besides spaces) to
/// `request`'s `system`, which keeps its place (S-5.7).
fn add_to_system(request: &mut Map<String, Value>, texts: Vec<String>) {
    let texts: Vec<String> = texts
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .collect();
    if texts.is_empty() {
        return;
    }
    let fresh = |mut texts: Vec<String>| match texts.len() {
        1 => Value::String(texts.remove(0)),
        _ => Value::Array(texts.into_iter().map(|text| block(&text)).collect()),
    };
    match request.get_mut("system") {
        None => {
            request.insert("system".to_owned(), fresh(texts));
        }
        Some(slot @ Value::Null) => *slot = fresh(texts),
        Some(Value::String(system)) => {
            for text in texts {
                system.push_str("\n\n");
                system.push_str(&text);
            }
        }
        Some(Value::Array(blocks)) => blocks.extend(texts.into_iter().map(|text| block(&text))),
        Some(_) => {}
    }
}

#[cfg(test)]
#[path = "messages-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "messages-checks-tests.rs"]
mod checks_tests;

#[cfg(test)]
#[path = "messages-errors-tests.rs"]
mod errors_tests;

#[cfg(test)]
#[path = "messages-swap-tests.rs"]
mod swap_tests;

#[cfg(test)]
#[path = "messages-system-tests.rs"]
mod system_tests;
