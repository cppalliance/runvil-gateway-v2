//! Anthropic's and Gemini's replies translated on their way to the caller
//! (S-16.16, S-16.17, S-16.19 to S-16.21), each through its [`Provider`].
//!
//! Which translation runs follows the reply's `Content-Type` (decision
//! 463): an event stream is translated as it arrives, through the shared
//! relay ([`Fetched::Translated`]); anything else is read whole, at most
//! 16 MiB, within the first-word and stall limits (decision 462), and
//! translated before anything is sent ([`Fetched::Whole`]). A body that
//! breaks off is 502 `upstream_transport`; one that is not JSON, or is
//! larger than 16 MiB, is 502 `upstream_protocol`. A body whose first bytes
//! are late is 504 `first_token_timeout` (S-8.5); one that stalls is 504
//! `stream_stall_timeout` (S-8.6; proposed, the spec names no status for a
//! translated reply that stalls before anything is sent).

use axum::body::Bytes;
use axum::http::StatusCode;
use serde_json::Value;
use std::fmt;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;
use tokio::time::Instant;

use crate::chat::limits::Clock;
use crate::chat::limits::Expired;
use crate::chat::limits::sleep_until;
use crate::chat::online::anthropic;
use crate::chat::online::failed;
use crate::chat::online::gemini;
use crate::chat::stream::Translation;
use crate::chat::upstream::Fetched;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
/// The most of a plain reply read for translation (decision 462).
const WHOLE_LIMIT: usize = 16 * 1024 * 1024;

/// One provider's translation: its plain reply, and its stream's
/// translator.
pub(super) trait Provider: Send + fmt::Debug + 'static {
    /// A stream for the public model `model`, started at `created`;
    /// `usage` when the chat asked for the usage chunk.
    fn start(model: &str, created: u64, usage: bool) -> Self;
    /// The plain reply `answer` as a chat completion.
    fn reply(answer: &Value, model: &str, created: u64) -> Value;
    /// What one of the stream's events sends.
    fn event(&mut self, event: &Event) -> Vec<String>;
    /// The stream ended: what is left to send.
    fn end(&mut self) -> Vec<String>;
    /// Whether the stream is over.
    fn finished(&self) -> bool;
}

impl Provider for anthropic::Translator {
    fn start(model: &str, created: u64, usage: bool) -> Self {
        Self::new(model, created, usage)
    }
    fn reply(answer: &Value, model: &str, created: u64) -> Value {
        anthropic::reply(answer, model, created)
    }
    fn event(&mut self, event: &Event) -> Vec<String> {
        Self::event(self, event)
    }
    fn end(&mut self) -> Vec<String> {
        Self::end(self)
    }
    fn finished(&self) -> bool {
        Self::finished(self)
    }
}

impl Provider for gemini::Translator {
    fn start(model: &str, created: u64, usage: bool) -> Self {
        Self::new(model, created, usage)
    }
    fn reply(answer: &Value, model: &str, created: u64) -> Value {
        gemini::reply(answer, model, created)
    }
    fn event(&mut self, event: &Event) -> Vec<String> {
        Self::event(self, event)
    }
    fn end(&mut self) -> Vec<String> {
        Self::end(self)
    }
    fn finished(&self) -> bool {
        Self::finished(self)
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
            translation: Box::new(ProviderStream {
                reader: Reader::default(),
                translator: P::start(&name, created, usage),
            }),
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

/// A provider's event stream, read (S-16.23) and translated (S-16.17,
/// S-16.20).
#[derive(Debug)]
struct ProviderStream<P> {
    reader: Reader,
    translator: P,
}

impl<P: Provider> Translation for ProviderStream<P> {
    fn push(&mut self, bytes: &[u8]) -> (bool, Vec<String>) {
        let events = self.reader.push(bytes);
        let mut sent = Vec::new();
        for event in &events {
            sent.extend(self.translator.event(event));
        }
        let spoke = events.iter().any(|event| event.data.is_some());
        (spoke, sent)
    }

    fn end(&mut self) -> Vec<String> {
        let mut sent = Vec::new();
        for event in self.reader.finish() {
            sent.extend(self.translator.event(&event));
        }
        sent.extend(self.translator.end());
        sent
    }

    fn finished(&self) -> bool {
        self.translator.finished()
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

/// The 502 `upstream_protocol` with `detail` (S-16.21).
fn unreadable(name: &str, detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_protocol",
        format!("could not read the reply from the provider for model {name}: {detail}"),
    )
}

/// Now, in Unix seconds.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

use serde_json::Map;
use serde_json::Number;

use crate::chat::whole;

use crate::settings::online::OnlineModel;
use crate::settings::online::Protocol;
/// The most answers `n` may ask for (S-5.2).
const MOST_ANSWERS: i64 = 128;

/// The content part types the Gateway knows (S-5.8).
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

/// The 404 for a model that does not exist (S-4.1).
pub(super) fn not_found(name: &str) -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorType::InvalidRequest,
        "model_not_found",
        format!("The model `{name}` does not exist."),
    )
}

/// Reads `request`'s `n` (S-5.2) and writes it back as a plain whole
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
/// on a connection of `protocol`, in order: the key (S-3.7), the route
/// (S-16.4) and the model's kind (S-16.5). The key comes first, so a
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
            "route_unsupported",
            format!(
                "`{path}` is not available for the online model `{}`",
                model.name
            ),
        ));
    }
    // Embeddings need an embedding model, rerank a classifier, every
    // other route a chat model.
    let wanted = match path.rsplit('/').next() {
        Some("embeddings") => "embedding",
        Some("rerank") => "classifier",
        _ => "chat",
    };
    kind(model, wanted)
}

/// The refusal of a model whose kind is not `wanted` (S-16.5).
fn kind(model: &OnlineModel, wanted: &str) -> Result<(), ApiError> {
    if model.kind == wanted {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "kind_mismatch",
        format!(
            "The model `{}` is a {} model; this route needs a {wanted} model.",
            model.name, model.kind
        ),
    ))
}

/// The number of answers `n` asks for, `None` when missing or `null`
/// (S-5.2), read as a whole number as S-5.6 says ([`whole`]).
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
        "unauthorized",
        "Online models need the Gateway's API key: send Authorization: Bearer <key>.",
    )
}

/// The refusal of the first content part, in message order, whose `type`
/// is a string the Gateway does not know (S-5.8): on an online chat and on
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
/// Gateway does not know (S-5.8).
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
        "unsupported_parameter",
        message.to_owned(),
    );
    match param {
        Some(param) => error.with_param(param),
        None => error,
    }
}

/// One event of a provider's stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Event {
    /// Its `event:` name, if any.
    pub(super) name: Option<String>,
    /// Its `data:` lines joined with `\n`, if any.
    pub(super) data: Option<String>,
}

/// Reads a provider's bytes into events.
#[derive(Debug, Default)]
pub(super) struct Reader {
    /// The last bytes of a character not yet whole (S-8.9).
    held: Vec<u8>,
    /// The line read so far.
    line: String,
    /// Whether the last character was `\r`, so a `\n` next ends the same
    /// line.
    after_cr: bool,
    /// The event read so far.
    event: Event,
}

impl Reader {
    /// Adds `bytes`; the events now whole.
    pub(super) fn push(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.held.extend_from_slice(bytes);
        let text = decode(&mut self.held);
        let mut events = Vec::new();
        for character in text.chars() {
            let after_cr = std::mem::replace(&mut self.after_cr, character == '\r');
            match character {
                '\n' if after_cr => {}
                '\r' | '\n' => events.extend(self.line_end()),
                other => self.line.push(other),
            }
        }
        events
    }

    /// The stream ended: the events still held.
    pub(super) fn finish(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        if !self.held.is_empty() {
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.held)).into_owned();
            events.extend(self.push(rest.as_bytes()));
        }
        if !self.line.is_empty() {
            events.extend(self.line_end());
        }
        events.extend(self.line_end());
        self.after_cr = false;
        events
    }

    /// The current line is whole: the event it ends, if any.
    fn line_end(&mut self) -> Option<Event> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            return (event.name.is_some() || event.data.is_some()).then_some(event);
        }
        let (field, value) = line.split_once(':')?;
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => {
                let name = value.trim();
                self.event.name = (!name.is_empty()).then(|| name.to_owned());
            }
            "data" => match &mut self.event.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.event.data = Some(value.to_owned()),
            },
            _ => {}
        }
        None
    }
}

/// The text of `bytes`, bad bytes as U+FFFD; the last bytes of a character
/// not yet whole stay in `bytes` (S-8.9).
fn decode(bytes: &mut Vec<u8>) -> String {
    let mut text = String::new();
    let mut rest: &[u8] = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(whole) => {
                text.push_str(whole);
                rest = &[];
                break;
            }
            Err(error) => {
                let (good, after) = rest.split_at(error.valid_up_to());
                text.push_str(&String::from_utf8_lossy(good));
                if let Some(bad) = error.error_len() {
                    text.push(char::REPLACEMENT_CHARACTER);
                    rest = after.get(bad..).unwrap_or_default();
                } else {
                    rest = after;
                    break;
                }
            }
        }
    }
    let kept = rest.len();
    bytes.drain(..bytes.len() - kept);
    text
}

/// `json` written out as an event: `data: <json>` and a blank line.
pub(super) fn written(json: &serde_json::Value) -> String {
    format!("data: {json}\n\n")
}

/// The end marker: `data: [DONE]` and a blank line.
pub(super) const DONE: &str = "data: [DONE]\n\n";

/// A provider's error inside a translated stream, written out in the
/// contract's shape (S-16.22): `message`, and the `type` and `code` of
/// S-16.21's rule for the HTTP status `status` the error counts as.
pub(super) fn error_event(message: &str, status: u16) -> String {
    let (kind, code) = match status {
        429 => ("rate_limit_error", "upstream_rate_limited"),
        401 | 403 => ("authentication_error", "upstream_client_error"),
        400..=499 => ("invalid_request_error", "upstream_client_error"),
        _ => ("server_error", "upstream_error"),
    };
    written(&serde_json::json!({"error": {
        "message": message,
        "type": kind,
        "code": code,
    }}))
}

use serde_json::json;

/// `chat`'s `field`, unless missing or `null`.
pub(super) fn given<'a>(chat: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    chat.get(field).filter(|value| !value.is_null())
}

/// Whether the chat asks for the usage chunk
/// (`stream_options.include_usage: true`, S-16.15, S-16.17, S-16.20).
pub(super) fn wants_usage(chat: &Map<String, Value>) -> bool {
    chat.get("stream_options")
        .and_then(|options| options.get("include_usage"))
        == Some(&Value::Bool(true))
}

/// A system or tool turn's text: the string, or the `text` of each text
/// part joined with a line break, other parts ignored.
pub(super) fn texts(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The OpenAI `usage` for a provider's input and output token counts, a
/// missing one being 0 (S-16.16, S-16.19).
pub(super) fn usage(input: Option<u64>, output: Option<u64>) -> Value {
    let (prompt, completion) = (input.unwrap_or(0), output.unwrap_or(0));
    json!({
        "prompt_tokens": prompt,
        "completion_tokens": completion,
        "total_tokens": prompt.saturating_add(completion),
    })
}

/// One chunk of the stream `id`, made at `created` for the public model
/// `model`, with `delta` and `finish`, written out (S-16.17, S-16.20).
pub(super) fn chunk(
    id: &str,
    created: u64,
    model: &str,
    delta: &Value,
    finish: Option<&str>,
) -> String {
    written(&json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
    }))
}

/// The usage chunk of the stream `id`: no choices, and `usage`.
pub(super) fn usage_chunk(id: &str, created: u64, model: &str, usage: &Value) -> String {
    written(&json!({
        "id": id,
        "object": "chat.completion.chunk",
        "created": created,
        "model": model,
        "choices": [],
        "usage": usage,
    }))
}

/// A provider's `error` object inside a stream as one event in the
/// contract's shape (S-16.22): its message (default `provider error`), and
/// the type and code for its numeric `code`, else for its name: Anthropic's
/// `type`, or Google's `status` (question 3's recommendation).
pub(super) fn stream_error(error: Option<&Value>) -> String {
    let field = |name: &str| error.and_then(|e| e.get(name));
    let message = field("message")
        .and_then(Value::as_str)
        .unwrap_or("provider error");
    let status = match field("code").and_then(Value::as_u64) {
        Some(code) => u16::try_from(code).unwrap_or(500),
        None => match field("type")
            .or_else(|| field("status"))
            .and_then(Value::as_str)
        {
            Some("rate_limit_error" | "RESOURCE_EXHAUSTED") => 429,
            Some("authentication_error" | "UNAUTHENTICATED") => 401,
            Some("permission_error" | "PERMISSION_DENIED") => 403,
            Some(
                "invalid_request_error"
                | "not_found_error"
                | "request_too_large"
                | "INVALID_ARGUMENT"
                | "NOT_FOUND"
                | "FAILED_PRECONDITION"
                | "OUT_OF_RANGE",
            ) => 400,
            _ => 500,
        },
    };
    error_event(message, status)
}

#[cfg(test)]
#[path = "translate-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "translate-events-tests.rs"]
mod events_tests;
