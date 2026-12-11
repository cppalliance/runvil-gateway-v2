//! E-1.7: one settings section changed whole or in part, and read with
//! each setting's entry and its staged value.

use super::SECTIONS;
use super::entries;
use super::known;
use super::patch;
use super::pointer;
use super::replace;
use crate::settings::stage::review::Change;
use crate::settings::view::entries::Applies;
use crate::settings::view::entries::Entry;
use crate::settings::view::entries::Source;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// The settings as `GET /admin/config` shows a file.
fn config() -> Map<String, Value> {
    object(json!({
        "config-version": 0,
        "server": {"bind": "127.0.0.1:0", "api_key": "***", "lan_port": 9000},
        "local": {"max_loaded_models": 1, "cache_dir": "D:/runvil", "llama_backend": "cuda"},
        "tools": {"web_search": {"provider": "brave", "api_key": "***", "max_count": 5}}
    }))
}

#[test]
fn e1_7_the_sections_and_an_unknown_one() {
    assert_eq!(
        SECTIONS,
        [
            "server",
            "timeouts",
            "local",
            "downloads",
            "hf",
            "ui",
            "stt",
            "tools.web_search"
        ]
    );
    assert_eq!(known("tools.web_search").unwrap(), "tools.web_search");
    for wrong in ["tools", "web_search", "Server", "local_model", ""] {
        let error = known(wrong).unwrap_err();
        assert_eq!(error.status().as_u16(), 404);
        assert_eq!(error.code(), "settings_section_not_found");
        let object = error.object();
        let message = object["message"].as_str().unwrap();
        assert!(
            message.contains("server, timeouts, local, downloads, hf, ui, stt, tools.web_search"),
            "{message}"
        );
        assert_eq!(object["type"], "invalid_request_error");
    }
    assert_eq!(pointer("tools.web_search"), "/config/tools/web_search");
    assert_eq!(pointer("local"), "/config/local");
}

#[test]
fn e1_7_a_put_replaces_the_section_and_keeps_settings_only_a_hand_edit_changes() {
    let mut doc = config();
    replace(&mut doc, "server", object(json!({"lan_access": true})));
    // `bind` and `api_key` are hand-edit only (S-2.11): kept; `lan_port`
    // left out returns to its default.
    assert_eq!(
        doc["server"],
        json!({"lan_access": true, "bind": "127.0.0.1:0", "api_key": "***"})
    );
    replace(&mut doc, "local", object(json!({"max_queue": 8})));
    assert_eq!(
        doc["local"],
        json!({"max_queue": 8, "cache_dir": "D:/runvil"})
    );
    // A hand-edit-only setting sent is sent: staging judges it.
    replace(
        &mut doc,
        "local",
        object(json!({"cache_dir": "E:/elsewhere"})),
    );
    assert_eq!(doc["local"], json!({"cache_dir": "E:/elsewhere"}));
    replace(
        &mut doc,
        "tools.web_search",
        object(json!({"max_count": 9})),
    );
    assert_eq!(doc["tools"], json!({"web_search": {"max_count": 9}}));
    // A section the file lacks, sent empty, is not added.
    replace(&mut doc, "downloads", Map::new());
    assert!(!doc.contains_key("downloads"));
    replace(&mut doc, "ui", object(json!({"favorite_models": ["a"]})));
    assert_eq!(doc["ui"], json!({"favorite_models": ["a"]}));
}

#[test]
fn e1_7_a_patch_changes_only_the_keys_sent_and_null_removes_one() {
    let mut doc = config();
    patch(
        &mut doc,
        "server",
        &json!({"lan_port": null, "lan_access": true}),
    );
    assert_eq!(
        doc["server"],
        json!({"bind": "127.0.0.1:0", "api_key": "***", "lan_access": true})
    );
    patch(&mut doc, "tools.web_search", &json!({"api_key": null}));
    assert_eq!(
        doc["tools"]["web_search"],
        json!({"provider": "brave", "max_count": 5})
    );
    patch(&mut doc, "stt", &json!({"window_seconds": 20}));
    assert_eq!(doc["stt"], json!({"window_seconds": 20}));
    // A patch that removes nothing it lacks adds no empty section.
    patch(&mut doc, "downloads", &json!({"hub": null}));
    assert!(!doc.contains_key("downloads"));
}

fn entry(value: Value) -> Entry {
    Entry {
        value: Some(value),
        default: json!(null),
        source: Source::File,
        applies: Applies::Apply,
        changeable: true,
        status: None,
        hint: None,
        cache: None,
        folders: None,
        tunnel: None,
    }
}

#[test]
fn e1_7_a_read_gives_each_setting_of_the_section_with_its_staged_value() {
    let mut settings = BTreeMap::new();
    settings.insert("server.lan_port".to_owned(), entry(json!(8090)));
    settings.insert("server.log_level".to_owned(), entry(json!("info")));
    settings.insert("local.max_queue".to_owned(), entry(json!(null)));
    settings.insert("local_model.m.env".to_owned(), entry(json!({})));
    settings.insert("tools.web_search.max_count".to_owned(), entry(json!(20)));
    let rows = [
        Change::new(
            "server.lan_port",
            (json!(8090), json!(9000)),
            Applies::Apply,
            false,
        ),
        Change::new(
            "server.log_level",
            (json!("info"), Value::Null),
            Applies::Apply,
            false,
        ),
        Change::new(
            "local.max_queue",
            (json!(null), json!(4)),
            Applies::Apply,
            false,
        ),
    ];
    let found = serde_json::to_value(entries("server", &settings, &rows)).unwrap();
    assert_eq!(found["lan_port"]["value"], json!(8090));
    assert_eq!(found["lan_port"]["staged"], json!(9000));
    // Left out by the staged edit: back to its default.
    assert_eq!(found["log_level"]["staged"], Value::Null);
    assert!(
        found["log_level"]
            .as_object()
            .unwrap()
            .contains_key("staged")
    );
    assert_eq!(found.as_object().unwrap().len(), 2);
    let local = serde_json::to_value(entries("local", &settings, &[])).unwrap();
    assert_eq!(
        local,
        json!({"max_queue": {"value": null, "default": null, "source": "file", "applies": "apply", "changeable": true}})
    );
    let search = serde_json::to_value(entries("tools.web_search", &settings, &[])).unwrap();
    assert_eq!(search["max_count"]["value"], json!(20));
}
