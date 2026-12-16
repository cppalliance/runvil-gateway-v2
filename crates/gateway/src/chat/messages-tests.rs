//! Anthropic Messages and their token count through the real route table
//! (S-4.6 to S-4.8, S-4.19, S-5.4, S-5.7, S-5.16, S-6.13, S-8.7, S-8.8,
//! S-14.12).

use super::super::fake_server::Answer;
use super::super::fake_server::asked;
use super::super::fake_server::gate_with;
use super::super::fake_server::json_reply;
use super::super::fake_server::model_server;
use super::super::fake_server::reply;
use super::super::fake_server::text;
use crate::http::tests::call;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use serde_json::Value;
use serde_json::json;
use std::fmt::Write as _;
use std::sync::Arc;
const ROUTE: &str = "/v1/messages";
const COUNT: &str = "/v1/messages/count_tokens";

/// The status, Anthropic type and message of an Anthropic error answer.
async fn anthropic(answer: axum::response::Response) -> (u16, String, String) {
    let status = answer.status().as_u16();
    assert_eq!(
        answer.headers().get("content-type").unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_str(&text(answer).await).unwrap();
    assert_eq!(body["type"], "error", "{body}");
    assert_eq!(body["request_id"], Value::Null, "{body}");
    (
        status,
        body["error"]["type"].as_str().unwrap().to_owned(),
        body["error"]["message"].as_str().unwrap().to_owned(),
    )
}

/// An Anthropic event stream of `events` (name and data), each ended.
fn stream_of(events: &[(&str, Value)]) -> String {
    let mut body = String::new();
    for (name, data) in events {
        write!(body, "event: {name}\ndata: {data}\n\n").unwrap();
    }
    body
}

/// A whole Anthropic stream saying "Hi", ending at `message_stop`.
fn whole_stream() -> Vec<(&'static str, Value)> {
    vec![
        (
            "message_start",
            json!({"type": "message_start", "message": {"id": "msg_1"}}),
        ),
        (
            "content_block_delta",
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Hi"}}),
        ),
        ("message_stop", json!({"type": "message_stop"})),
    ]
}

/// A model server answering `/v1/messages` with a message, or `stream`
/// when the request streams, and the count with 7 tokens.
fn messages_server(stream: String) -> Answer {
    Arc::new(move |_, path, asked| {
        if path == COUNT {
            return json_reply(200, &json!({"input_tokens": 7}));
        }
        if asked["stream"] == true {
            return reply(200, "text/event-stream", &stream);
        }
        json_reply(
            200,
            &json!({"id": "msg_1", "type": "message", "content": [{"type": "text", "text": "Hi"}]}),
        )
    })
}

/// `POST uri` with `body` and the Gateway's key as `x-api-key`.
fn with_x_api_key(uri: &str, body: &str) -> Request {
    let mut request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("host", "127.0.0.1:8081")
        .header("x-api-key", "the-key")
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let peer: std::net::SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

#[tokio::test]
async fn s4_6_s5_7_s5_16_s6_13_a_message_is_passed_on_as_sent() {
    let (port, log) = model_server(messages_server(stream_of(&whole_stream()))).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = r#"{"max_tokens": 64, "messages": [{"role": "system", "content": "Be brief."},
        {"role": "user", "content": "hi"}], "thinking": {"type": "enabled", "budget_tokens": 1024},
        "cancel_token": "c", "model": null, "zeta": 1, "alpha": 2}"#;
    let answer = call(&gate, asked("POST", ROUTE, Some(body), false)).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(
        text(answer).await,
        r#"{"id":"msg_1","type":"message","content":[{"type":"text","text":"Hi"}]}"#
    );
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen[0].target, ROUTE);
    // `system` turns moved; the Gateway's fields and unknown ones gone
    // (S-5.32); `thinking` as sent; the caller's order kept, `system`
    // added last.
    assert_eq!(
        seen[0].body,
        r#"{"max_tokens":64,"messages":[{"role":"user","content":"hi"}],"thinking":{"type":"enabled","budget_tokens":1024},"model":"m","system":"Be brief."}"#
    );
    assert_eq!(seen[0].cookie, None);
    // The key may come as `x-api-key` (S-3.1).
    let streamed =
        r#"{"max_tokens": 64, "messages": [{"role": "user", "content": "hi"}], "stream": true}"#;
    let answer = call(&gate, with_x_api_key(ROUTE, streamed)).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(
        answer.headers().get("content-type").unwrap(),
        "text/event-stream"
    );
    assert_eq!(answer.headers().get("cache-control").unwrap(), "no-cache");
    // Ends well at `message_stop` (the conductor's ruling): nothing added.
    assert_eq!(text(answer).await, stream_of(&whole_stream()));
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s4_8_s8_7_a_stream_ending_before_message_stop_gets_event_error() {
    let mut cut = whole_stream();
    cut.pop();
    let (port, _) = model_server(messages_server(stream_of(&cut))).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let streamed =
        r#"{"max_tokens": 64, "messages": [{"role": "user", "content": "hi"}], "stream": true}"#;
    let got = text(call(&gate, asked("POST", ROUTE, Some(streamed), true)).await).await;
    let last = got.trim_end().rsplit("\n\n").next().unwrap();
    let data = last.strip_prefix("event: error\ndata: ").unwrap();
    let data: Value = serde_json::from_str(data).unwrap();
    assert_eq!(data["type"], "error");
    assert_eq!(data["error"]["type"], "api_error");
    let message = data["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("could not reach llama-server for model m: "),
        "{message}"
    );
    assert!(got.starts_with(&stream_of(&cut)), "{got}");
}

#[tokio::test]
async fn s4_8_s8_8_the_model_server_s_error_event_becomes_event_error() {
    let mut events = whole_stream();
    events.truncate(1);
    let mut stream = stream_of(&events);
    stream.push_str(
        "data: {\"error\":{\"code\":500,\"message\":\"boom\",\"type\":\"server_error\"}}\n\n",
    );
    let (port, _) = model_server(messages_server(stream)).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let streamed =
        r#"{"max_tokens": 64, "messages": [{"role": "user", "content": "hi"}], "stream": true}"#;
    let got = text(call(&gate, asked("POST", ROUTE, Some(streamed), true)).await).await;
    assert_eq!(
        got,
        format!(
            "{}event: error\ndata: {}\n\n",
            stream_of(&events),
            json!({"type": "error", "request_id": null, "error": {"type": "api_error", "message": "boom"}})
        )
    );
}

#[tokio::test]
async fn s4_8_s4_18_s5_4_errors_come_in_anthropic_s_shape() {
    let answer: Answer = Arc::new(|_, _, _| {
        json_reply(
            400,
            &json!({"error": {"code": 400, "message": "the request exceeds the available context size", "type": "exceed_context_size_error"}}),
        )
    });
    let (port, log) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port)), ("cold", None)], &[], &[]);
    let good =
        r#"{"model": "m", "max_tokens": 9, "messages": [{"role": "user", "content": "hi"}]}"#;
    for route in [ROUTE, COUNT] {
        assert_eq!(
            anthropic(call(&gate, asked("POST", route, Some(good), true)).await).await,
            (
                400,
                "invalid_request_error".to_owned(),
                "the request exceeds the available context size".to_owned()
            ),
            "{route}"
        );
    }
    assert_eq!(log.lock().unwrap().len(), 2);
    let cases = [
        (
            "{",
            400,
            "invalid_request_error",
            "request body is not valid JSON: ",
        ),
        (
            "[1]",
            400,
            "invalid_request_error",
            "request body must be a JSON object",
        ),
        (
            r#"{"model": "nope"}"#,
            404,
            "not_found_error",
            "The model `nope` does not exist.",
        ),
        (
            r#"{"model": "m", "messages": [{"role": "user", "content": "hi"}]}"#,
            400,
            "invalid_request_error",
            "max_tokens: required field is missing",
        ),
        (
            r#"{"model": "m"}"#,
            400,
            "invalid_request_error",
            "messages: required field is missing",
        ),
    ];
    for (body, status, kind, message) in cases {
        let (got, got_kind, got_message) =
            anthropic(call(&gate, asked("POST", ROUTE, Some(body), true)).await).await;
        assert_eq!((got, got_kind.as_str()), (status, kind), "{body}");
        assert!(got_message.starts_with(message), "{body}: {got_message}");
    }
    // Refused before anything was sent.
    assert_eq!(log.lock().unwrap().len(), 2);
    // A model that is not loaded: 503 with its `Retry-After` kept.
    let answer = call(
        &gate,
        asked(
            "POST",
            COUNT,
            Some(r#"{"model": "cold", "messages": []}"#),
            true,
        ),
    )
    .await;
    assert_eq!(answer.headers().get("retry-after").unwrap(), "5");
    assert_eq!(anthropic(answer).await.1, "api_error");
}

#[tokio::test]
async fn s4_7_s14_12_a_count_is_passed_on_with_no_picture_link() {
    let (port, log) = model_server(messages_server(String::new())).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = json!({"messages": [{"role": "user", "content": [
        {"type": "image", "source": {"type": "url", "url": "https://example.com/a.png"}}]}],
        "client_run_id": "r"});
    let answer = call(&gate, asked("POST", COUNT, Some(&body.to_string()), false)).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(text(answer).await, r#"{"input_tokens":7}"#);
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen[0].target, COUNT);
    let sent = seen[0].json();
    assert_eq!(sent["model"], "m");
    assert!(sent.get("client_run_id").is_none());
    assert_eq!(
        sent["messages"][0]["content"][0]["source"]["type"],
        "base64"
    );
    assert!(!seen[0].body.contains("example.com"));
    // Another scheme is refused, and nothing is sent.
    let body = json!({"messages": [{"role": "user", "content": [
        {"type": "image", "source": {"type": "url", "url": "http://example.com/a.png"}}]}]});
    let answer = call(&gate, asked("POST", COUNT, Some(&body.to_string()), true)).await;
    assert_eq!(
        anthropic(answer).await,
        (
            400,
            "invalid_request_error".to_owned(),
            "Unsupported image URL scheme ('http:'). Send the image over https, or as a base64 data URL.".to_owned()
        )
    );
    assert_eq!(log.lock().unwrap().len(), 1);
    // `/v1/messages` passes pictures through until feature 19 (ruling 3).
    let body = json!({"max_tokens": 5, "messages": [{"role": "user", "content": [
        {"type": "image", "source": {"type": "url", "url": "https://example.com/a.png"}}]}]});
    let answer = call(&gate, asked("POST", ROUTE, Some(&body.to_string()), true)).await;
    assert_eq!(answer.status(), 200);
    drop(answer);
    assert!(
        log.lock().unwrap()[1]
            .body
            .contains("https://example.com/a.png")
    );
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s4_19_s4_2_the_gateway_s_own_failures_on_every_serving_route() {
    let (port, log) = model_server(messages_server(String::new())).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let routes = [
        ("/v1/chat/completions", false),
        ("/v1/completions", false),
        ("/v1/responses", false),
        ("/tokenize", false),
        ("/detokenize", false),
        ("/v1/chat/completions/count_tokens", false),
        (ROUTE, true),
        (COUNT, true),
    ];
    let cases = [
        (
            "{",
            400,
            "malformed_request",
            "request body is not valid JSON: ",
        ),
        (
            "[1]",
            400,
            "malformed_request",
            "request body must be a JSON object",
        ),
        (
            r#"{"model": 5}"#,
            400,
            "malformed_request",
            "`model` must be a string",
        ),
        (
            r#"{"model": "nope"}"#,
            404,
            "model_not_found",
            "The model `nope` does not exist.",
        ),
    ];
    for (route, anthropic_shape) in routes {
        for (body, status, code, message) in cases {
            if route.ends_with("completions/count_tokens") && status == 404 {
                // The chat count uses only loaded models (S-4.5).
                continue;
            }
            let answer = call(&gate, asked("POST", route, Some(body), true)).await;
            assert_eq!(answer.status().as_u16(), status, "{route} {body}");
            let got: Value = serde_json::from_str(&text(answer).await).unwrap();
            if anthropic_shape {
                let kind = if status == 404 {
                    "not_found_error"
                } else {
                    "invalid_request_error"
                };
                assert_eq!(got["error"]["type"], kind, "{route} {body}");
            } else {
                assert_eq!(got["error"]["code"], code, "{route} {body}");
                assert_eq!(
                    got["error"]["type"], "invalid_request_error",
                    "{route} {body}"
                );
            }
            let got_message = got["error"]["message"].as_str().unwrap();
            assert!(
                got_message.starts_with(message),
                "{route} {body}: {got_message}"
            );
        }
    }
    assert!(
        log.lock().unwrap().is_empty(),
        "nothing reached the model server"
    );
}

#[tokio::test]
async fn s5_31_s5_7_s5_4_the_count_gets_the_moves_and_checks_before_it_is_sent() {
    let (port, log) = model_server(messages_server(String::new())).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = json!({"messages": [{"role": "system", "content": "Be brief."},
        {"role": "user", "content": "hi"}], "trim_context": true, "extra": 1});
    let answer = call(&gate, asked("POST", COUNT, Some(&body.to_string()), true)).await;
    assert_eq!(answer.status(), 200);
    drop(answer);
    assert_eq!(
        log.lock().unwrap()[0].body,
        r#"{"messages":[{"role":"user","content":"hi"}],"system":"Be brief.","model":"m"}"#
    );
    let broken = r#"{"messages": [{"role": "user", "content": 5}]}"#;
    let answer = call(&gate, asked("POST", COUNT, Some(broken), true)).await;
    assert_eq!(
        anthropic(answer).await.2,
        "messages.0.content: must be a string or a list"
    );
    assert_eq!(log.lock().unwrap().len(), 1);
}
