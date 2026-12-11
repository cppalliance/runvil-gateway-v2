//! An OpenAI-style chat translated to Google's Gemini format and back
//! (S-16.18 to S-16.20, S-16.22): the request ([`request`], [`address`]),
//! the plain reply (`reply`) and the stream (`stream`).
//!
//! The request (S-16.18): `system` and `developer` turns are joined into
//! `systemInstruction`; assistant turns become `model` entries with their
//! text and their tool calls as `functionCall` parts; `tool` turns become
//! `functionResponse` parts in a user entry, named by the earlier call;
//! other turns are user entries. Text and `data:` pictures become parts,
//! other parts are dropped, and an empty text is left out (question 2's
//! recommendation). Entries left without parts are skipped, and
//! neighbours of the same role are merged. `temperature`, `top_p`, the
//! reply length and `stop` go into `generationConfig`; `tools` and
//! `tool_choice` are carried over in Gemini's terms with the schema
//! cleaned; every other field (`model` and `stream` included) is left out.

use crate::chat::online::translate::given;
use crate::chat::online::translate::texts;
use reqwest::Url;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::collections::HashMap;
use std::fmt::Write as _;
/// The schema keys Gemini refuses, removed at every depth (S-16.18).
const REFUSED_KEYS: [&str; 5] = ["$schema", "additionalProperties", "$id", "$defs", "strict"];

/// The address for the model `upstream` at `base_url` (S-16.18), streamed
/// when `stream`. What an address can't carry in its path is
/// percent-encoded, `/` kept, so the name never changes the query
/// (decision G1). `None` when the name would lead outside
/// `<base_url>/models/`: a dot segment, its dots plain or written `%2e`
/// and its separator `/`, `\` or `%5c` (the conductor's ruling), or an
/// address whose path, once read, leaves it.
pub(super) fn address(base_url: &str, upstream: &str, stream: bool) -> Option<String> {
    let read = upstream
        .to_ascii_lowercase()
        .replace("%2e", ".")
        .replace("%5c", "/")
        .replace('\\', "/");
    if read
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return None;
    }
    let mut name = String::new();
    for byte in upstream.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "%{byte:02X}");
        }
    }
    let method = if stream {
        "streamGenerateContent?alt=sse"
    } else {
        "generateContent"
    };
    let address = format!("{base_url}/models/{name}:{method}");
    let base = Url::parse(base_url).ok()?;
    let place = format!("{}/models/", base.path().trim_end_matches('/'));
    let path = Url::parse(&address).ok()?.path().to_owned();
    path.starts_with(&place).then_some(address)
}

/// The request's body for Gemini (S-16.18).
pub(super) fn request(chat: &Map<String, Value>) -> Map<String, Value> {
    let (system, contents) = contents(chat.get("messages"));
    let mut body = Map::new();
    if let Some(system) = system {
        body.insert(
            "systemInstruction".to_owned(),
            json!({"parts": [{"text": system}]}),
        );
    }
    body.insert("contents".to_owned(), Value::Array(contents));
    let mut config = Map::new();
    for (field, name) in [("temperature", "temperature"), ("top_p", "topP")] {
        if let Some(value) = given(chat, field) {
            config.insert(name.to_owned(), value.clone());
        }
    }
    if let Some(length) = given(chat, "max_completion_tokens").or_else(|| given(chat, "max_tokens"))
    {
        config.insert("maxOutputTokens".to_owned(), length.clone());
    }
    match chat.get("stop") {
        Some(Value::String(stop)) => {
            config.insert("stopSequences".to_owned(), json!([stop]));
        }
        Some(Value::Array(stops)) => {
            config.insert("stopSequences".to_owned(), Value::Array(stops.clone()));
        }
        _ => {}
    }
    if !config.is_empty() {
        body.insert("generationConfig".to_owned(), Value::Object(config));
    }
    let declarations: Vec<Value> = chat
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(declaration)
        .collect();
    // With no function tools, neither `tools` nor `toolConfig` is sent
    // (the conductor's ruling).
    if declarations.is_empty() {
        return body;
    }
    body.insert(
        "tools".to_owned(),
        json!([{"functionDeclarations": declarations}]),
    );
    if let Some(mode) = chat.get("tool_choice").and_then(tool_config) {
        body.insert(
            "toolConfig".to_owned(),
            json!({"functionCallingConfig": mode}),
        );
    }
    body
}

/// The system text and the contents, skipped and merged (S-16.18).
fn contents(turns: Option<&Value>) -> (Option<String>, Vec<Value>) {
    let mut system: Vec<String> = Vec::new();
    let mut out: Vec<(&'static str, Vec<Value>)> = Vec::new();
    // Each tool call's name, by its id, for the tool turns after it.
    let mut names: HashMap<&str, &Value> = HashMap::new();
    for turn in turns.and_then(Value::as_array).into_iter().flatten() {
        let content = turn.get("content");
        let (role, parts) = match turn.get("role").and_then(Value::as_str) {
            Some("system" | "developer") => {
                system.push(texts(content));
                continue;
            }
            Some("assistant") => ("model", assistant(turn, &mut names)),
            Some("tool") => {
                let id = turn.get("tool_call_id").and_then(Value::as_str);
                let name = id.and_then(|id| names.get(id).copied());
                let response = json!({
                    "name": name.cloned().unwrap_or_else(|| json!("")),
                    "response": {"content": texts(content)},
                });
                ("user", vec![json!({"functionResponse": response})])
            }
            _ => ("user", parts(content)),
        };
        if parts.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some((last, held)) if *last == role => held.extend(parts),
            _ => out.push((role, parts)),
        }
    }
    let contents = out
        .into_iter()
        .map(|(role, parts)| json!({"role": role, "parts": parts}))
        .collect();
    ((!system.is_empty()).then(|| system.join("\n\n")), contents)
}

/// A content's parts: a string as one text part (an empty one left out),
/// list parts as [`part`] says.
fn parts(content: Option<&Value>) -> Vec<Value> {
    match content {
        Some(Value::String(text)) if !text.is_empty() => vec![json!({"text": text})],
        Some(Value::Array(parts)) => parts.iter().filter_map(part).collect(),
        _ => Vec::new(),
    }
}

/// An assistant turn's parts: its content, then each tool call as
/// `functionCall`, its name kept in `names` by its id.
fn assistant<'a>(turn: &'a Value, names: &mut HashMap<&'a str, &'a Value>) -> Vec<Value> {
    let mut out = parts(turn.get("content"));
    for call in turn
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let function = call.get("function");
        let field = |name: &str| function.and_then(|f| f.get(name));
        let name = field("name").unwrap_or(&Value::Null);
        if let Some(id) = call.get("id").and_then(Value::as_str) {
            names.insert(id, name);
        }
        let args = field("arguments")
            .and_then(Value::as_str)
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or_else(|| json!({}));
        out.push(json!({"functionCall": {"name": name, "args": args}}));
    }
    out
}

/// A content part in Gemini's terms: text, and pictures given as
/// `data:<type>;base64,<data>` in `image_url.url`; other parts dropped.
fn part(part: &Value) -> Option<Value> {
    match part.get("type").and_then(Value::as_str)? {
        "text" => Some(json!({"text": part.get("text").cloned()?})),
        "image_url" => {
            let url = part.get("image_url")?.get("url")?.as_str()?;
            let (mime_type, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
            Some(json!({"inline_data": {"mime_type": mime_type, "data": data}}))
        }
        _ => None,
    }
}

/// A `function` tool as a function declaration; `None` for other kinds.
fn declaration(tool: &Value) -> Option<Value> {
    if tool.get("type").and_then(Value::as_str) != Some("function") {
        return None;
    }
    let function = tool.get("function");
    let field = |name: &str| function.and_then(|f| f.get(name));
    let mut out = json!({
        "name": field("name").cloned().unwrap_or(Value::Null),
        "description": field("description").and_then(Value::as_str).unwrap_or_default(),
    });
    if let Some(parameters) = field("parameters").filter(|p| p.is_object()) {
        out["parameters"] = cleaned(parameters);
    }
    Some(out)
}

/// `schema` without the keys Gemini refuses, at every depth and inside
/// lists (S-16.18).
fn cleaned(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !REFUSED_KEYS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), cleaned(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(cleaned).collect()),
        other => other.clone(),
    }
}

/// `tool_choice` as `functionCallingConfig`; `None` for `"auto"` and any
/// other value.
fn tool_config(choice: &Value) -> Option<Value> {
    match choice {
        Value::String(choice) => match choice.as_str() {
            "none" => Some(json!({"mode": "NONE"})),
            "required" => Some(json!({"mode": "ANY"})),
            _ => None,
        },
        Value::Object(choice) if choice.get("type") == Some(&json!("function")) => {
            let name = choice.get("function")?.get("name")?;
            Some(json!({"mode": "ANY", "allowedFunctionNames": [name]}))
        }
        _ => None,
    }
}

use crate::chat::online::translate::usage;
/// One reply's or event's parts, read (S-16.19).
#[derive(Debug, Default)]
pub(in crate::chat::online) struct Parts {
    /// The text parts without `thought: true`, joined.
    pub(in crate::chat::online) text: String,
    /// The text parts with `thought: true`, joined.
    pub(in crate::chat::online) thought: String,
    /// Each `functionCall`'s name and its args as compact JSON text.
    pub(in crate::chat::online) calls: Vec<(Value, String)>,
}

/// `answer`'s first candidate's parts, read.
pub(in crate::chat::online) fn reply_parts(answer: &Value) -> Parts {
    let mut out = Parts::default();
    for part in candidate(answer)
        .and_then(|c| c.get("content"))
        .and_then(|content| content.get("parts"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(call) = part.get("functionCall") {
            let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
            let name = call.get("name").cloned().unwrap_or(Value::Null);
            out.calls.push((name, args.to_string()));
        } else if let Some(text) = part.get("text").and_then(Value::as_str) {
            if part.get("thought") == Some(&Value::Bool(true)) {
                out.thought.push_str(text);
            } else {
                out.text.push_str(text);
            }
        }
    }
    out
}

/// `answer`'s first candidate.
pub(in crate::chat::online) fn candidate(answer: &Value) -> Option<&Value> {
    answer.get("candidates")?.get(0)
}

/// The tool call `call_<index>` for `name` with `arguments`.
pub(in crate::chat::online) fn tool_call(index: usize, name: &Value, arguments: &str) -> Value {
    json!({
        "id": format!("call_{index}"),
        "type": "function",
        "function": {"name": name, "arguments": arguments},
    })
}

/// The OpenAI `usage` for `usageMetadata`, a missing count being 0.
pub(in crate::chat::online) fn usage_of(metadata: Option<&Value>) -> Value {
    let count = |name: &str| metadata.and_then(|m| m.get(name)).and_then(Value::as_u64);
    usage(count("promptTokenCount"), count("candidatesTokenCount"))
}

/// The chunks' and completion's id for a reply started at `created`.
pub(in crate::chat::online) fn id(created: u64) -> String {
    format!("chatcmpl-gemini-{created}")
}

/// Gemini's reply `answer` as a chat completion for the public model
/// `model`, made at `created` (Unix seconds).
pub(in crate::chat::online) fn reply(answer: &Value, model: &str, created: u64) -> Value {
    let Parts {
        text,
        thought,
        calls,
    } = reply_parts(answer);
    let mut message = Map::new();
    message.insert("role".to_owned(), json!("assistant"));
    let content = if text.is_empty() && !calls.is_empty() {
        Value::Null
    } else {
        Value::String(text)
    };
    message.insert("content".to_owned(), content);
    if !thought.is_empty() {
        message.insert("reasoning_content".to_owned(), Value::String(thought));
    }
    let finish = if calls.is_empty() {
        let reason = candidate(answer).and_then(|c| c.get("finishReason"));
        finish_reason(reason.and_then(Value::as_str))
    } else {
        let calls = calls.into_iter().enumerate();
        let calls = calls.map(|(index, (name, arguments))| tool_call(index, &name, &arguments));
        message.insert("tool_calls".to_owned(), calls.collect());
        "tool_calls"
    };
    json!({
        "id": id(created),
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{"index": 0, "message": message, "finish_reason": finish}],
        "usage": usage_of(answer.get("usageMetadata")),
    })
}

/// The `finish_reason` for Gemini's `finishReason` (S-16.19).
pub(in crate::chat::online) fn finish_reason(reason: Option<&str>) -> &'static str {
    match reason {
        Some("MAX_TOKENS") => "length",
        Some("SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII") => {
            "content_filter"
        }
        _ => "stop",
    }
}

use crate::chat::online::translate::DONE;
use crate::chat::online::translate::Event;
use crate::chat::online::translate::chunk;
use crate::chat::online::translate::stream_error;
use crate::chat::online::translate::usage_chunk;

/// Translates one Gemini stream.
#[derive(Debug)]
pub(in crate::chat::online) struct Translator {
    /// The chunks' `id`.
    id: String,
    /// The chunks' `created`.
    created: u64,
    /// The public model's name.
    model: String,
    /// Whether the usage chunk is sent.
    usage: bool,
    /// Whether the first event's role was sent.
    started: bool,
    /// The latest `usageMetadata`.
    metadata: Option<Value>,
    /// The `finish_reason` kept from `finishReason`.
    finish: Option<&'static str>,
    /// The number of tool calls sent so far, the next one's index.
    calls: usize,
    /// Whether the stream is over.
    finished: bool,
}

impl Translator {
    /// A stream for the public model `model`, started at `created` (Unix
    /// seconds); `usage` when the chat asked for the usage chunk.
    pub(in crate::chat::online) fn new(model: &str, created: u64, usage: bool) -> Self {
        Self {
            id: id(created),
            created,
            model: model.to_owned(),
            usage,
            started: false,
            metadata: None,
            finish: None,
            calls: 0,
            finished: false,
        }
    }

    /// What `event` sends, each an event written out.
    pub(in crate::chat::online) fn event(&mut self, event: &Event) -> Vec<String> {
        let data = event
            .data
            .as_deref()
            .and_then(|data| serde_json::from_str::<Value>(data).ok());
        let Some(data) = data.filter(|_| !self.finished) else {
            return Vec::new();
        };
        if let Some(error) = data.get("error").filter(|e| e.is_object()) {
            self.finished = true;
            return vec![stream_error(Some(error))];
        }
        let mut out = Vec::new();
        if !std::mem::replace(&mut self.started, true) {
            out.push(self.chunk(&json!({"role": "assistant", "content": ""}), None));
        }
        let read = reply_parts(&data);
        if !read.thought.is_empty() {
            out.push(self.chunk(&json!({"reasoning_content": read.thought}), None));
        }
        if !read.text.is_empty() {
            out.push(self.chunk(&json!({"content": read.text}), None));
        }
        for (name, arguments) in read.calls {
            let mut call = tool_call(self.calls, &name, &arguments);
            call["index"] = json!(self.calls);
            self.calls = self.calls.saturating_add(1);
            out.push(self.chunk(&json!({"tool_calls": [call]}), None));
        }
        let reason = candidate(&data).and_then(|c| c.get("finishReason"));
        if let Some(reason) = reason.and_then(Value::as_str) {
            self.finish = Some(finish_reason(Some(reason)));
        }
        if let Some(metadata) = data.get("usageMetadata") {
            self.metadata = Some(metadata.clone());
        }
        out
    }

    /// The provider's stream ended: the ending, unless already sent.
    pub(in crate::chat::online) fn end(&mut self) -> Vec<String> {
        if std::mem::replace(&mut self.finished, true) {
            return Vec::new();
        }
        let finish = if self.calls > 0 {
            "tool_calls"
        } else {
            self.finish.unwrap_or("stop")
        };
        let mut out = vec![self.chunk(&json!({}), Some(finish))];
        if self.usage
            && let Some(metadata) = &self.metadata
        {
            let usage = usage_of(Some(metadata));
            out.push(usage_chunk(&self.id, self.created, &self.model, &usage));
        }
        out.push(DONE.to_owned());
        out
    }

    /// Whether the stream is over (ended, or ended by an error), so nothing
    /// more from the provider is read.
    pub(in crate::chat::online) fn finished(&self) -> bool {
        self.finished
    }

    /// One chunk with `delta` and `finish`, written out.
    fn chunk(&self, delta: &Value, finish: Option<&str>) -> String {
        chunk(&self.id, self.created, &self.model, delta, finish)
    }
}

#[cfg(test)]
#[path = "gemini-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gemini-fields-tests.rs"]
mod fields_tests;

#[cfg(test)]
#[path = "gemini-reply-tests.rs"]
mod reply_tests;

#[cfg(test)]
#[path = "gemini-stream-tests.rs"]
mod stream_tests;
