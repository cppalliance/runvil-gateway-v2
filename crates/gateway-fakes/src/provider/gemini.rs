//! The fake provider's Gemini mode: `POST <any>/models/<model>:generateContent`
//! answers as Google's Gemini API does, and
//! `POST <any>/models/<model>:streamGenerateContent` with an event stream
//! of `data:` objects, made from the test's choice of thought
//! parts, text, function calls, finish reason and token counts
//! ([`GeminiConfig`]).
//!
//! The answer's bytes can be cut into tiny pieces, written with `\r\n`
//! line ends, paused between pieces or broken off; the stream can end with
//! an `error` object, and a plain answer can be a body that is not JSON.

use std::fmt::Write as _;

use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::pacing::{Pacing, paced, pieces};
use crate::http::{Received, answer};

/// What the Gemini mode answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GeminiConfig {
    /// The thought parts' text, one stream event each.
    pub thoughts: Vec<String>,
    /// The answer's text, one stream event each; `Hello.` when there is no
    /// thought, text or call.
    pub text: Vec<String>,
    /// The `functionCall` parts (`{"name", "args"}`), one stream event each.
    pub calls: Vec<Value>,
    /// The `finishReason`; `STOP` when empty.
    pub finish_reason: String,
    /// `usageMetadata.promptTokenCount`.
    pub prompt_tokens: u64,
    /// `usageMetadata.candidatesTokenCount`.
    pub output_tokens: u64,
    /// Send the body in pieces of this many bytes; 0 sends a stream event
    /// by event, and a plain body whole.
    pub piece_bytes: usize,
    /// Write the stream's lines with `\r\n`.
    pub crlf: bool,
    /// Wait this long between pieces.
    pub pause_ms: u64,
    /// Wait this long, after the answer's headers, before the first piece.
    pub first_pause_ms: u64,
    /// Break the connection after this many pieces.
    pub break_after: Option<usize>,
    /// An `error` object, sent in the stream's last event in place of the
    /// finish reason and counts.
    pub error: Option<Value>,
    /// Answer a plain request with a body that is not JSON.
    pub not_json: bool,
}

/// Whether `received` asks the Gemini mode.
pub(crate) fn asked(received: &Received) -> bool {
    received.method == "POST"
        && received.path.contains("/models/")
        && (received.path.ends_with(":generateContent")
            || received.path.ends_with(":streamGenerateContent"))
}

/// The answer to `received`, a Gemini request.
pub(crate) fn answer_content(config: &GeminiConfig, received: &Received) -> Response {
    let streamed = received.path.ends_with(":streamGenerateContent");
    let (content_type, text) = if streamed {
        ("text/event-stream", stream(config))
    } else if config.not_json {
        ("application/json", "<html>Bad gateway</html>".to_owned())
    } else {
        ("application/json", plain(config).to_string())
    };
    let pacing = Pacing {
        piece_bytes: config.piece_bytes,
        crlf: config.crlf,
        pause_ms: config.pause_ms,
        first_pause_ms: config.first_pause_ms,
        break_after: config.break_after,
    };
    let pieces = pieces(&pacing, streamed, text);
    answer(
        200,
        &[("content-type", content_type)],
        paced(pieces, &pacing),
    )
}

/// The answer's parts, in order: thoughts, text, calls.
fn parts(config: &GeminiConfig) -> Vec<Value> {
    let mut out: Vec<Value> = config
        .thoughts
        .iter()
        .map(|text| json!({"text": text, "thought": true}))
        .collect();
    if config.thoughts.is_empty() && config.text.is_empty() && config.calls.is_empty() {
        out.push(json!({"text": "Hello."}));
    }
    out.extend(config.text.iter().map(|text| json!({"text": text})));
    out.extend(
        config
            .calls
            .iter()
            .map(|call| json!({"functionCall": call})),
    );
    out
}

/// The answer's finish reason and counts.
fn ending(config: &GeminiConfig) -> (&str, Value) {
    let reason = if config.finish_reason.is_empty() {
        "STOP"
    } else {
        &config.finish_reason
    };
    let usage = json!({"promptTokenCount": config.prompt_tokens,
        "candidatesTokenCount": config.output_tokens,
        "totalTokenCount": config.prompt_tokens + config.output_tokens});
    (reason, usage)
}

/// The plain answer.
fn plain(config: &GeminiConfig) -> Value {
    let (reason, usage) = ending(config);
    json!({
        "candidates": [{"content": {"role": "model", "parts": parts(config)},
            "finishReason": reason, "index": 0}],
        "usageMetadata": usage,
        "modelVersion": "fake",
    })
}

/// The event stream's text: one event per part, then the finish reason
/// and counts (or the error).
fn stream(config: &GeminiConfig) -> String {
    let mut events: Vec<Value> = parts(config)
        .into_iter()
        .map(|part| json!({"candidates": [{"content": {"role": "model", "parts": [part]}}]}))
        .collect();
    let (reason, usage) = ending(config);
    events.push(config.error.as_ref().map_or_else(
        || {
            json!({"candidates": [{"content": {"role": "model", "parts": [{"text": ""}]},
                "finishReason": reason}], "usageMetadata": usage})
        },
        |error| json!({"error": error}),
    ));
    let end = if config.crlf { "\r\n" } else { "\n" };
    events.iter().fold(String::new(), |mut text, data| {
        let _ = write!(text, "data: {data}{end}{end}");
        text
    })
}
