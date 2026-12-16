//! The fake llama-server's tokenizer routes, as the Gateway's token count
//! and its pass-on routes use them.
//!
//! - `POST /apply-template` writes each message as `<role>:<text>;` (the
//!   text of a list of parts is its `text` parts joined), then
//!   `tools:<the tools as JSON>;` when tools are sent, and answers
//!   `{"prompt":...}`. Like many real chat templates, it fails with 500
//!   when no message is a user's. [`super::Start::count_error`] makes it
//!   answer with that error instead.
//! - `POST /tokenize` gives one token per character of `content` (the
//!   character's code), after token 1 when `add_special` is true.
//! - `POST /detokenize` turns each token back into its character.
//! - `POST /v1/embeddings` answers one vector of three numbers for each
//!   input item (a text, or a list of tokens, counts as one), as a list of
//!   numbers or, with `encoding_format` `base64`, 12 bytes of text.
//! - `POST /v1/rerank` answers each document's index and a score, the share of
//!   the query's words it holds ([`rerank_results`]), best first, cut to `top_n`.
//! - `POST /v1/messages/count_tokens` answers `{"input_tokens": <n>}`, one
//!   token per four characters of `messages` written as JSON.

use std::fmt::Write as _;

use axum::response::Response;
use serde_json::{Value, json};

use super::server::Shared;
use crate::http::{Received, embedding_items, json};
use crate::rerank::rerank_results;

/// `POST /apply-template`.
pub(super) fn apply_template(shared: &Shared, received: &Received) -> Response {
    if let Some(error) = &shared.setup.start.count_error {
        return json(error.status, &json!({"error": error.error}));
    }
    let body = body_of(received);
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    if !messages.iter().any(|message| message["role"] == "user") {
        return json(
            500,
            &json!({"error": {"code": 500, "message": "No user query found in messages.", "type": "server_error"}}),
        );
    }
    let mut prompt = String::new();
    for message in &messages {
        let role = message["role"].as_str().unwrap_or_default();
        let _ = write!(prompt, "{role}:{};", text_of(&message["content"]));
    }
    if let Some(tools) = body.get("tools") {
        let _ = write!(prompt, "tools:{tools};");
    }
    json(200, &json!({"prompt": prompt}))
}

/// `POST /v1/rerank`.
pub(super) fn rerank(shared: &Shared, received: &Received) -> Response {
    let body = body_of(received);
    json(
        200,
        &json!({"model": shared.setup.args.model_name(), "results": rerank_results(&body),
            "usage": {"prompt_tokens": 1, "total_tokens": 1}}),
    )
}

/// `POST /v1/embeddings`.
pub(super) fn embeddings(shared: &Shared, received: &Received) -> Response {
    let body = body_of(received);
    let items = embedding_items(&body["input"]);
    let base64 = body["encoding_format"] == "base64";
    let data: Vec<Value> = (0..items)
        .map(|index| {
            let vector = if base64 {
                json!("AAAAAAAAAAAAAAAA")
            } else {
                json!([0.1, 0.2, 0.3])
            };
            json!({"object": "embedding", "index": index, "embedding": vector})
        })
        .collect();
    json(
        200,
        &json!({"object": "list", "data": data, "model": shared.setup.args.model_name(),
            "usage": {"prompt_tokens": items, "total_tokens": items}}),
    )
}

/// The body of `received` as JSON; `null` when it is not JSON.
fn body_of(received: &Received) -> Value {
    serde_json::from_slice(&received.body).unwrap_or(Value::Null)
}

/// The text of a message's `content`.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect(),
        _ => String::new(),
    }
}

/// `POST /tokenize`.
pub(super) fn tokenize(received: &Received) -> Response {
    let body = body_of(received);
    let content = body["content"].as_str().unwrap_or_default();
    let mut tokens: Vec<u32> = Vec::new();
    if body["add_special"] == true {
        tokens.push(1);
    }
    tokens.extend(content.chars().map(u32::from));
    json(200, &json!({"tokens": tokens}))
}

/// `POST /detokenize`.
pub(super) fn detokenize(received: &Received) -> Response {
    let body = body_of(received);
    let content: String = body["tokens"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .filter_map(|token| u32::try_from(token).ok())
        .filter_map(char::from_u32)
        .collect();
    json(200, &json!({"content": content}))
}

/// `POST /v1/messages/count_tokens`.
pub(super) fn count_messages(received: &Received) -> Response {
    let body = body_of(received);
    let tokens = body["messages"].to_string().len() / 4;
    json(200, &json!({"input_tokens": tokens}))
}
