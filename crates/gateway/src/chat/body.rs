//! The body a local model's server gets for a chat (S-5.13): built new from
//! a fixed list of fields; every other field of the request is left out
//! without an error. Inside each field passed on, keys keep the caller's
//! order (S-5.16).
//!
//! `messages` are tidied (S-5.21), `tools` and `response_format` made safe
//! (S-5.17 to S-5.19), `max_tokens` and `seed` filled as S-5.14 and S-5.15
//! say, and `continue_final_message` sent only as S-5.22 says. Not built
//! yet: `tool_choice` (section 7) and section 6's sampling fields (several
//! answers are `super::several`). With
//! `tools`, `parallel_tool_calls` is the caller's `true` or `false`, else
//! the model entry's own `parallel_tool_calls` when it sets one, else
//! `true` (D-116, D-141).

use crate::chat::checks;
use crate::chat::thinking;
use crate::llama::template_check::Template;
use crate::llama::words::Words;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The fields passed as sent when present and not `null` (S-5.13).
const AS_SENT: [&str; 8] = [
    "stream",
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "presence_penalty",
    "frequency_penalty",
    "tool_choice",
];

/// The body for `request` to the model server started as `model`, whose
/// chat template is `template` (S-5.13, S-6.15) and whose entry's own
/// `parallel_tool_calls` is `own_parallel` (`None` when it sets none) and
/// that runs with `context` tokens of context (`None` when not known).
pub(crate) fn build(
    request: &Map<String, Value>,
    (model, own_parallel, context): (&str, Option<bool>, Option<u32>),
    template: Option<&Template>,
    words: &Words,
) -> Map<String, Value> {
    let given = |key: &str| request.get(key).filter(|value| !value.is_null());
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(model.to_owned()));
    for key in AS_SENT {
        if let Some(value) = given(key) {
            body.insert(key.to_owned(), value.clone());
        }
    }
    if let Some(Value::Array(messages)) = given("messages") {
        let tidied = self::tidy(messages, !checks::tool_or_format(request));
        body.insert(
            "messages".to_owned(),
            Value::Array(self::messages(&tidied, words)),
        );
    }
    if let Some(tools) = given("tools") {
        let (tools, choice) = self::word_tools(tools, given("tool_choice"), words);
        body.insert("tools".to_owned(), safe_tools(&tools));
        if let Some(choice) = choice {
            body.insert("tool_choice".to_owned(), choice);
        }
    }
    if let Some(format) = reply_format(request, &body) {
        body.insert("response_format".to_owned(), format);
    }
    let length = given("max_completion_tokens")
        .or_else(|| given("max_tokens"))
        .cloned()
        .unwrap_or_else(|| Value::from(context.map_or(DEFAULT_LENGTH, u64::from)));
    body.insert("max_tokens".to_owned(), length);
    if let Some(seed) = given("seed") {
        body.insert("seed".to_owned(), seed.clone());
        if fixed_seed(seed) {
            body.insert("cache_prompt".to_owned(), Value::Bool(false));
        }
    }
    if self::prefill(request) {
        body.insert("continue_final_message".to_owned(), Value::Bool(true));
        body.insert("add_generation_prompt".to_owned(), Value::Bool(false));
    }
    if request.get("stream") == Some(&Value::Bool(true))
        && let Some(options) = given("stream_options")
    {
        body.insert("stream_options".to_owned(), options.clone());
    }
    // Several tool calls in one reply unless the caller, else the model's
    // entry, says otherwise (the owner's decision, DECISIONS.md D-116;
    // the entry's key, D-141), only when `tools` are sent.
    if body.contains_key("tools") {
        let parallel = match request.get("parallel_tool_calls") {
            Some(Value::Bool(parallel)) => *parallel,
            _ => own_parallel.unwrap_or(true),
        };
        body.insert("parallel_tool_calls".to_owned(), Value::Bool(parallel));
    }
    if let Some(stop) = given("stop").and_then(stop) {
        body.insert("stop".to_owned(), stop);
    }
    if let Some(penalty) = given("repetition_penalty").or_else(|| given("repeat_penalty")) {
        body.insert("repeat_penalty".to_owned(), penalty.clone());
    }
    if let Some(bias) = given("logit_bias").filter(|bias| !is_empty(bias)) {
        body.insert("logit_bias".to_owned(), bias.clone());
    }
    if let Some(kwargs) = thinking::kwargs(request, template) {
        body.insert("chat_template_kwargs".to_owned(), kwargs);
    }
    body
}

/// The reply length when neither the request nor the model's context says
/// (S-5.14).
const DEFAULT_LENGTH: u64 = 32_768;

/// `tools` with each function's `parameters` (when an object) made safe
/// (S-5.17) and its nested optional keys accepting any order (S-5.18), on a
/// copy; the rest as sent.
fn safe_tools(tools: &Value) -> Value {
    let mut tools = tools.clone();
    if let Value::Array(list) = &mut tools {
        for tool in list {
            if let Some(parameters @ Value::Object(_)) = tool
                .get_mut("function")
                .and_then(|function| function.get_mut("parameters"))
            {
                self::safe(parameters);
                self::any_order(parameters);
            }
        }
    }
    tools
}

/// Whether `seed`, as a 32-bit number, is not "random" (4294967295, so -1
/// too): then the prompt cache must stay off (S-5.15).
fn fixed_seed(seed: &Value) -> bool {
    whole(seed).is_some_and(|whole| whole.rem_euclid(1 << 32) != 4_294_967_295)
}

/// The whole number `seed` holds, when it is one.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a whole float seed is far inside i128, and a huge one saturates"
)]
pub(super) fn whole(seed: &Value) -> Option<i128> {
    let Value::Number(number) = seed else {
        return None;
    };
    number
        .as_i64()
        .map(i128::from)
        .or_else(|| number.as_u64().map(i128::from))
        .or_else(|| {
            number
                .as_f64()
                .filter(|float| float.is_finite())
                .map(|float| float as i128)
        })
}

/// The `response_format` to send (S-5.19), or none: left out when callable
/// tools are in `body` and `tool_choice` is not `"none"` (unless it is
/// `{"type": "text"}`); a `json_schema` one without `json_schema` gets its
/// `schema` put under it; its schemas are made safe (S-5.17).
fn reply_format(request: &Map<String, Value>, body: &Map<String, Value>) -> Option<Value> {
    let format = request
        .get("response_format")
        .filter(|value| !value.is_null())?;
    let callable = matches!(body.get("tools"), Some(Value::Array(tools)) if !tools.is_empty())
        && request.get("tool_choice") != Some(&Value::String("none".to_owned()));
    if callable && *format != json!({"type": "text"}) {
        tracing::info!("Ignoring response_format: callable tools cannot run under a schema");
        return None;
    }
    let Value::Object(object) = format else {
        return Some(format.clone());
    };
    let mut object = object.clone();
    if let Some(schema) = object.get_mut("schema") {
        self::safe(schema);
    }
    if let Some(schema) = object
        .get_mut("json_schema")
        .and_then(|inner| inner.get_mut("schema"))
    {
        self::safe(schema);
    }
    let moves = object.get("type") == Some(&json!("json_schema"))
        && object.get("json_schema").is_none_or(Value::is_null)
        && object.contains_key("schema");
    if !moves {
        return Some(Value::Object(object));
    }
    let mut rebuilt = Map::new();
    for (key, value) in object {
        match key.as_str() {
            "schema" => {
                rebuilt.insert("json_schema".to_owned(), json!({"schema": value}));
            }
            "json_schema" => {}
            _ => {
                rebuilt.insert(key, value);
            }
        }
    }
    Some(Value::Object(rebuilt))
}

/// `stop` as sent: a string becomes a one-item list; a list keeps only its
/// non-empty strings; nothing left, or another kind of value, sends none.
fn stop(value: &Value) -> Option<Value> {
    let kept: Vec<Value> = match value {
        Value::String(text) => vec![Value::String(text.clone())],
        Value::Array(items) => items
            .iter()
            .filter(|item| item.as_str().is_some_and(|text| !text.is_empty()))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    (!kept.is_empty()).then_some(Value::Array(kept))
}

/// Whether `value` is an empty object or list.
fn is_empty(value: &Value) -> bool {
    match value {
        Value::Object(object) => object.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

use self as history;
use self as schema;
use self as words;
use crate::chat::responses as route;
/// The fields of Anthropic's Messages format.
const ANTHROPIC_FIELDS: [&str; 15] = [
    "model",
    "messages",
    "max_tokens",
    "system",
    "metadata",
    "stop_sequences",
    "stream",
    "temperature",
    "top_p",
    "top_k",
    "tools",
    "tool_choice",
    "thinking",
    "service_tier",
    "output_config",
];

/// The fields of OpenAI's Responses format.
const RESPONSES_FIELDS: [&str; 22] = [
    "model",
    "input",
    "instructions",
    "max_output_tokens",
    "max_tool_calls",
    "stream",
    "stream_options",
    "temperature",
    "top_p",
    "tools",
    "tool_choice",
    "parallel_tool_calls",
    "reasoning",
    "text",
    "metadata",
    "store",
    "include",
    "truncation",
    "user",
    "service_tier",
    "prompt_cache_key",
    "safety_identifier",
];

/// Whether a request for the model server's `path` is cleaned up here.
pub(crate) fn is_cleaned(path: &str) -> bool {
    path == crate::chat::messages::PATH
        || path == crate::chat::messages::COUNT_PATH
        || path == route::PATH
}

/// The body for `request` to the model server's `path`, started as
/// `started_as`, when `path` is cleaned up here.
pub(crate) fn cleaned(
    path: &str,
    request: &Map<String, Value>,
    started_as: &str,
    words: &Words,
) -> Option<Map<String, Value>> {
    if path == crate::chat::messages::PATH || path == crate::chat::messages::COUNT_PATH {
        Some(anthropic(request, started_as, words))
    } else if path == route::PATH {
        Some(responses(request, started_as, words))
    } else {
        None
    }
}

/// An Anthropic Messages (or count) request cleaned up.
pub(crate) fn anthropic(
    request: &Map<String, Value>,
    started_as: &str,
    words: &Words,
) -> Map<String, Value> {
    let mut body = kept(request, &ANTHROPIC_FIELDS, started_as);
    replace(&mut body, "system", |system| {
        words::content(system, &words.full)
    });
    replace(&mut body, "messages", |messages| {
        let Value::Array(turns) = messages else {
            return messages.clone();
        };
        let merge = !tools_offered(request) && !has_type(turns, &["tool_use", "tool_result"]);
        let mut tidied = words::messages(&history::tidy_items(turns, merge, "text"), words);
        for turn in &mut tidied {
            blocks(turn, words);
        }
        Value::Array(tidied)
    });
    tools(&mut body, words, "input_schema", json!({"type": "auto"}));
    body
}

/// A Responses request cleaned up.
pub(crate) fn responses(
    request: &Map<String, Value>,
    started_as: &str,
    words: &Words,
) -> Map<String, Value> {
    let mut body = kept(request, &RESPONSES_FIELDS, started_as);
    replace(&mut body, "instructions", |text| {
        words::content(text, &words.full)
    });
    replace(&mut body, "input", |input| {
        let Value::Array(items) = input else {
            return words::content(input, &words.full);
        };
        let format = request.get("text").and_then(|text| text.get("format"));
        let json_reply = matches!(
            format
                .and_then(|format| format.get("type"))
                .and_then(Value::as_str),
            Some("json_object" | "json_schema")
        );
        let merge = !tools_offered(request)
            && !json_reply
            && !has_type(items, &["function_call", "function_call_output"]);
        let mut tidied = words::messages(&history::tidy_items(items, merge, "input_text"), words);
        for item in &mut tidied {
            calls(item, words);
        }
        Value::Array(tidied)
    });
    if let Some(schema @ Value::Object(_)) = body
        .get_mut("text")
        .and_then(|text| text.get_mut("format"))
        .and_then(|format| format.get_mut("schema"))
    {
        schema::safe(schema);
    }
    tools(&mut body, words, "parameters", json!("auto"));
    body
}

/// A new body of the `fields` of `request`, in the caller's order, with
/// `model` as `started_as`.
fn kept(request: &Map<String, Value>, fields: &[&str], started_as: &str) -> Map<String, Value> {
    let mut body = Map::new();
    for (key, value) in request {
        if fields.contains(&key.as_str()) {
            body.insert(key.clone(), value.clone());
        }
    }
    body.insert("model".to_owned(), Value::String(started_as.to_owned()));
    body
}

/// `key` of `body`, when there, made by `change`.
fn replace(body: &mut Map<String, Value>, key: &str, change: impl FnOnce(&Value) -> Value) {
    if let Some(value) = body.get_mut(key) {
        let changed = change(value);
        *value = changed;
    }
}

/// Whether `request` offers a non-empty list of tools.
fn tools_offered(request: &Map<String, Value>) -> bool {
    matches!(request.get("tools"), Some(Value::Array(tools)) if !tools.is_empty())
}

/// Whether a turn or item has one of the `types` of block or item, as its
/// own `type` or in its `content`.
fn has_type(turns: &[Value], types: &[&str]) -> bool {
    let is = |value: &Value| {
        value
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| types.contains(&kind))
    };
    turns.iter().any(|turn| {
        is(turn) || matches!(turn.get("content"), Some(Value::Array(parts)) if parts.iter().any(is))
    })
}

/// `tools` without the tools that carry control words, the others disarmed
/// and their `schema_key` schemas made safe (S-5.17, S-5.18); `auto` is
/// the `tool_choice` that replaces one naming a dropped tool.
fn tools(body: &mut Map<String, Value>, words: &Words, schema_key: &str, auto: Value) {
    let Some(offered) = body.get("tools") else {
        return;
    };
    let (mut tools, choice) = self::word_tools(offered, body.get("tool_choice"), words);
    if let Value::Array(list) = &mut tools {
        for tool in list {
            if let Some(schema @ Value::Object(_)) = tool.get_mut(schema_key) {
                self::safe(schema);
                self::any_order(schema);
            }
        }
    }
    // Every tool dropped: no `tools`, and a choice that wanted one (not
    // `none`) becomes `auto`, as for a dropped named tool (S-5.25).
    let all_dropped = matches!(&tools, Value::Array(list) if list.is_empty())
        && matches!(offered, Value::Array(list) if !list.is_empty());
    if all_dropped {
        body.shift_remove("tools");
        let wants = body
            .get("tool_choice")
            .is_some_and(|choice| !is_none(choice));
        if wants {
            body.insert("tool_choice".to_owned(), auto);
        }
        return;
    }
    body.insert("tools".to_owned(), tools);
    if choice.is_some() {
        body.insert("tool_choice".to_owned(), auto);
    }
}

/// Whether a `tool_choice` is `none`, as text or as a `type`.
fn is_none(choice: &Value) -> bool {
    let kind = choice.get("type").unwrap_or(choice);
    kind == "none"
}

/// `key` of `fields`, when there, with every string and key disarmed by
/// the full list.
fn full(fields: &mut Map<String, Value>, key: &str, words: &Words) {
    if let Some(value) = fields.get_mut(key) {
        *value = words::everything(value, &words.full);
    }
}

/// The blocks of an Anthropic turn that [`words::messages`] leaves: a tool
/// use's id, name and input, a tool result's id and content, thinking.
fn blocks(turn: &mut Value, words: &Words) {
    let Some(Value::Array(parts)) = turn.get_mut("content") else {
        return;
    };
    for part in parts {
        let Value::Object(fields) = part else {
            continue;
        };
        match fields.get("type").and_then(Value::as_str) {
            Some("tool_use") => ["id", "name", "input"]
                .iter()
                .for_each(|key| full(fields, key, words)),
            Some("tool_result") => {
                full(fields, "tool_use_id", words);
                if let Some(content) = fields.get_mut("content") {
                    *content = words::content(content, &words.full);
                }
            }
            Some("thinking") => full(fields, "thinking", words),
            _ => {}
        }
    }
}

/// The fields of a Responses item that [`words::messages`] leaves: a call's
/// id and arguments, a call's output, a reasoning item's summary.
fn calls(item: &mut Value, words: &Words) {
    let Value::Object(fields) = item else {
        return;
    };
    match fields.get("type").and_then(Value::as_str) {
        Some("function_call") => {
            full(fields, "call_id", words);
            if let Some(arguments) = fields.get_mut("arguments") {
                *arguments = words::arguments_of(arguments, &words.full);
            }
        }
        Some("function_call_output") => {
            full(fields, "call_id", words);
            if let Some(output) = fields.get_mut("output") {
                *output = words::content(output, &words.full);
            }
        }
        Some("reasoning") => {
            if let Some(summary) = fields.get_mut("summary") {
                *summary = words::content(summary, &words.full);
            }
        }
        _ => {}
    }
}

/// `messages` tidied (S-5.21): empty assistant turns removed, back-to-back
/// user turns merged (only when `merge_users`, that is, for a request that
/// is not a tool-or-format request), and all `system` and `developer`
/// turns joined into one `system` turn first.
pub(crate) fn tidy(messages: &[Value], merge_users: bool) -> Vec<Value> {
    let kept: Vec<Value> = messages.iter().filter_map(without_empty).collect();
    let merged = if merge_users {
        merge(kept, "text")
    } else {
        kept
    };
    system_first(merged)
}

/// `items` of an Anthropic or Responses request tidied (S-5.32): empty
/// assistant turns removed and, only when `merge_users`, back-to-back
/// `user` turns merged (a text joined with a list becomes a part of type
/// `part`); system turns stay where they are (they are not
/// `text` parts there).
pub(crate) fn tidy_items(items: &[Value], merge_users: bool, part: &str) -> Vec<Value> {
    let kept: Vec<Value> = items.iter().filter_map(without_empty).collect();
    if merge_users { merge(kept, part) } else { kept }
}

/// Whether the model server is asked to continue the last turn (S-5.22):
/// `continue_final_message` is `true` and the last message is an
/// `assistant` turn without tool calls that holds a started text.
pub(crate) fn prefill(request: &Map<String, Value>) -> bool {
    if request.get("continue_final_message") != Some(&Value::Bool(true)) {
        return false;
    }
    let Some(Value::Object(last)) = request
        .get("messages")
        .and_then(Value::as_array)
        .and_then(|messages| messages.last())
    else {
        return false;
    };
    if last.get("role").and_then(Value::as_str) != Some("assistant") || has_tool_calls(last) {
        return false;
    }
    let started = match last.get("content") {
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(parts)) => {
            parts.iter().all(|part| part_text(part).is_some())
                && parts
                    .iter()
                    .any(|part| part_text(part).is_some_and(|text| !text.is_empty()))
        }
        _ => false,
    };
    started
        || last
            .get("reasoning_content")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
}

/// Whether `message` has a non-empty `tool_calls`.
fn has_tool_calls(message: &Map<String, Value>) -> bool {
    matches!(message.get("tool_calls"), Some(Value::Array(calls)) if !calls.is_empty())
}

/// The text of a text part `{"type": "text", "text": ...}`.
fn part_text(part: &Value) -> Option<&str> {
    if part.get("type").and_then(Value::as_str) != Some("text") {
        return None;
    }
    part.get("text").and_then(Value::as_str)
}

/// `message`, or `None` for an assistant turn with no content and no tool
/// calls; one holding `reasoning_content` stays with content `""`.
fn without_empty(message: &Value) -> Option<Value> {
    let Value::Object(object) = message else {
        return Some(message.clone());
    };
    if object.get("role").and_then(Value::as_str) != Some("assistant") || has_tool_calls(object) {
        return Some(message.clone());
    }
    let empty = match object.get("content") {
        None | Some(Value::Null) => true,
        Some(Value::String(text)) => text.is_empty(),
        Some(Value::Array(parts)) => parts.is_empty(),
        Some(_) => false,
    };
    if !empty {
        return Some(message.clone());
    }
    if object.get("reasoning_content").is_none_or(Value::is_null) {
        return None;
    }
    let mut kept = object.clone();
    kept.insert("content".to_owned(), Value::String(String::new()));
    Some(Value::Object(kept))
}

/// Back-to-back `user` turns made one.
fn merge(messages: Vec<Value>, part: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let both_user = |a: &Value| a.get("role").and_then(Value::as_str) == Some("user");
        if let Some(previous) = out.last_mut()
            && both_user(previous)
            && both_user(&message)
            && let (Value::Object(first), Value::Object(second)) = (previous, &message)
        {
            join(first, second, part);
            continue;
        }
        out.push(message);
    }
    out
}

/// Puts the user turn `second` into `first`: two texts are joined with a
/// blank line (the other when one is empty), else both become lists of
/// text parts and are put together; a `name` they do not share is removed.
fn join(first: &mut Map<String, Value>, second: &Map<String, Value>, part: &str) {
    let content = match (first.get("content"), second.get("content")) {
        (Some(Value::String(a)), Some(Value::String(b))) => Value::String(if a.is_empty() {
            b.clone()
        } else if b.is_empty() {
            a.clone()
        } else {
            format!("{a}\n\n{b}")
        }),
        (a, b) => {
            let mut parts = as_parts(a, part);
            parts.extend(as_parts(b, part));
            Value::Array(parts)
        }
    };
    first.insert("content".to_owned(), content);
    if first.get("name") != second.get("name") {
        first.shift_remove("name");
    }
}

/// `content` as a list of parts: a text becomes one text part (none when
/// empty).
fn as_parts(content: Option<&Value>, part: &str) -> Vec<Value> {
    match content {
        Some(Value::String(text)) if !text.is_empty() => {
            vec![json!({"type": part, "text": text})]
        }
        Some(Value::Array(parts)) => parts.clone(),
        _ => Vec::new(),
    }
}

/// The turns' `system` and `developer` texts joined into one `system` turn
/// first; `messages` as they are when there is no such text.
fn system_first(messages: Vec<Value>) -> Vec<Value> {
    let is_system = |message: &Value| {
        matches!(
            message.get("role").and_then(Value::as_str),
            Some("system" | "developer")
        )
    };
    let texts: Vec<String> = messages
        .iter()
        .filter(|message| is_system(message))
        .map(|message| system_text(message.get("content")))
        .filter(|text| !text.is_empty())
        .collect();
    if texts.is_empty() {
        return messages;
    }
    let mut names = messages
        .iter()
        .filter(|message| is_system(message))
        .map(|message| message.get("name"));
    let first_name = names.next().flatten();
    let shared = first_name.filter(|_| names.all(|name| name == first_name));
    let mut system = Map::new();
    system.insert("role".to_owned(), json!("system"));
    system.insert("content".to_owned(), Value::String(texts.join("\n\n")));
    if let Some(name) = shared {
        system.insert("name".to_owned(), name.clone());
    }
    let mut out = vec![Value::Object(system)];
    out.extend(messages.into_iter().filter(|message| !is_system(message)));
    out
}

/// A system turn's text: a text itself, or a list's text parts joined with
/// a line break, empty texts skipped.
fn system_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(part_text)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Keywords whose value is an object of schemas that sit in a nested place.
const NESTED_MAPS: [&str; 3] = ["properties", "patternProperties", "dependentSchemas"];

/// Keywords whose value is an object of schemas that are only definitions.
const DEFINITIONS: [&str; 2] = ["$defs", "definitions"];

/// Keywords a `$ref`, `anyOf` or `oneOf` schema keeps when wrapped.
const KEPT: [&str; 6] = [
    "description",
    "nullable",
    "title",
    "type",
    "properties",
    "required",
];

/// What a schema for another type of a type list does without: the
/// object-only keywords, then the annotations.
const DROPPED: [&str; 19] = [
    "additionalProperties",
    "dependentRequired",
    "dependentSchemas",
    "maxProperties",
    "minProperties",
    "patternProperties",
    "properties",
    "propertyNames",
    "required",
    "unevaluatedProperties",
    "description",
    "title",
    "default",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
    "$comment",
    "nullable",
];

/// Changes `parameters` (S-5.18), the top level of a tool's schema.
pub(crate) fn any_order(parameters: &mut Value) {
    let root = parameters.clone();
    walk(parameters, false, &root);
}

/// The schema every wrapped object accepts.
fn any_object() -> Value {
    json!({"type": "object", "additionalProperties": true})
}

/// Whether `object`'s `anyOf` starts with [`any_object`] already.
fn done(object: &Map<String, Value>) -> bool {
    matches!(object.get("anyOf"), Some(Value::Array(branches)) if branches.first() == Some(&any_object()))
}

/// Changes the schemas inside `node`, then `node` itself when it sits in a
/// nested place (`nested`) and counts.
fn walk(node: &mut Value, nested: bool, root: &Value) {
    let Value::Object(object) = node else {
        return;
    };
    if done(object) {
        return;
    }
    for key in NESTED_MAPS {
        each_in_map(object, key, true, root);
    }
    for key in DEFINITIONS {
        each_in_map(object, key, false, root);
    }
    for key in ONE_SCHEMA {
        if let Some(inner @ Value::Object(_)) = object.get_mut(key) {
            walk(inner, true, root);
        }
    }
    for (key, inner) in [
        ("items", true),
        ("prefixItems", true),
        ("anyOf", nested),
        ("oneOf", nested),
        ("allOf", false),
    ] {
        if let Some(Value::Array(items)) = object.get_mut(key) {
            for item in items {
                walk(item, inner, root);
            }
        }
    }
    if nested && counts(object, root, &mut Vec::new(), false) {
        let changed = wrapped(object);
        *node = changed;
    }
}

/// Walks each schema in `object`'s `key`, an object of schemas.
fn each_in_map(object: &mut Map<String, Value>, key: &str, nested: bool, root: &Value) {
    if let Some(Value::Object(map)) = object.get_mut(key) {
        for inner in map.values_mut() {
            walk(inner, nested, root);
        }
    }
}

/// Whether `schema` may be an object: no `type`, `"object"`, or a list
/// holding it.
fn may_be_object(schema: &Map<String, Value>) -> bool {
    match schema.get("type") {
        None => true,
        Some(Value::String(kind)) => kind == "object",
        Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "object"),
        Some(_) => false,
    }
}

/// How many keys in `properties` are not in `required`.
fn optional(schema: &Map<String, Value>) -> usize {
    let Some(Value::Object(properties)) = schema.get("properties") else {
        return 0;
    };
    let required: &[Value] = match schema.get("required") {
        Some(Value::Array(required)) => required,
        _ => &[],
    };
    properties
        .keys()
        .filter(|key| !required.iter().any(|name| name.as_str() == Some(key)))
        .count()
}

/// The schema a local `$ref` (`#/...`) of `schema` leads to, unless it was
/// followed already (`seen`).
fn target<'a>(
    schema: &Map<String, Value>,
    root: &'a Value,
    seen: &mut Vec<String>,
) -> Option<&'a Map<String, Value>> {
    let reference = schema.get("$ref")?.as_str()?;
    let pointer = reference.strip_prefix('#')?;
    if seen.iter().any(|done| done == reference) {
        return None;
    }
    seen.push(reference.to_owned());
    root.pointer(pointer)?.as_object()
}

/// Whether `schema` counts as an object with two or more optional keys:
/// by its own keys, by a `$ref` it follows (`via_ref` once one was
/// followed, which also lets a branch of `anyOf` or `oneOf` count), or by
/// the optional keys of its `allOf` parts together with its own.
fn counts(
    schema: &Map<String, Value>,
    root: &Value,
    seen: &mut Vec<String>,
    via_ref: bool,
) -> bool {
    if !may_be_object(schema) {
        return false;
    }
    if optional(schema) >= 2 || with_all_of(schema, root) >= 2 {
        return true;
    }
    if via_ref {
        for key in ["anyOf", "oneOf"] {
            if let Some(Value::Array(branches)) = schema.get(key)
                && branches
                    .iter()
                    .filter_map(Value::as_object)
                    .any(|branch| counts(branch, root, seen, true))
            {
                return true;
            }
        }
    }
    target(schema, root, seen).is_some_and(|inner| counts(inner, root, seen, true))
}

/// The optional keys of `schema` and of its `allOf` parts, references
/// followed.
fn with_all_of(schema: &Map<String, Value>, root: &Value) -> usize {
    let Some(Value::Array(parts)) = schema.get("allOf") else {
        return 0;
    };
    let mut total = optional(schema);
    for part in parts.iter().filter_map(Value::as_object) {
        let mut seen = Vec::new();
        let mut part = part;
        while let Some(next) = target(part, root, &mut seen) {
            part = next;
        }
        total += optional(part);
    }
    total
}

/// `object` made to accept any object (S-5.18, "How").
fn wrapped(object: &Map<String, Value>) -> Value {
    let mut changed = Map::new();
    if ["$ref", "anyOf", "oneOf"]
        .iter()
        .any(|key| object.contains_key(*key))
    {
        for key in KEPT {
            if let Some(value) = object.get(key) {
                changed.insert(key.to_owned(), value.clone());
            }
        }
        changed.insert(
            "anyOf".to_owned(),
            Value::Array(vec![any_object(), Value::Object(object.clone())]),
        );
        return Value::Object(changed);
    }
    changed.clone_from(object);
    let mut branches = vec![any_object()];
    if let Some(Value::Array(kinds)) = object.get("type") {
        for kind in kinds
            .iter()
            .filter(|kind| kind.as_str().is_some_and(|k| k != "object"))
        {
            let mut other = object.clone();
            for key in DROPPED {
                other.shift_remove(key);
            }
            other.insert("type".to_owned(), kind.clone());
            branches.push(Value::Object(other));
        }
    }
    changed.insert("anyOf".to_owned(), Value::Array(branches));
    Value::Object(changed)
}

/// Keywords whose value is an object of schemas.
const SCHEMA_MAPS: [&str; 5] = [
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];

/// Keywords whose value is one schema (followed when an object); S-5.18
/// uses the same list.
pub(crate) const ONE_SCHEMA: [&str; 11] = [
    "additionalProperties",
    "contains",
    "contentSchema",
    "if",
    "then",
    "else",
    "items",
    "not",
    "propertyNames",
    "unevaluatedItems",
    "unevaluatedProperties",
];

/// Keywords whose value is a list of schemas (each followed).
const SCHEMA_LISTS: [&str; 5] = ["allOf", "anyOf", "oneOf", "prefixItems", "items"];

/// The limits and the largest value each may have (S-5.17), and the
/// pairs (smallest, largest) that must not cross.
const LIMITS: [(&str, f64); 4] = [
    ("maxItems", 1997.0),
    ("maxLength", 1999.0),
    ("minItems", 2000.0),
    ("minLength", 1999.0),
];
const PAIRS: [(&str, &str); 2] = [("minItems", "maxItems"), ("minLength", "maxLength")];

/// Makes `schema` and every schema inside it safe (S-5.17).
pub(crate) fn safe(schema: &mut Value) {
    let Value::Object(object) = schema else {
        return;
    };
    pattern(object);
    limits(object);
    for key in SCHEMA_MAPS {
        if let Some(Value::Object(map)) = object.get_mut(key) {
            map.values_mut().for_each(safe);
        }
    }
    for key in ONE_SCHEMA {
        if let Some(inner @ Value::Object(_)) = object.get_mut(key) {
            safe(inner);
        }
    }
    for key in SCHEMA_LISTS {
        if let Some(Value::Array(items)) = object.get_mut(key) {
            items.iter_mut().for_each(safe);
        }
    }
}

/// Keeps `pattern` only when it is a string from `^` to `$`.
fn pattern(object: &mut Map<String, Value>) {
    let drop = matches!(object.get("pattern"),
        Some(Value::String(text)) if !(text.starts_with('^') && text.ends_with('$')));
    if drop {
        object.shift_remove("pattern");
    }
}

/// Removes limits above their largest value, then a minimum above its
/// maximum together with that maximum.
fn limits(object: &mut Map<String, Value>) {
    for (key, largest) in LIMITS {
        if number(object, key).is_some_and(|value| value > largest) {
            object.shift_remove(key);
        }
    }
    for (least, most) in PAIRS {
        if let (Some(low), Some(high)) = (number(object, least), number(object, most))
            && low > high
        {
            object.shift_remove(least);
            object.shift_remove(most);
        }
    }
}

/// `key`'s value when it is a number.
fn number(object: &Map<String, Value>, key: &str) -> Option<f64> {
    object.get(key).and_then(Value::as_f64)
}

use crate::llama::words::Matcher;
/// The schema keys whose object holds property names (S-5.25).
const NAME_KEYS: [&str; 6] = [
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
    "dependencies",
];

/// The schema keys whose value must be written exactly (S-5.25).
const VALUE_KEYS: [&str; 10] = [
    "enum", "const", "required", "pattern", "default", "format", "$ref", "$id", "$anchor",
    "$schema",
];

/// `messages` disarmed (S-5.24).
pub(crate) fn messages(messages: &[Value], words: &Words) -> Vec<Value> {
    messages
        .iter()
        .map(|message| turn(message, words))
        .collect()
}

/// One message disarmed: its content with the list for its role, its
/// other text fields with the full list, and `tool_calls` kept on an
/// assistant's turn only.
fn turn(message: &Value, words: &Words) -> Value {
    let Value::Object(fields) = message else {
        return message.clone();
    };
    let role = fields
        .get("role")
        .and_then(Value::as_str)
        .map(|role| role.trim().to_ascii_lowercase());
    let assistant = matches!(role.as_deref(), Some("assistant" | "model"));
    let own = if assistant { &words.turn } else { &words.full };
    let mut out = Map::new();
    for (key, value) in fields {
        let changed = match key.as_str() {
            "content" => content(value, own),
            "name" | "reasoning_content" | "reasoning" | "thinking" | "tool_call_id" => {
                everything(value, &words.full)
            }
            "tool_calls" if !assistant => continue,
            "tool_calls" => word_calls(value, &words.full),
            _ => value.clone(),
        };
        out.insert(key.clone(), changed);
    }
    Value::Object(out)
}

/// A content: a text, the `text` of each part of a list, or every string
/// and key of an object.
pub(crate) fn content(value: &Value, list: &Matcher) -> Value {
    match value {
        Value::String(text) => Value::String(list.disarm(text)),
        Value::Array(parts) => Value::Array(
            parts
                .iter()
                .map(|part| match part {
                    Value::Object(fields)
                        if matches!(fields.get("text"), Some(Value::String(_))) =>
                    {
                        let mut fields = fields.clone();
                        if let Some(Value::String(text)) = fields.get_mut("text") {
                            *text = list.disarm(text);
                        }
                        Value::Object(fields)
                    }
                    other => other.clone(),
                })
                .collect(),
        ),
        Value::Object(_) => everything(value, list),
        other => other.clone(),
    }
}

/// `value` with every string and key disarmed.
pub(crate) fn everything(value: &Value, list: &Matcher) -> Value {
    match value {
        Value::String(text) => Value::String(list.disarm(text)),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| everything(item, list)).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| (list.disarm(key), everything(item, list)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// An assistant's tool calls: each `id`, `function.name` and
/// `function.arguments` disarmed.
fn word_calls(value: &Value, list: &Matcher) -> Value {
    let Value::Array(calls) = value else {
        return value.clone();
    };
    Value::Array(
        calls
            .iter()
            .map(|call| {
                let Value::Object(fields) = call else {
                    return call.clone();
                };
                let mut fields = fields.clone();
                if let Some(id) = fields.get_mut("id") {
                    *id = everything(id, list);
                }
                if let Some(Value::Object(function)) = fields.get_mut("function") {
                    if let Some(name) = function.get_mut("name") {
                        *name = everything(name, list);
                    }
                    if let Some(arguments) = function.get_mut("arguments") {
                        *arguments = arguments_of(arguments, list);
                    }
                }
                Value::Object(fields)
            })
            .collect(),
    )
}

/// Arguments: JSON text with every string and key inside disarmed, written
/// back only when something changed; text that is not JSON as it is.
pub(crate) fn arguments_of(arguments: &Value, list: &Matcher) -> Value {
    let Value::String(text) = arguments else {
        return everything(arguments, list);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return arguments.clone();
    };
    let changed = everything(&parsed, list);
    match serde_json::to_string(&changed) {
        Ok(written) if changed != parsed => Value::String(written),
        _ => arguments.clone(),
    }
}

/// `tools` without the tools that carry a word of the model's full list,
/// the others disarmed, and `choice` as `"auto"` when it names a dropped
/// tool (S-5.25).
pub(crate) fn word_tools(
    tools: &Value,
    choice: Option<&Value>,
    words: &Words,
) -> (Value, Option<Value>) {
    let Value::Array(list) = tools else {
        return (tools.clone(), None);
    };
    let mut kept = Vec::new();
    let mut dropped: Vec<&str> = Vec::new();
    for tool in list {
        let name = function_field(tool, "name").and_then(Value::as_str);
        if carries(tool, &words.full) {
            tracing::warn!(
                "Dropping tool \"{}\": its name or schema carries a control word of the model",
                name.unwrap_or_default()
            );
            dropped.extend(name);
        } else {
            kept.push(everything(tool, &words.full));
        }
    }
    let named = choice
        .and_then(|choice| function_field(choice, "name"))
        .and_then(Value::as_str);
    let choice = named
        .filter(|named| dropped.contains(named))
        .map(|_| Value::String("auto".to_owned()));
    (Value::Array(kept), choice)
}

/// A field of a tool's (or a choice's) `function`, else of the tool itself
/// (an Anthropic or Responses tool has no `function`, S-5.32).
fn function_field<'a>(tool: &'a Value, key: &str) -> Option<&'a Value> {
    tool.get("function")
        .and_then(|function| function.get(key))
        .or_else(|| tool.get(key))
}

/// Whether `tool`'s name or schema carries a word (S-5.25).
fn carries(tool: &Value, list: &Matcher) -> bool {
    let named = function_field(tool, "name")
        .and_then(Value::as_str)
        .is_some_and(|name| list.finds(name));
    let schema = function_field(tool, "parameters").or_else(|| tool.get("input_schema"));
    named || schema.is_some_and(|schema| in_schema(schema, list))
}

/// Whether a word is in a property name or an exact value of `schema`.
fn in_schema(schema: &Value, list: &Matcher) -> bool {
    match schema {
        Value::Object(fields) => fields.iter().any(|(key, value)| match key.as_str() {
            "examples" => false,
            "dependentRequired" => match value {
                Value::Object(names) => names
                    .iter()
                    .any(|(name, needs)| list.finds(name) || any_string(needs, list)),
                other => any_string(other, list),
            },
            key if NAME_KEYS.contains(&key) => match value {
                Value::Object(names) => names.iter().any(|(name, sub)| {
                    list.finds(name)
                        || match sub {
                            Value::Array(_) => any_string(sub, list),
                            other => in_schema(other, list),
                        }
                }),
                other => in_schema(other, list),
            },
            key if VALUE_KEYS.contains(&key) => any_string(value, list),
            _ => in_schema(value, list),
        }),
        Value::Array(items) => items.iter().any(|item| in_schema(item, list)),
        _ => false,
    }
}

/// Whether a word is in a string or a key anywhere in `value`.
fn any_string(value: &Value, list: &Matcher) -> bool {
    match value {
        Value::String(text) => list.finds(text),
        Value::Array(items) => items.iter().any(|item| any_string(item, list)),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, item)| list.finds(key) || any_string(item, list)),
        _ => false,
    }
}

#[cfg(test)]
#[path = "body-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "body-fields-tests.rs"]
mod field_tests;

#[cfg(test)]
#[path = "body-clean-tests.rs"]
mod clean_tests;

#[cfg(test)]
#[path = "body-history-tests.rs"]
mod history_tests;

#[cfg(test)]
#[path = "body-optional-tests.rs"]
mod optional_tests;

#[cfg(test)]
#[path = "body-schema-tests.rs"]
mod schema_tests;

#[cfg(test)]
#[path = "body-words-tests.rs"]
mod words_tests;
