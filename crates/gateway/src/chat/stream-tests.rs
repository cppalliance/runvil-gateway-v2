use super::super::limits::Clock;
use super::super::limits::Limits;
use super::Events;
use super::Piece;
use super::Splitter;
use super::contract_error;
use super::data;
use super::error_event;
use axum::body::Bytes;
use serde_json::Value;
use serde_json::json;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
#[test]
fn s8_1_events_split_at_blank_lines_of_either_kind() {
    let mut splitter = Splitter::default();
    assert_eq!(splitter.push(b"data: 1\n\ndata: 2").unwrap().len(), 1);
    assert!(!splitter.is_empty());
    let events = splitter.push(b"\r\n\r\n: c\n\nda").unwrap();
    assert_eq!(
        events,
        vec![b"data: 2\r\n\r\n".to_vec(), b": c\n\n".to_vec()]
    );
    assert_eq!(splitter.take(), b"da");
    assert!(splitter.is_empty());
    assert_eq!(
        data(b"event: x\ndata: a\ndata:b\n\n").as_deref(),
        Some("a\nb")
    );
    assert_eq!(data(b": comment\n\n"), None);
}

#[test]
fn s8_8_the_model_servers_error_object_gets_the_contracts_type_and_code() {
    let context = contract_error(&json!({
        "code": 400, "message": "the request exceeds the available context size",
        "type": "exceed_context_size_error", "n_prompt_tokens": 5000, "n_ctx": 4096,
    }));
    assert_eq!(
        serde_json::to_string(&context).unwrap(),
        r#"{"code":"upstream_client_error","message":"the request exceeds the available context size","type":"invalid_request_error","n_prompt_tokens":5000,"n_ctx":4096}"#
    );
    let kinds = |error: Value| {
        let out = contract_error(&error);
        (out["type"].clone(), out["code"].clone())
    };
    assert_eq!(
        kinds(json!({"code": 429, "message": "busy"})),
        (json!("rate_limit_error"), json!("upstream_rate_limited"))
    );
    // D-112: 401 and 403 are authentication errors, as in a plain answer.
    for status in [401, 403] {
        assert_eq!(
            kinds(json!({"code": status, "message": "no", "type": "invalid_request_error"})),
            (
                json!("authentication_error"),
                json!("upstream_client_error")
            ),
            "{status}"
        );
    }
    assert_eq!(
        kinds(json!({"code": 500, "message": "x", "type": "invalid_request_error"})),
        (json!("server_error"), json!("upstream_error"))
    );
    assert_eq!(
        kinds(json!({"message": "x", "type": "invalid_request_error"})),
        (
            json!("invalid_request_error"),
            json!("upstream_client_error")
        )
    );
    assert_eq!(
        kinds(json!({"message": "x", "type": "server_error"})),
        (json!("server_error"), json!("upstream_error"))
    );
    assert_eq!(
        contract_error(&json!("plain words"))["message"],
        "plain words"
    );
}

#[test]
fn s8_8_an_error_event_keeps_its_other_lines_and_non_json_passes() {
    let event =
        b"event: error\ndata: {\"error\":{\"code\":503,\"message\":\"Loading model\"},\"x\":1}\n\n";
    let data_text = data(event).unwrap();
    let out = String::from_utf8(error_event(event, &data_text).unwrap()).unwrap();
    assert_eq!(
        out,
        "event: error\ndata: {\"error\":{\"code\":\"upstream_error\",\"message\":\"Loading model\",\"type\":\"server_error\"},\"x\":1}\n\n"
    );
    assert_eq!(error_event(b"data: oops\n\n", "oops"), None);
    assert_eq!(error_event(b"data: {\"a\":1}\n\n", "{\"a\":1}"), None);
}

/// Feeds `pieces` (each after `pause`) to a relayed stream with a
/// keep-alive of `keepalive` and collects what it sends.
async fn relay(pieces: Vec<(Duration, Piece)>, keepalive: Duration) -> String {
    let (sender, receiver) = mpsc::channel(16);
    tokio::spawn(async move {
        for (pause, piece) in pieces {
            tokio::time::sleep(pause).await;
            if sender.send(piece).await.is_err() {
                return;
            }
        }
    });
    let limits = Limits {
        keepalive,
        first_word: None,
        stall: Duration::from_secs(120),
    };
    let mut events = Events::new(
        receiver,
        Clock::start(limits, Instant::now()),
        "llama-server for model m",
        super::Shape::Chat,
    );
    let mut out = Vec::new();
    while let Some(bytes) = events.next().await {
        out.extend_from_slice(&bytes);
    }
    String::from_utf8(out).unwrap()
}

pub(super) fn bytes(text: &'static str) -> Piece {
    Piece::Bytes(Bytes::from_static(text.as_bytes()))
}

pub(super) const NOW: Duration = Duration::ZERO;

#[tokio::test]
async fn a_whole_stream_passes_unchanged() {
    let stream = "data: {\"a\":1}\n\ndata: {\"b\":2}\n\ndata: [DONE]\n\n";
    let out = relay(
        vec![(NOW, bytes(stream)), (NOW, Piece::End)],
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(out, stream);
}

#[tokio::test]
async fn s8_1_keep_alives_go_only_between_events_while_the_model_server_is_silent() {
    let keepalive = Duration::from_millis(100);
    let out = relay(
        vec![
            (NOW, bytes("data: {\"a\":1}\n\ndata: {\"b\"")),
            (Duration::from_millis(350), bytes(":2}\n\n")),
            (Duration::from_millis(350), bytes("data: [DONE]\n\n")),
            (NOW, Piece::End),
        ],
        keepalive,
    )
    .await;
    // Held in the middle of an event: nothing added there.
    let (first, rest) = out.split_once("data: {\"b\":2}\n\n").unwrap();
    assert_eq!(first, "data: {\"a\":1}\n\n");
    // Silent between events: keep-alives.
    let between = rest.strip_suffix("data: [DONE]\n\n").unwrap();
    assert!(between.len() >= ": keep-alive\n\n".len() * 2, "{out:?}");
    assert_eq!(between.replace(": keep-alive\n\n", ""), "", "{out:?}");
}

#[tokio::test]
async fn s8_1_keep_alives_are_sent_before_the_first_event_too() {
    let out = relay(
        vec![
            (Duration::from_millis(250), bytes("data: [DONE]\n\n")),
            (NOW, Piece::End),
        ],
        Duration::from_millis(100),
    )
    .await;
    assert!(out.starts_with(": keep-alive\n\n"), "{out:?}");
    assert!(out.ends_with("\n\ndata: [DONE]\n\n"), "{out:?}");
}

#[tokio::test]
async fn s8_7_a_broken_stream_ends_with_one_transport_error_event() {
    let out = relay(
        vec![
            (NOW, bytes("data: {\"a\":1}\n\ndata: {\"half")),
            (NOW, Piece::Broke("connection reset".to_owned())),
        ],
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(
        out,
        "data: {\"a\":1}\n\ndata: {\"error\":{\"message\":\"could not reach llama-server for model m: connection reset\",\"type\":\"server_error\",\"code\":\"upstream_transport\"}}\n\n"
    );
}

#[tokio::test]
async fn s8_7_a_stream_ending_without_done_gets_the_error_event_after_a_blank_line() {
    let out = relay(
        vec![
            (NOW, bytes("data: {\"a\":1}\n\ndata: {\"b\":2}")),
            (NOW, Piece::End),
        ],
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(
        out,
        "data: {\"a\":1}\n\ndata: {\"b\":2}\n\ndata: {\"error\":{\"message\":\"could not reach llama-server for model m: its reply ended without data: [DONE]\",\"type\":\"server_error\",\"code\":\"upstream_transport\"}}\n\n"
    );
    // [DONE] without its blank line is still the end.
    let out = relay(
        vec![(NOW, bytes("data: [DONE]")), (NOW, Piece::End)],
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(out, "data: [DONE]");
}

#[tokio::test]
async fn s8_8_the_model_servers_error_event_ends_the_stream_without_done() {
    let out = relay(
        vec![
            (NOW, bytes("data: {\"a\":1}\n\ndata: {\"error\":{\"code\":400,\"message\":\"too long\",\"type\":\"exceed_context_size_error\"}}\n\ndata: {\"late\":1}\n\n")),
            (NOW, Piece::End),
        ],
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(
        out,
        "data: {\"a\":1}\n\ndata: {\"error\":{\"code\":\"upstream_client_error\",\"message\":\"too long\",\"type\":\"invalid_request_error\"}}\n\n"
    );
}

#[tokio::test]
async fn s8_7_nothing_is_added_after_done_when_the_connection_then_breaks() {
    let out = relay(
        vec![
            (NOW, bytes("data: {\"a\":1}\n\ndata: [DONE]\n\n")),
            (NOW, Piece::Broke("connection reset".to_owned())),
        ],
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(out, "data: {\"a\":1}\n\ndata: [DONE]\n\n");
}

#[test]
fn cr_delimited_sse_events_preserve_line_breaks_across_completions_messages_and_errors() {
    use super::Shape;

    let raw = b"data: {\"id\":\"chatcmpl-1\",\"choices\":[{\"text\":\"hi\"}],\"usage\":{\"total_tokens\":1}}\r\r";
    let rewritten = Shape::Completions { usage: false }
        .event(raw.to_vec())
        .unwrap();
    assert_eq!(
        String::from_utf8(rewritten).unwrap(),
        "data: {\"id\":\"cmpl-1\",\"choices\":[{\"text\":\"hi\"}]}\r\r"
    );

    assert!(Shape::Messages.ends(b"event: message_stop\rdata: {}\r\r"));
    let err = error_event(
        b"id: 7\rdata: {\"error\":{\"message\":\"bad\",\"code\":400}}\r\r",
        "{\"error\":{\"message\":\"bad\",\"code\":400}}",
    )
    .unwrap();
    let err_str = String::from_utf8(err).unwrap();
    assert!(err_str.starts_with("id: 7\ndata: "), "{err_str:?}");
    assert!(err_str.ends_with("\n\n"), "{err_str:?}");
}
