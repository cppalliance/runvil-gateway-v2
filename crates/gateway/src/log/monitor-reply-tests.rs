use super::Events;
use super::Failure;
use super::Gathered;
use super::REPLY;
use super::SLACK;
use super::error_body;
use serde_json::Value;
use serde_json::json;
use std::fmt::Write as _;
/// The events of `text`, fed in pieces of `size` bytes, each event's data
/// read as JSON when it is.
fn streamed(text: &str, size: usize) -> Gathered {
    let mut gathered = Gathered::default();
    let mut events = Events::default();
    let mut each = |data: &str| {
        if let Ok(value) = serde_json::from_str::<Value>(data) {
            gathered.event(&value);
        }
    };
    for piece in text.as_bytes().chunks(size) {
        events.push(piece, &mut each);
    }
    events.end(&mut each);
    gathered
}

fn sse(events: &[Value]) -> String {
    let mut text = String::new();
    for event in events {
        let _ = write!(text, "data: {event}\r\n\r\n");
    }
    text.push_str(": keep-alive\n\ndata: [DONE]\n\n");
    text
}

#[test]
fn s21_17_stream_and_whole_reply_gathered_12000() {
    // OpenAI chat chunks, split anywhere: text, then a tool call.
    let chat = sse(&[
        json!({"choices": [{"index": 0, "delta": {"role": "assistant", "content": null}}]}),
        json!({"choices": [{"index": 0, "delta": {"reasoning_content": "hmm"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "Hello "}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "there."}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c", "function": {"name": "get", "arguments": ""}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "{\"a\":"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "1}"}}]}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
    ]);
    for size in [1, 7, 4096] {
        let gathered = streamed(&chat, size);
        assert_eq!(
            gathered.reply, "Hello there.\nTool call: get({\"a\":1}",
            "{size}"
        );
        assert_eq!(gathered.stop_reason.as_deref(), Some("tool_calls"));
        assert_eq!(gathered.failed, None);
    }
    // A whole chat reply.
    let mut whole = Gathered::default();
    whole.whole(&json!({"choices": [{"index": 0, "finish_reason": "stop", "message": {
        "role": "assistant", "content": "Done.",
        "tool_calls": [{"id": "c", "type": "function", "function": {"name": "f", "arguments": "{}"}}]
    }}]}));
    assert_eq!(whole.reply, "Done.\nTool call: f({}");
    assert_eq!(whole.stop_reason.as_deref(), Some("stop"));
    // Old-style completions, streamed and whole.
    let old = streamed(
        &sse(&[
            json!({"choices": [{"text": "Once"}]}),
            json!({"choices": [{"text": " upon", "finish_reason": "length"}]}),
        ]),
        5,
    );
    assert_eq!(
        (old.reply.as_str(), old.stop_reason.as_deref()),
        ("Once upon", Some("length"))
    );
    let mut old_whole = Gathered::default();
    old_whole.whole(&json!({"choices": [{"text": "a time"}]}));
    assert_eq!(old_whole.reply, "a time");
    // Anthropic: text_delta pieces and a tool use, then whole blocks.
    let anthropic = sse(&[
        json!({"type": "message_start", "message": {"usage": {"input_tokens": 12}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Hi"}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "no"}}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "name": "look", "input": {}}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"q\":2}"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 5}}),
    ]);
    let gathered = streamed(&anthropic, 3);
    assert_eq!(gathered.reply, "Hi\nTool call: look({\"q\":2}");
    assert_eq!(gathered.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(gathered.usage, [Some(12), Some(5)]);
    let mut blocks = Gathered::default();
    blocks.whole(&json!({"content": [{"type": "text", "text": "Yes."}, {"type": "tool_use", "name": "t", "input": {"x": 1}}], "stop_reason": "end_turn"}));
    assert_eq!(blocks.reply, "Yes.\nTool call: t({\"x\":1}");
    assert_eq!(blocks.stop_reason.as_deref(), Some("end_turn"));
    // Responses: output_text pieces and a function call, then whole items.
    let responses = sse(&[
        json!({"type": "response.output_text.delta", "delta": "Bon"}),
        json!({"type": "response.output_text.delta", "delta": "jour"}),
        json!({"type": "response.output_item.added", "item": {"type": "function_call", "name": "g"}}),
        json!({"type": "response.function_call_arguments.delta", "delta": "{}"}),
        json!({"type": "response.completed", "response": {"usage": {"input_tokens": 3, "output_tokens": 4}}}),
    ]);
    let gathered = streamed(&responses, 2);
    assert_eq!(gathered.reply, "Bonjour\nTool call: g({}");
    assert_eq!(gathered.usage, [Some(3), Some(4)]);
    let mut items = Gathered::default();
    items.whole(&json!({"output": [
        {"type": "message", "content": [{"type": "output_text", "text": "Salut"}]},
        {"type": "function_call", "name": "h", "arguments": "{\"z\":0}"}
    ]}));
    assert_eq!(items.reply, "Salut\nTool call: h({\"z\":0}");
    // At most 12,000 characters are shown; a little more is kept so a key
    // at the cut is hidden whole; the count goes on.
    let long = "é".repeat(REPLY + 2 * SLACK);
    let mut big = Gathered::default();
    big.whole(&json!({"choices": [{"message": {"content": long}}]}));
    assert_eq!(big.chars, REPLY + 2 * SLACK);
    assert_eq!(big.reply.chars().count(), REPLY + SLACK);
}

#[test]
fn s21_18_usage_then_timings_first_token_ms() {
    // Usage wins; the timings give the speeds.
    let stream = sse(&[
        json!({"choices": [{"delta": {"content": "x"}}]}),
        json!({"choices": [{"delta": {}, "finish_reason": "stop"}],
            "timings": {"prompt_n": 7, "cache_n": 3, "predicted_n": 9,
                "predicted_per_second": 41.5, "prompt_per_second": 900.25, "predicted_ms": 216.9}}),
        json!({"choices": [], "usage": {"prompt_tokens": 11, "completion_tokens": 8}}),
    ]);
    let gathered = streamed(&stream, 64);
    assert_eq!(gathered.usage, [Some(11), Some(8)]);
    assert_eq!(gathered.timings.prompt, Some(10));
    assert_eq!(gathered.timings.predicted, Some(9));
    assert_eq!(gathered.timings.predicted_per_second, Some(41.5));
    assert_eq!(gathered.timings.prompt_per_second, Some(900.25));
    assert_eq!(gathered.timings.predicted_ms, Some(216.9));
    // A stream whose caller asked for no usage is still counted.
    let mut quiet = Gathered::default();
    quiet.whole(&json!({"choices": [{"message": {"content": "y"}}], "timings": {"prompt_n": 4, "predicted_n": 2}}));
    assert_eq!(quiet.usage, [None, None]);
    assert_eq!(
        (quiet.timings.prompt, quiet.timings.predicted),
        (Some(4), Some(2))
    );
}

#[test]
fn s21_19_error_events_and_error_bodies() {
    let broken = streamed(
        &sse(&[
            json!({"choices": [{"delta": {"content": "half"}}]}),
            json!({"error": {"message": "the model server stopped", "type": "server_error", "code": "upstream_transport"}}),
        ]),
        9,
    );
    assert_eq!(
        broken.failed,
        Some(Failure {
            message: "the model server stopped".to_owned(),
            cancelled: false
        })
    );
    let stopped = streamed(
        &sse(&[json!({"error": {"message": "Request cancelled", "code": "request_cancelled"}})]),
        9,
    );
    assert!(stopped.failed.unwrap().cancelled);
    let anthropic = streamed(
        &sse(&[
            json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
        ]),
        9,
    );
    assert_eq!(anthropic.failed.unwrap().message, "Overloaded");
    let body = br#"{"error":{"message":"The model `x` does not exist.","type":"invalid_request_error","code":"model_not_found"}}"#;
    assert_eq!(
        error_body(404, body),
        Failure {
            message: "The model `x` does not exist.".to_owned(),
            cancelled: false
        }
    );
    let cancelled = br#"{"error":{"message":"Request cancelled","code":"request_cancelled"}}"#;
    assert!(error_body(499, cancelled).cancelled);
    assert_eq!(
        error_body(502, b"not json").message,
        "The reply's status was 502."
    );
}

#[test]
fn s21_17_a_line_over_the_limit_is_skipped_and_the_rest_read() {
    let mut events = Events::default();
    let mut seen = Vec::new();
    let huge = format!("data: {}\n\n", "z".repeat(super::LINE_LIMIT + 10));
    let mut each = |data: &str| seen.push(data.len());
    events.push(huge.as_bytes(), &mut each);
    events.push(b"data: {\"ok\":1}\n\n", &mut each);
    assert_eq!(seen, vec![8]);
}
