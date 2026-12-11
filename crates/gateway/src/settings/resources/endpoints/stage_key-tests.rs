//! S-16.27, E-3.5: a key that may not send keys connects a provider with
//! its key `missing`, and is refused when it sends one.

use super::Given;
use super::KeyNow;
use super::connect;
use super::connect_body;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// What a stage key gives a connect of `id`, its current key `key`.
fn stage_key<'a>(id: &'a str, disk: &'a Map<String, Value>, key: KeyNow) -> Given<'a> {
    Given {
        id,
        disk,
        key,
        sheet: None,
        keys_allowed: false,
    }
}

#[test]
fn s16_27_e3_5_a_stage_key_connects_without_a_key_and_never_with_one() {
    let disk = object(json!({"endpoint": [
        {"id": "remote", "base_url": "https://api.example.com/v1", "api_key": "***"}
    ]}));
    let models = json!({"models": [{"upstream": "m", "context": 8192}]});
    // A new connection with no key: staged, its key missing.
    let mut doc = disk.clone();
    let sent = connect_body(&object(models.clone())).unwrap();
    connect(&mut doc, sent, &stage_key("openai", &disk, KeyNow::Missing)).unwrap();
    let added = &doc["endpoint"][1];
    assert_eq!(added["id"], "openai");
    assert!(added.get("api_key").is_none(), "{added}");
    // A new address for an existing connection, which clears its key.
    let mut doc = disk.clone();
    let moved = json!({"base_url": "https://proxy.example/v1"});
    let sent = connect_body(&object(moved)).unwrap();
    connect(&mut doc, sent, &stage_key("remote", &disk, KeyNow::Set)).unwrap();
    assert_eq!(doc["endpoint"][0]["base_url"], "https://proxy.example/v1");
    // A key that can't be read is kept as it is.
    let mut doc = disk.clone();
    let sent = connect_body(&object(models)).unwrap();
    connect(&mut doc, sent, &stage_key("remote", &disk, KeyNow::Reenter)).unwrap();
    // Key text: 403, nothing changed.
    let mut doc = disk.clone();
    let with_key = json!({"api_key": "sk-from-an-agent", "models": ["m"]});
    let sent = connect_body(&object(with_key)).unwrap();
    let refused =
        connect(&mut doc, sent, &stage_key("openai", &disk, KeyNow::Missing)).unwrap_err();
    assert_eq!(refused.status().as_u16(), 403);
    assert_eq!(refused.code(), "api_key_scope_refused");
    let object = refused.object();
    assert_eq!(
        object["message"],
        "Keys can't be sent with this API key: the owner enters keys on the Settings page."
    );
    assert_eq!(object["errors"][0]["pointer"], "/api_key");
    assert_eq!(doc, disk);
}

#[test]
fn s16_27_e3_5_a_stage_key_may_send_stars_a_reference_or_null() {
    let disk = object(json!({"endpoint": [
        {"id": "remote", "base_url": "https://api.example.com/v1", "api_key": "***"}
    ]}));
    for (sent, written) in [
        (json!("***"), Some(json!("***"))),
        (json!("${REMOTE_KEY}"), Some(json!("${REMOTE_KEY}"))),
        (Value::Null, Some(json!("***"))),
    ] {
        let mut doc = disk.clone();
        let body = json!({"api_key": sent, "models": [{"upstream": "m", "context": 8192}]});
        let body = connect_body(&object(body)).unwrap();
        let done = connect(&mut doc, body, &stage_key("remote", &disk, KeyNow::Set));
        assert!(done.is_ok(), "{sent}: {done:?}");
        assert_eq!(
            doc["endpoint"][0].get("api_key").cloned(),
            written,
            "{sent}"
        );
    }
}
