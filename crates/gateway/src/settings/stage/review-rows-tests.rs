use super::Change;
use super::Context;
use super::changes;
use crate::settings::view::entries::Applies;
use crate::settings::view::entries::Entry;
use crate::settings::view::entries::Source;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
fn object(value: &Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn change(path: &str, running: Value, pending: Value, applies: Applies) -> Change {
    Change::new(path, (running, pending), applies, false)
}

/// The file running and the staged one of [`s2_8_rows_name_paths_and_applies`].
fn two_files() -> (Map<String, Value>, Map<String, Value>) {
    let running = object(&json!({
        "config-version": 0,
        "local": {"max_loaded_models": 1, "idle_unload_seconds": 5},
        "stt": {"window_seconds": 15},
        "local_model": [
            {"name": "m", "source": "a", "context": 4096},
            {"name": "gone", "source": "b"}
        ],
        "profile": [{"name": "default", "models": ["m"]}, {"name": "other", "models": []}],
        "endpoint": [{"id": "openai", "base_url": "https://a.example"}]
    }));
    let pending = object(&json!({
        "config-version": 0,
        "local": {"max_loaded_models": 2},
        "stt": {"window_seconds": 15},
        "local_model": [
            {"name": "m", "source": "a", "context": 8192, "default_temperature": 0.5},
            {"name": "new", "source": "c"}
        ],
        "profile": [{"name": "default", "models": []}, {"name": "other", "models": ["m"]}],
        "endpoint": [{"id": "openai", "base_url": "https://b.example"}],
        "ui": {"favorite_models": ["m"]}
    }));
    (running, pending)
}

#[test]
fn s2_8_rows_name_paths_and_applies() {
    let (running, pending) = two_files();
    // The value in effect comes from the settings' entries.
    let mut settings = BTreeMap::new();
    settings.insert(
        "local.idle_unload_seconds".to_owned(),
        Entry {
            value: Some(json!(5)),
            default: json!(0),
            source: Source::File,
            applies: Applies::Apply,
            changeable: true,
            status: None,
            hint: None,
            cache: None,
            folders: None,
            tunnel: None,
        },
    );
    let context = Context {
        settings: &settings,
        running_profile: Some("default"),
    };
    let rows = changes(&running, &pending, &context);
    assert_eq!(
        rows,
        [
            change(
                "local.max_loaded_models",
                json!(1),
                json!(2),
                Applies::NextLoad
            ),
            change(
                "local.idle_unload_seconds",
                json!(5),
                Value::Null,
                Applies::Apply
            ),
            change(
                "local_model.m.context",
                json!(4096),
                json!(8192),
                Applies::NextLoad
            ),
            change(
                "local_model.m.default_temperature",
                Value::Null,
                json!(0.5),
                Applies::Apply
            ),
            change(
                "local_model.gone",
                json!({"name": "gone", "source": "b"}),
                Value::Null,
                Applies::Apply
            ),
            change(
                "local_model.new",
                Value::Null,
                json!({"name": "new", "source": "c"}),
                Applies::Apply
            ),
            change(
                "profile.default.models",
                json!(["m"]),
                json!([]),
                Applies::NextStart
            ),
            change(
                "profile.other.models",
                json!([]),
                json!(["m"]),
                Applies::Apply
            ),
            change(
                "endpoint.openai.base_url",
                json!("https://a.example"),
                json!("https://b.example"),
                Applies::Apply
            ),
            change(
                "ui.favorite_models",
                Value::Null,
                json!(["m"]),
                Applies::Apply
            ),
        ]
    );
    assert!(rows.iter().any(Change::needs_restart));
}

#[test]
fn s2_8_secret_rows_show_only_stars_or_null() {
    // Saved keys carry a mark telling two saves apart; rows never show it.
    let running = object(&json!({
        "hf": {"token": "***aaa"},
        "endpoint": [{"id": "openai", "api_key": "***"}],
        "tools": {"web_search": {"api_key": "${SEARCH}"}}
    }));
    let pending = object(&json!({
        "hf": {"token": "***bbb"},
        "endpoint": [{"id": "openai"}, {"id": "new", "api_key": "***ccc"}],
        "tools": {"web_search": {"api_key": ""}}
    }));
    let settings = BTreeMap::new();
    let context = Context {
        settings: &settings,
        running_profile: None,
    };
    let rows = changes(&running, &pending, &context);
    let secret = |path: &str, running: Value, pending: Value| {
        Change::new(path, (running, pending), Applies::Apply, true)
    };
    assert_eq!(
        rows,
        [
            Change::new(
                "hf.token",
                (json!("***"), json!("***")),
                // From the next request to Hugging Face (S-2.25).
                Applies::NextRequest,
                true
            ),
            secret("endpoint.openai.api_key", json!("***"), Value::Null),
            change(
                "endpoint.new",
                Value::Null,
                json!({"id": "new", "api_key": "***"}),
                Applies::Apply
            ),
            secret("tools.web_search.api_key", json!("***"), Value::Null),
        ]
    );
    let text = serde_json::to_string(&rows).unwrap();
    assert!(!text.contains("aaa") && !text.contains("SEARCH"), "{text}");
}

#[test]
fn s2_8_header_and_env_rows_show_their_values_only_as_stars() {
    // OVERNIGHT-DECISIONS.md 397: rows compare the values as written, so a
    // changed header shows, but show them only as "***" or null.
    let running = object(&json!({
        "endpoint": [{"id": "e", "headers": {"X-Key": "old-header-secret", "X-Same": "same-secret"}}],
        "local_model": [{"name": "m", "env": {"VAR": "old-env-secret"}}],
    }));
    let pending = object(&json!({
        "endpoint": [
            {"id": "e", "headers": {"X-Key": "new-header-secret", "X-Same": "same-secret", "X-Blank": ""}},
            {"id": "added", "headers": {"X-Other": "added-secret"}}
        ],
        "local_model": [{"name": "m", "env": {"VAR": "new-env-secret"}}],
    }));
    let settings = BTreeMap::new();
    let context = Context {
        settings: &settings,
        running_profile: None,
    };
    let rows = changes(&running, &pending, &context);
    // A table of keys' own row is a key's row: `"secret": true` (14.1
    // review).
    let keys = |path: &str, values: (Value, Value), applies: Applies| {
        Change::new(path, values, applies, true)
    };
    assert_eq!(
        rows,
        [
            keys(
                "endpoint.e.headers",
                (
                    json!({"X-Key": "***", "X-Same": "***"}),
                    json!({"X-Key": "***", "X-Same": "***", "X-Blank": null})
                ),
                Applies::Apply
            ),
            change(
                "endpoint.added",
                Value::Null,
                json!({"id": "added", "headers": {"X-Other": "***"}}),
                Applies::Apply
            ),
            keys(
                "local_model.m.env",
                (json!({"VAR": "***"}), json!({"VAR": "***"})),
                Applies::NextStart
            ),
        ]
    );
    let text = serde_json::to_string(&rows).unwrap();
    assert!(text.contains(r#""path":"endpoint.e.headers","running":{"X-Key":"***","X-Same":"***"},"pending":{"X-Key":"***","X-Same":"***","X-Blank":null},"applies":"apply","secret":true"#), "{text}");
    assert!(!text.contains("-secret"), "{text}");
}

#[test]
fn s2_26_s11_1_which_model_keys_are_load_settings() {
    let running = json!({"local_model": [{
        "name": "m", "source": "a.gguf", "context": 1, "default_top_p": 0.5,
        "sha256": "aa", "vram_gb": 4, "description": "x"
    }]});
    let pending = json!({"local_model": [{
        "name": "m", "source": "b.gguf", "context": 2, "default_top_p": 0.9,
        "sha256": "bb", "vram_gb": 6, "description": "y"
    }]});
    let settings = BTreeMap::new();
    let context = Context {
        settings: &settings,
        running_profile: None,
    };
    let applies: BTreeMap<String, Applies> =
        changes(&object(&running), &object(&pending), &context)
            .into_iter()
            .map(|row| (row.path, row.applies))
            .collect();
    let at = |key: &str| applies[&format!("local_model.m.{key}")];
    // The model file and the context: at the next load.
    assert_eq!(at("source"), Applies::NextLoad);
    assert_eq!(at("context"), Applies::NextLoad);
    // Not load settings (S-11.1): at apply (S-2.26).
    for key in ["default_top_p", "sha256", "vram_gb", "description"] {
        assert_eq!(at(key), Applies::Apply, "{key}");
    }
}
