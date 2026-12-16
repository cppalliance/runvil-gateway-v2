//! E-1.10: one connection changed by a merge patch on the settings as
//! `GET /admin/config` shows them (decision 467), and how it differs from
//! what runs (E-1.6).

use super::Detail;
use super::EndpointView;
use super::ModelView;
use super::change;
use super::detail;
use super::pending_of;
use crate::settings::resources::named::Pending;
use crate::settings::stage::review::Change;
use crate::settings::view::Status;
use crate::settings::view::entries::Applies;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// The settings with a connection at Anthropic and one on this computer
/// (written by hand), as `GET /admin/config` shows them.
fn config() -> Map<String, Value> {
    object(json!({
        "config-version": 0,
        "endpoint": [
            {"id": "claude", "protocol": "anthropic", "base_url": "https://api.anthropic.com/v1",
             "api_key": "***", "headers": {"X-Team": "***", "X-Old": "***"}},
            {"id": "home", "base_url": "http://127.0.0.1:11434/v1"}
        ],
        "model": [{"name": "claude/sonnet", "context": 1, "endpoints": ["claude"]}]
    }))
}

/// A refusal's status, code, message and first pointer.
fn refused(error: &crate::http::error::ApiError) -> (u16, &'static str, String, String) {
    let object = error.object();
    (
        error.status().as_u16(),
        error.code(),
        object["message"].as_str().unwrap().to_owned(),
        object["errors"][0]["pointer"].as_str().unwrap().to_owned(),
    )
}

#[test]
fn e1_10_a_merge_patch_changes_some_keys_of_one_connection() {
    let mut doc = config();
    let patch = object(json!({"headers": {"X-Old": null, "X-New": "yes"},
                              "api_key": "sk-ant-new-key-1234", "id": "claude"}));
    assert_eq!(change(&mut doc, "claude", &patch, &config()).unwrap(), 0);
    assert_eq!(
        doc["endpoint"][0],
        json!({"id": "claude", "protocol": "anthropic", "base_url": "https://api.anthropic.com/v1",
               "api_key": "sk-ant-new-key-1234", "headers": {"X-Team": "***", "X-New": "yes"}})
    );
    assert_eq!(
        doc["endpoint"][1],
        config()["endpoint"][1],
        "the other kept"
    );
    assert_eq!(doc["model"], config()["model"], "its models kept");
    // A new address is written with spaces trimmed; the staging then
    // clears the key (D-78).
    let mut doc = config();
    let patch = object(json!({"base_url": " https://proxy.example/v1 ", "protocol": "openai"}));
    assert_eq!(change(&mut doc, "claude", &patch, &config()).unwrap(), 0);
    assert_eq!(doc["endpoint"][0]["base_url"], "https://proxy.example/v1");
    assert_eq!(doc["endpoint"][0]["protocol"], "openai");
    assert_eq!(doc["endpoint"][0]["api_key"], "***");
    // The hand-written address on this computer, left as it is, passes.
    let mut doc = config();
    let patch = object(json!({"base_url": "http://127.0.0.1:11434/v1/", "headers": {"A": "b"}}));
    assert_eq!(change(&mut doc, "home", &patch, &config()).unwrap(), 1);
}

#[test]
fn e1_10_s16_24_s16_28_the_refusals_point_into_the_patch() {
    let patch = object(json!({"id": "other"}));
    let (status, code, message, pointer) =
        refused(&change(&mut config(), "claude", &patch, &config()).unwrap_err());
    assert_eq!(
        (status, code, pointer.as_str()),
        (400, "malformed_request", "/id")
    );
    assert!(message.contains("cannot be changed"), "{message}");
    let patch = object(json!({"id": null}));
    let error = change(&mut config(), "claude", &patch, &config()).unwrap_err();
    assert_eq!(refused(&error).3, "/id");
    // S-16.24 from a route: 400 with its reason.
    for (address, reason) in [
        (
            "http://192.168.1.10:1234/v1",
            "is on this computer or the home network",
        ),
        ("http://169.254.169.254/v1", "cloud metadata"),
        ("ftp://x.example", "must start with http:// or https://"),
    ] {
        let patch = object(json!({"base_url": address}));
        let (status, code, message, pointer) =
            refused(&change(&mut config(), "claude", &patch, &config()).unwrap_err());
        assert_eq!((status, code), (400, "malformed_request"), "{address}");
        assert_eq!(pointer, "/base_url");
        assert!(
            message.starts_with("endpoint \"claude\".base_url: "),
            "{message}"
        );
        assert!(message.contains(reason), "{message}");
    }
    // This computer's address of another connection is not this one's.
    let patch = object(json!({"base_url": "http://127.0.0.1:11434/v1"}));
    let error = change(&mut config(), "claude", &patch, &config()).unwrap_err();
    assert_eq!(refused(&error).3, "/base_url");
    // No such connection (the staged edit, else the file).
    let error = change(&mut config(), "nope", &object(json!({})), &config()).unwrap_err();
    assert_eq!(
        (error.status().as_u16(), error.code()),
        (404, "endpoint_not_found")
    );
}

/// A connection as the routes show it.
fn shown(base_url: &str, models: &[&str]) -> Detail {
    Detail {
        view: EndpointView {
            id: "claude".to_owned(),
            protocol: "anthropic".to_owned(),
            base_url: base_url.to_owned(),
            status: Status::Set,
            hint: Some("sk-…1234".to_owned()),
            models: models
                .iter()
                .map(|name| ModelView {
                    name: (*name).to_owned(),
                    upstream: (*name).to_owned(),
                })
                .collect(),
        },
        headers: Map::new(),
    }
}

#[test]
fn e1_10_e1_6_pending_says_how_the_connection_differs_from_what_runs() {
    let staged = shown("https://a.example/v1", &["claude/a"]);
    assert_eq!(
        pending_of("claude", &staged, None, &[]),
        Some(Pending::Added)
    );
    assert_eq!(pending_of("claude", &staged, Some(&staged), &[]), None);
    let row = |path: &str| Change::new(path, (json!(1), json!(2)), Applies::Apply, false);
    let rows = [row("endpoint.claude.base_url")];
    assert_eq!(
        pending_of("claude", &staged, Some(&staged), &rows),
        Some(Pending::Changed)
    );
    let rows = [row("endpoint.other.base_url"), row("model.claude/b")];
    assert_eq!(pending_of("claude", &staged, Some(&staged), &rows), None);
    // A model added to it or taken from it changes it.
    let more = shown("https://a.example/v1", &["claude/a", "claude/b"]);
    assert_eq!(
        pending_of("claude", &more, Some(&staged), &[]),
        Some(Pending::Changed)
    );
}

#[test]
fn e1_10_s2_12_the_connection_shows_its_headers_hidden_and_no_key() {
    let doc = config();
    let shown = detail(&doc, "claude", (Status::Set, Some("sk-…1234".to_owned())));
    assert_eq!(
        serde_json::to_value(&shown).unwrap(),
        json!({"id": "claude", "protocol": "anthropic", "base_url": "https://api.anthropic.com/v1",
               "status": "set", "hint": "sk-…1234",
               "models": [{"name": "claude/sonnet", "upstream": "claude/sonnet"}],
               "headers": {"X-Team": "***", "X-Old": "***"}})
    );
    let home = detail(&doc, "home", (Status::Missing, None));
    assert_eq!(home.headers, Map::new());
}
