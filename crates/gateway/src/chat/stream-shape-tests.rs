use super::Ids;
use super::Shape;
use super::old_ids;
use crate::http::error::ApiError;
use serde_json::Value;
use serde_json::json;
fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn s4_4_chat_ids_become_old_style_ids_across_pieces() {
    assert_eq!(
        text(&old_ids(
            br#"{"id":"chatcmpl-1","x":{"id": "chatcmpl-2"},"y":"chatcmpl-3"}"#
        )),
        r#"{"id":"cmpl-1","x":{"id":"cmpl-2"},"y":"chatcmpl-3"}"#
    );
    let whole = br#"{"id": "chatcmpl-77","object":"text_completion"}"#;
    for size in 1..whole.len() {
        let mut ids = Ids::default();
        let mut out = Vec::new();
        for piece in whole.chunks(size) {
            out.extend(ids.push(piece));
        }
        out.extend(ids.end());
        assert_eq!(
            text(&out),
            r#"{"id":"cmpl-77","object":"text_completion"}"#,
            "{size}"
        );
    }
    // A piece that only looks like the start of an id is sent at the end.
    let mut ids = Ids::default();
    assert_eq!(text(&ids.push(br#"{"id":"chat"#)), "{");
    assert_eq!(text(&ids.end()), r#""id":"chat"#);
}

#[test]
fn s4_4_a_stream_s_usage_goes_unless_it_was_asked_for() {
    let shape = Shape::Completions { usage: false };
    let event = |data: Value| format!("data: {data}\n\n").into_bytes();
    let last =
        event(json!({"id": "chatcmpl-1", "choices": [{"text": ""}], "usage": {"total_tokens": 3}}));
    assert_eq!(
        text(&shape.event(last.clone()).unwrap()),
        "data: {\"id\":\"cmpl-1\",\"choices\":[{\"text\":\"\"}]}\n\n"
    );
    let usage_only =
        event(json!({"id": "chatcmpl-1", "choices": [], "usage": {"total_tokens": 3}}));
    assert_eq!(shape.event(usage_only.clone()), None);
    // `usage: null` stays; other lines keep their places, `\r\n` included.
    let null =
        b"id: 4\r\ndata: {\"id\":\"chatcmpl-1\",\"usage\":null,\"choices\":[]}\r\n\r\n".to_vec();
    assert_eq!(
        text(&shape.event(null).unwrap()),
        "id: 4\r\ndata: {\"id\":\"cmpl-1\",\"usage\":null,\"choices\":[]}\r\n\r\n"
    );
    assert_eq!(
        shape.event(b"data: [DONE]\n\n".to_vec()).unwrap(),
        b"data: [DONE]\n\n"
    );
    assert_eq!(shape.event(b": keep\n\n".to_vec()).unwrap(), b": keep\n\n");
    // Asked for: only the ids change.
    let asked = Shape::Completions { usage: true };
    assert!(text(&asked.event(usage_only).unwrap()).contains("\"usage\""));
    assert!(text(&asked.event(last).unwrap()).starts_with("data: {\"id\":\"cmpl-1\""));
    // Other routes pass every event as it came.
    let chat = event(json!({"id": "chatcmpl-1", "choices": [], "usage": {}}));
    assert_eq!(Shape::Chat.event(chat.clone()).unwrap(), chat);
    assert!(Shape::Completions { usage: false }.changes_plain());
    assert!(!Shape::Responses.changes_plain());
}

#[test]
fn s8_2_an_early_stream_s_error_event_is_the_route_s_own() {
    let error = ApiError::malformed("no good");
    let joined =
        |pieces: Vec<axum::body::Bytes>| pieces.iter().map(|piece| text(piece)).collect::<String>();
    let chat = joined(Shape::Chat.early_error(&error));
    assert_eq!(
        chat,
        format!(
            "data: {}\n\ndata: [DONE]\n\n",
            json!({"error": error.object()})
        )
    );
    assert_eq!(
        joined(Shape::Completions { usage: false }.early_error(&error)),
        chat
    );
    assert_eq!(
        joined(Shape::Responses.early_error(&error)),
        "event: response.failed\ndata: {\"type\":\"response.failed\",\"response\":{\"status\":\"failed\",\"error\":{\"code\":\"malformed_request\",\"message\":\"no good\"}}}\n\n"
    );
}

#[test]
fn s8_7_a_responses_stream_also_ends_well_at_its_own_ending_events() {
    for ending in [
        "response.completed",
        "response.incomplete",
        "response.failed",
    ] {
        let named = format!("event: {ending}\ndata: {{}}\n\n");
        assert!(Shape::Responses.ends(named.as_bytes()), "{ending}");
        let typed = format!("data: {{\"type\": \"{ending}\"}}\n\n");
        assert!(Shape::Responses.ends(typed.as_bytes()), "{ending}");
        assert!(!Shape::Chat.ends(named.as_bytes()));
    }
    assert!(!Shape::Responses.ends(b"event: response.output_text.delta\ndata: {}\n\n"));
    assert!(!Shape::Responses.ends(b"data: {\"type\": \"response.created\"}\n\n"));
}

#[test]
fn s4_4_only_a_200_reply_is_changed() {
    let completions = Shape::Completions { usage: false };
    assert_eq!(completions.for_status(200), completions);
    for status in [201, 204, 299] {
        assert_eq!(completions.for_status(status), Shape::Chat, "{status}");
    }
    assert_eq!(Shape::Responses.for_status(201), Shape::Responses);
}
