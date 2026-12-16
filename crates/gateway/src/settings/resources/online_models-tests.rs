//! E-1.9: `[[model]]` entries (the online models, S-16.2) added, replaced,
//! changed in part and removed on the settings as `GET /admin/config`
//! shows them, through the shared engine (E-1.6, decision 466).

use super::MODEL;
use super::drop_aliases;
use crate::settings::resources::named::Pending;
use crate::settings::resources::named::add;
use crate::settings::resources::named::listing;
use crate::settings::resources::named::one;
use crate::settings::resources::named::patch;
use crate::settings::resources::named::remove;
use crate::settings::resources::named::replace;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// The settings with a connection, two online models, a local model, a
/// live transcription model and aliases, as `GET /admin/config` shows them.
fn config() -> Map<String, Value> {
    object(json!({
        "config-version": 0,
        "endpoint": [{"id": "claude", "base_url": "https://api.anthropic.com/v1",
                      "protocol": "anthropic", "api_key": "***"}],
        "model": [
            {"name": "claude/sonnet", "upstream": "sonnet", "context": 200_000,
             "endpoints": ["claude"]},
            {"name": "claude/haiku", "context": 200_000, "endpoints": ["claude"]}
        ],
        "local_model": [{"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M"}],
        "stt_model": [{"name": "ears", "source": "acme/Ears"}],
        "alias": [
            {"name": "talk", "model": " claude/sonnet "},
            {"name": "local", "model": "chat"},
            {"name": "fast", "model": "claude/haiku"}
        ]
    }))
}

fn status(error: &crate::http::error::ApiError) -> (u16, &'static str) {
    (error.status().as_u16(), error.code())
}

#[test]
fn e1_9_post_adds_an_entry_and_refuses_a_name_any_model_entry_has() {
    let mut doc = config();
    let sent = object(json!({"name": "claude/opus", "context": 200_000, "endpoints": ["claude"]}));
    assert_eq!(add(&MODEL, &mut doc, sent.clone()).unwrap(), 2);
    assert_eq!(doc["model"][2], Value::Object(sent));
    // A name an online, local or transcription model has (decision 466).
    for used in ["claude/sonnet", "chat", "ears"] {
        let mut doc = config();
        let sent = object(json!({"name": used, "context": 1, "endpoints": ["claude"]}));
        let error = add(&MODEL, &mut doc, sent).unwrap_err();
        assert_eq!(status(&error), (409, "model_entry_exists"), "{used}");
        let object = error.object();
        assert_eq!(object["type"], "invalid_request_error");
        assert_eq!(object["errors"][0]["pointer"], "/name");
        assert_eq!(doc, config(), "nothing changed");
    }
    // Names are matched exactly: another letter case is another name.
    let mut doc = config();
    let sent = object(json!({"name": "Claude/Sonnet", "context": 1, "endpoints": ["claude"]}));
    assert_eq!(add(&MODEL, &mut doc, sent).unwrap(), 2);
    // An alias's name is the alias check's (422 at staging), not a 409.
    let mut doc = config();
    let sent = object(json!({"name": "talk", "context": 1, "endpoints": ["claude"]}));
    assert_eq!(add(&MODEL, &mut doc, sent).unwrap(), 2);
    // A first entry makes the list.
    let mut doc = object(json!({"config-version": 0}));
    let sent = object(json!({"name": "m", "context": 1, "endpoints": ["e"]}));
    assert_eq!(add(&MODEL, &mut doc, sent).unwrap(), 0);
}

#[test]
fn e1_9_put_and_patch_change_one_entry_never_renaming_it() {
    let mut doc = config();
    let sent = object(json!({"context": 100_000, "endpoints": ["claude"]}));
    assert_eq!(replace(&MODEL, &mut doc, "claude/haiku", sent).unwrap(), 1);
    assert_eq!(
        doc["model"][1],
        json!({"context": 100_000, "endpoints": ["claude"], "name": "claude/haiku"})
    );
    let changes = json!({"description": "Fast", "upstream": null});
    assert_eq!(
        patch(&MODEL, &mut doc, "claude/sonnet", &changes).unwrap(),
        0
    );
    assert_eq!(
        doc["model"][0],
        json!({"name": "claude/sonnet", "context": 200_000, "endpoints": ["claude"],
               "description": "Fast"})
    );
    for name in ["claude/SONNET", "nope", "chat"] {
        let error = patch(&MODEL, &mut config(), name, &json!({"context": 1})).unwrap_err();
        assert_eq!(status(&error), (404, "model_entry_not_found"), "{name}");
        let message = error.object()["message"].as_str().unwrap().to_owned();
        assert!(message.contains("online model"), "{message}");
    }
    let error = patch(
        &MODEL,
        &mut config(),
        "claude/sonnet",
        &json!({"name": "other"}),
    )
    .unwrap_err();
    assert_eq!(status(&error), (400, "malformed_request"));
    let message = error.object()["message"].as_str().unwrap().to_owned();
    assert!(message.contains("?name="), "{message}");
}

#[test]
fn e1_9_s16_28_removing_an_entry_removes_every_alias_pointing_at_it() {
    let mut doc = config();
    assert_eq!(
        remove(&MODEL, &mut doc, "claude/sonnet").unwrap(),
        "claude/sonnet"
    );
    assert_eq!(drop_aliases(&mut doc, "claude/sonnet"), ["talk"]);
    assert_eq!(
        doc["alias"],
        json!([{"name": "local", "model": "chat"}, {"name": "fast", "model": "claude/haiku"}])
    );
    // The connection is never touched (decision 466).
    assert_eq!(doc["endpoint"], config()["endpoint"]);
    assert_eq!(
        remove(&MODEL, &mut doc, "claude/haiku").unwrap(),
        "claude/haiku"
    );
    assert_eq!(drop_aliases(&mut doc, "claude/haiku"), ["fast"]);
    assert!(doc.get("model").is_none(), "an empty list goes");
    // Exactly the name (spaces trimmed): no alias for another case.
    let mut doc = config();
    assert!(drop_aliases(&mut doc, "Claude/Sonnet").is_empty());
    let mut doc = object(json!({"alias": [{"name": "a", "model": "m"}]}));
    assert_eq!(drop_aliases(&mut doc, "m"), ["a"]);
    assert!(doc.get("alias").is_none(), "an empty list goes");
    let error = remove(&MODEL, &mut config(), "chat").unwrap_err();
    assert_eq!(status(&error), (404, "model_entry_not_found"));
}

#[test]
fn e1_9_e1_6_reads_list_each_entry_with_how_it_differs_from_what_runs() {
    let running = config();
    let mut current = config();
    remove(&MODEL, &mut current, "claude/haiku").unwrap();
    let sent = object(json!({"name": "claude/opus", "context": 1, "endpoints": ["claude"]}));
    add(&MODEL, &mut current, sent).unwrap();
    let items = listing(&MODEL, &current, &running, &[]);
    let seen: Vec<(Value, Option<Pending>)> = items
        .iter()
        .map(|item| (item.entry["name"].clone(), item.pending))
        .collect();
    assert_eq!(
        seen,
        [
            (json!("claude/sonnet"), None),
            (json!("claude/opus"), Some(Pending::Added)),
            (json!("claude/haiku"), Some(Pending::Removed))
        ]
    );
    let (item, runs) = one(&MODEL, &current, &running, &[], "claude/haiku").unwrap();
    assert_eq!(item.pending, Some(Pending::Removed));
    assert_eq!(runs.unwrap()["name"], "claude/haiku");
    assert!(one(&MODEL, &current, &running, &[], "chat").is_none());
}
