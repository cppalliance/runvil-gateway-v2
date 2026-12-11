//! Workshop's example server events hold exactly the keys C-9.3 lists, so
//! an event equal to one of them is one Workshop's decoder takes. Trimmed
//! from Vinnie's `stt/api/tests/it/realtime_fixtures*`.

use crate::speech::realtime::wire::fixture::fixture;
use serde_json::Map;
use serde_json::Value;
use std::collections::BTreeSet;
fn object<'a>(value: &'a Value, context: &str) -> &'a Map<String, Value> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("{context} is an object"))
}

fn assert_keys(value: &Value, expected: &[&str], context: &str) {
    let actual = object(value, context)
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let expected = expected.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(actual, expected, "{context} has exactly C-9.3's keys");
}

fn assert_text(value: &Value, context: &str) {
    assert!(
        value.as_str().is_some_and(|text| !text.is_empty()),
        "{context} is text"
    );
}

fn assert_session(session: &Value, context: &str) {
    assert_keys(
        session,
        &["audio", "id", "include", "object", "type"],
        context,
    );
    assert_text(&session["id"], context);
    assert_eq!(session["object"], "realtime.transcription_session");
    assert_eq!(session["type"], "transcription");
    let include = &session["include"];
    assert!(
        *include == Value::Array(Vec::new())
            || *include == serde_json::json!(["item.input_audio_transcription.hypothesis"]),
        "{context}.include is [] or the hypothesis"
    );
    assert_keys(&session["audio"], &["input"], context);
    let input = &session["audio"]["input"];
    assert_keys(
        input,
        &[
            "format",
            "noise_reduction",
            "transcription",
            "turn_detection",
        ],
        context,
    );
    assert!(input["noise_reduction"].is_null() && input["turn_detection"].is_null());
    assert_eq!(
        input["format"],
        serde_json::json!({"type": "audio/pcm", "rate": 24000})
    );
    assert_keys(&input["transcription"], &["model", "prompt"], context);
    assert_eq!(input["transcription"]["model"], "realtime-transcribe");
    assert!(input["transcription"]["prompt"].is_string());
}

/// `error` inside an `error` or `failed` event: `type`, `code`, `message`,
/// an optional `param` and (`error` events only) an optional `event_id`.
fn assert_error_object(error: &Value, event_id_allowed: bool, context: &str) {
    for field in ["type", "code", "message"] {
        assert_text(&error[field], context);
    }
    for (field, value) in object(error, context) {
        match field.as_str() {
            "type" | "code" | "message" => {}
            "param" => assert!(value.is_null() || value.is_string(), "{context}.param"),
            "event_id" if event_id_allowed => {
                assert!(value.is_null() || value.is_string(), "{context}.event_id");
            }
            other => panic!("{context} has the key {other}"),
        }
    }
}

/// Asserts that `event` has exactly the keys C-9.3 lists for its type.
fn assert_server_event(event: &Value, context: &str) {
    assert_text(&event["event_id"], context);
    let keys: &[&str] = match event["type"].as_str().unwrap_or_default() {
        "session.created" | "session.updated" => &["event_id", "session", "type"],
        "input_audio_buffer.committed" => &["event_id", "item_id", "previous_item_id", "type"],
        "input_audio_buffer.cleared" => &["event_id", "type"],
        "conversation.item.created" => &["event_id", "item", "previous_item_id", "type"],
        "conversation.item.input_audio_transcription.delta" => {
            &["content_index", "delta", "event_id", "item_id", "type"]
        }
        "conversation.item.input_audio_transcription.hypothesis" => &[
            "agreed",
            "audio_end_ms",
            "audio_start_ms",
            "content_index",
            "event_id",
            "finalized",
            "item_id",
            "revision",
            "tentative",
            "transcript",
            "type",
        ],
        "conversation.item.input_audio_transcription.completed" => &[
            "content_index",
            "event_id",
            "item_id",
            "transcript",
            "type",
            "usage",
        ],
        "conversation.item.input_audio_transcription.failed" => {
            &["content_index", "error", "event_id", "item_id", "type"]
        }
        "error" => &["error", "event_id", "type"],
        other => panic!("{context} has the type {other}, which C-9.3 does not list"),
    };
    assert_keys(event, keys, context);
    if let Some(index) = event.get("content_index") {
        assert_eq!(index, 0, "{context}.content_index");
    }
    if let Some(previous) = event.get("previous_item_id") {
        assert!(previous.is_null() || previous.is_string(), "{context}");
    }
    if let Some(session) = event.get("session") {
        assert_session(session, context);
    }
    if let Some(item) = event.get("item") {
        assert_keys(item, &["content", "id", "role", "status", "type"], context);
        assert_text(&item["id"], context);
        assert_eq!(item["type"], "message");
        assert_eq!(item["status"], "completed");
        assert_eq!(item["role"], "user");
        assert_eq!(
            item["content"],
            serde_json::json!([{"type": "input_audio", "transcript": null}])
        );
    }
    if let Some(usage) = event.get("usage") {
        assert_keys(usage, &["seconds", "type"], context);
        assert_eq!(usage["type"], "duration");
        assert!(
            usage["seconds"]
                .as_f64()
                .is_some_and(|seconds| seconds >= 0.0)
        );
    }
    if event.get("revision").is_some() {
        let parts = ["finalized", "agreed", "tentative"]
            .map(|field| {
                event[field]
                    .as_str()
                    .unwrap_or_else(|| panic!("{context}.{field}"))
            })
            .concat();
        assert_eq!(event["transcript"], parts, "{context}.transcript");
        assert!(event["revision"].as_u64().is_some());
        let start = event["audio_start_ms"].as_u64().expect("start");
        let end = event["audio_end_ms"].as_u64().expect("end");
        assert!(start <= end, "{context}: start <= end");
    }
    if let Some(error) = event.get("error") {
        assert_error_object(error, event["type"] == "error", context);
    }
}

#[test]
fn c9_3_workshops_example_events_hold_exactly_the_listed_keys() {
    let servers = fixture("server-events.json");
    for (case, event) in object(&servers, "server-events.json") {
        assert_server_event(event, case);
    }
    let sessions = fixture("effective-sessions.json");
    for (case, session) in object(&sessions, "effective-sessions.json") {
        assert_session(session, case);
    }
    let invalid = fixture("invalid-sequences.json");
    for (case, sequence) in object(&invalid, "invalid-sequences.json") {
        assert_server_event(&sequence["expected_error"], case);
    }
    let valid = fixture("valid-sequences.json");
    for (case, sequence) in object(&valid, "valid-sequences.json") {
        for entry in sequence["events"].as_array().expect("events") {
            if entry["direction"] == "server" {
                assert_server_event(&entry["message"], case);
            }
        }
    }
}
