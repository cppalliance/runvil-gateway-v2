use super::Monitor;
use gateway_platform::Secrets;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;
pub(crate) const CHAT: &str = "/v1/chat/completions";

pub(crate) fn body(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => panic!("not an object"),
    }
}

pub(crate) fn monitor() -> Arc<Monitor> {
    Arc::new(Monitor::new(true, Secrets::default()))
}

fn chat(content: &str) -> Map<String, Value> {
    body(json!({"model": "m", "messages": [{"role": "user", "content": content}]}))
}

#[test]
fn s21_14_off_records_nothing_new() {
    let monitor = monitor();
    drop(
        monitor
            .start(CHAT, &chat("one"), true, Instant::now())
            .unwrap(),
    );
    monitor.set_enabled(false);
    assert!(
        monitor
            .start(CHAT, &chat("two"), true, Instant::now())
            .is_none()
    );
    // The rows already kept stay readable.
    assert_eq!(monitor.entries().len(), 1);
    monitor.set_enabled(true);
    assert!(
        monitor
            .start(CHAT, &chat("three"), true, Instant::now())
            .is_some()
    );
}

#[test]
fn s21_15_row_fields_and_previews_357_dots() {
    let monitor = monitor();
    let long = "a".repeat(400);
    let recording = monitor
        .start(CHAT, &chat(&long), false, Instant::now())
        .unwrap();
    let id = recording.id();
    assert_eq!(id.len(), 36, "{id}");
    assert!(id.starts_with("mon-"), "{id}");
    assert!(
        id[4..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{id}"
    );
    let (entry, local) = monitor.entries().remove(0);
    assert_eq!(local, None);
    let shown = serde_json::to_value(&entry).unwrap();
    let mut keys: Vec<&str> = shown
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "completion_tokens",
            "decode_ms",
            "duration_ms",
            "error",
            "finished_at",
            "first_token_ms",
            "id",
            "kind",
            "method",
            "model",
            "prompt_preview",
            "prompt_tokens",
            "prompt_tokens_per_second",
            "prompt_truncated",
            "reply_preview",
            "reply_truncated",
            "route",
            "started_at",
            "status",
            "stop_reason",
            "tokens_per_second",
            "total_tokens",
            "updated_at",
            "with_key",
        ]
    );
    assert_eq!(shown["id"], id.as_str());
    assert_eq!(shown["route"], CHAT);
    assert_eq!(shown["method"], "POST");
    assert_eq!(shown["model"], "m");
    assert_eq!(shown["with_key"], false);
    assert_eq!(shown["kind"], "request");
    assert_eq!(shown["status"], "running");
    assert_eq!(shown["finished_at"], Value::Null);
    assert!(shown["started_at"].as_f64().unwrap() > 1.7e9);
    let preview = shown["prompt_preview"].as_str().unwrap();
    assert_eq!(preview.chars().count(), 360);
    assert_eq!(preview, format!("user: {}...", "a".repeat(351)));
    assert_eq!(shown["prompt_truncated"], true);
    assert_eq!(shown["reply_preview"], "");
    assert_eq!(shown["reply_truncated"], false);
    for none in [
        "prompt_tokens",
        "total_tokens",
        "tokens_per_second",
        "first_token_ms",
        "stop_reason",
        "error",
    ] {
        assert_eq!(shown[none], Value::Null, "{none}");
    }
    // A short prompt is whole; a model that is not text is null; ids differ.
    let short = monitor
        .start(
            CHAT,
            &body(json!({"model": 7, "messages": [{"role": "user", "content": "hi"}]})),
            true,
            Instant::now(),
        )
        .unwrap();
    assert_ne!(short.id(), id);
    let (entry, _) = monitor.entries().remove(0);
    assert_eq!(entry.prompt_preview, "user: hi");
    assert!(!entry.prompt_truncated);
    assert_eq!(entry.model, None);
    assert!(entry.with_key);
}

#[test]
fn s21_23_clear_keeps_running_rows() {
    let monitor = monitor();
    let running = monitor
        .start(CHAT, &chat("running"), true, Instant::now())
        .unwrap();
    drop(
        monitor
            .start(CHAT, &chat("done"), true, Instant::now())
            .unwrap(),
    );
    assert_eq!(monitor.entries().len(), 2);
    monitor.clear();
    let left = monitor.entries();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].0.id, running.id());
    // Still recorded to its end.
    drop(running);
    assert_eq!(monitor.entries()[0].0.status, super::Status::Cancelled);
}
