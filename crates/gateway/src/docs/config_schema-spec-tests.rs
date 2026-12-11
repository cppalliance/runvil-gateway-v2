//! The settings schema checked against the spec's own words, not against
//! the code's key lists (16.39 review): the hand-edit list of S-2.11 and
//! S-11.24, the secrets of S-2.12, the keys S-2.32 keeps with no effect,
//! and a handful of defaults, ranges, choices, required keys and
//! `x-applies` values copied from the spec's tables.

use super::value;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeSet;
/// The built schema.
fn made() -> Value {
    value().unwrap()
}

/// The shape of `name` in `schema`: `<section>.<key>`, a table's key as
/// `<section>.<table>.<key>`, an entry list's key as `<list>.<key>`.
fn key<'a>(schema: &'a Value, name: &str) -> &'a Value {
    let mut at = schema;
    for part in name.split('.') {
        let here = if at.get("items").is_some() {
            &at["items"]
        } else {
            at
        };
        at = &here["properties"][part];
    }
    assert!(at.is_object(), "{name} is in the schema");
    at
}

/// Every key in `schema` (sections, entry lists and their tables walked),
/// by name, with its shape.
fn every_key(schema: &Value) -> Vec<(String, Value)> {
    fn walk(prefix: &str, table: &Value, found: &mut Vec<(String, Value)>) {
        for (name, inner) in table["properties"].as_object().into_iter().flatten() {
            let named = format!("{prefix}.{name}");
            if inner.get("properties").is_some() {
                walk(&named, inner, found);
            } else {
                found.push((named, inner.clone()));
            }
        }
    }
    let mut found = Vec::new();
    for (name, top) in schema["properties"].as_object().into_iter().flatten() {
        let table = top.get("items").unwrap_or(top);
        if table.get("properties").is_some() {
            walk(name, table, &mut found);
        }
    }
    found
}

/// The names of the keys in `schema` carrying `mark` with `value`.
fn marked(schema: &Value, mark: &str, value: &Value) -> BTreeSet<String> {
    every_key(schema)
        .into_iter()
        .filter(|(_, shape)| shape.get(mark) == Some(value))
        .map(|(name, _)| name)
        .collect()
}

/// `names` as a set.
fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn e2_3_s2_11_only_the_spec_s_hand_edit_settings_are_not_changeable() {
    // S-2.11: "Six settings can be changed only by editing the file by
    // hand", and a model's env (S-11.24); the models folder and a
    // connection's address are not among them.
    assert_eq!(
        marked(&made(), "x-changeable", &json!(false)),
        set(&[
            "hf.base_url",
            "local.cache_dir",
            "local.llama_server_path",
            "local_model.env",
            "server.api_key",
            "server.bind",
            "server.trust_loopback",
        ])
    );
}

#[test]
fn e2_3_s2_12_only_the_spec_s_secrets_are_write_only() {
    assert_eq!(
        marked(&made(), "writeOnly", &json!(true)),
        set(&[
            "endpoint.api_key",
            "hf.token",
            "server.api_key",
            "tools.web_search.api_key",
        ])
    );
}

#[test]
fn e2_3_s2_32_the_keys_kept_with_no_effect() {
    assert_eq!(
        marked(&made(), "x-no-effect", &json!(true)),
        set(&[
            "dominion.fair_scheduling",
            "dominion.id",
            "dominion.kind",
            "dominion.max_concurrency",
            "dominion.max_queue",
            "dominion.policy",
            "dominion.vram_gb",
            "endpoint.dominion",
            "local.llama_backend",
            "local_model.adaptive_thinking",
            "local_model.default_effort",
            "local_model.dominion",
            "local_model.effort_levels",
            "local_model.provider",
            "local_model.voices",
            "local_model.vram_gb",
            "model.default_max_tokens",
            "model.dominion",
            "model.tool_dialect",
            "stt_model.dominion",
            "stt_model.vram_gb",
            "workshop.bind",
            "workshop.open_browser",
        ])
    );
}

#[test]
fn e2_3_defaults_from_the_spec_s_tables() {
    let made = made();
    for (name, default) in [
        // S-2.21, S-2.22, S-2.23, S-2.25, S-2.28, S-2.29, S-23.2, S-23.8.
        ("server.bind", json!("127.0.0.1:0")),
        ("server.lan_port", json!(8090)),
        ("server.max_request_mb", json!(64)),
        ("timeouts.first_token_seconds", json!(1200)),
        ("timeouts.keepalive_seconds", json!(5)),
        ("local.max_loaded_models", json!(1)),
        ("local.co_residency", json!("off")),
        ("hf.base_url", json!("https://huggingface.co")),
        ("stt.window_seconds", json!(15)),
        ("stt.interval_ms", json!(500)),
        ("tools.web_search.max_count", json!(20)),
        ("tools.web_search.max_per_host", json!(2)),
        // S-11.1's "Left out" column, S-6.18, S-14.36, S-15.14, S-16.1,
        // S-16.39.
        ("local_model.gpu_layers", json!("auto")),
        ("local_model.flash_attention", json!(true)),
        ("local_model.memory_mapping", json!("auto")),
        ("local_model.engine", json!("llama-cpp")),
        ("local_model.extra_args", json!([])),
        ("local_model.reasoning_budget", json!(-1)),
        ("local_model.images", json!(true)),
        ("local_model.speculative.type", json!("auto")),
        ("endpoint.protocol", json!("openai")),
        ("endpoint.enabled", json!(true)),
    ] {
        assert_eq!(key(&made, name)["default"], default, "{name}");
    }
    // "The model server's own" and other worked-out defaults are words.
    for name in [
        "local_model.context",
        "local_model.parallel",
        "local_model.n_batch",
        "local_model.cache_type_k",
        "local_model.speculative.draft_max",
    ] {
        let found = key(&made, name);
        assert!(found.get("default").is_none(), "{name}");
        assert!(
            found["description"].as_str().unwrap().contains("Left out:"),
            "{name}"
        );
    }
}

#[test]
fn e2_3_ranges_and_choices_from_the_spec() {
    let made = made();
    for (name, low, high) in [
        // S-11.1's table, S-6.9, S-6.18, S-15.14, S-2.28.
        ("local_model.context", json!(1), json!(1_048_576)),
        ("local_model.parallel", json!(1), json!(64)),
        ("local_model.n_batch", json!(1), json!(65_536)),
        ("local_model.ctx_checkpoints", json!(0), json!(256)),
        ("local_model.cache_ram", json!(-1), json!(1_048_576)),
        ("local_model.n_predict", json!(-1), json!(2_147_483_647)),
        (
            "local_model.reasoning_budget",
            json!(-1),
            json!(2_147_483_647),
        ),
        ("local_model.default_top_k", json!(-1), json!(100)),
        ("local_model.default_temperature", json!(0.0), json!(2.0)),
        (
            "local_model.default_repetition_penalty",
            json!(1.0),
            json!(2.0),
        ),
        ("local_model.speculative.draft_max", json!(1), json!(16)),
        ("server.lan_port", json!(1), json!(65_535)),
        ("local.vram_fraction", json!(0.1), json!(1.0)),
    ] {
        let found = key(&made, name);
        assert_eq!(
            (&found["minimum"], &found["maximum"]),
            (&low, &high),
            "{name}"
        );
    }
    for (name, choices) in [
        (
            "local_model.engine",
            json!(["llama-cpp", "sglang", "vllm", "npu"]),
        ),
        (
            "local_model.kind",
            json!(["chat", "embedding", "classifier"]),
        ),
        (
            "endpoint.protocol",
            json!(["openai", "anthropic", "gemini"]),
        ),
        (
            "model.kind",
            json!(["chat", "embedding", "classifier", "speech"]),
        ),
        ("stt_model.role", json!(["interim", "final"])),
        ("local.co_residency", json!(["off", "fit", "always"])),
    ] {
        assert_eq!(key(&made, name)["enum"], choices, "{name}");
    }
    // S-11.2: memory_mapping's six values, named in its words since the
    // Gateway also takes other letter case and spaces around them.
    let mapping = key(&made, "local_model.memory_mapping");
    assert!(mapping.get("enum").is_none());
    for value in ["auto", "none", "mmap", "mlock", "mmap-mlock", "direct-io"] {
        assert!(
            mapping["description"].as_str().unwrap().contains(value),
            "{value}"
        );
    }
    // S-10.15: 0 (never) or at least 60; S-15.1: at most 8 adapters,
    // scale 0 to 2.
    assert_eq!(
        key(&made, "local.idle_unload_seconds")["anyOf"],
        json!([{"type": "integer", "const": 0}, {"type": "integer", "minimum": 60}])
    );
    let adapters = key(&made, "local_model.adapters");
    assert_eq!(adapters["maxItems"], 8);
    assert_eq!(adapters["items"]["properties"]["scale"]["maximum"], 2);
    assert_eq!(adapters["items"]["required"], json!(["path"]));
}

#[test]
fn e2_3_required_keys_and_x_applies_of_the_entries_from_the_spec() {
    let made = made();
    let required = |list: &str| made["properties"][list]["items"]["required"].clone();
    // S-11.1: source "Required"; S-9.12: name and model; S-23.3: name,
    // role and source.
    assert_eq!(required("local_model"), json!(["name", "source"]));
    assert_eq!(required("alias"), json!(["name", "model"]));
    assert_eq!(required("stt_model"), json!(["name", "role", "source"]));
    for (name, applies) in [
        // S-2.26: load settings at the next load, sampling defaults and
        // aliases at apply; S-11.24: env at the next start; S-2.27:
        // endpoints and online models at apply, speech at the next start.
        ("local_model.context", "next_load"),
        ("local_model.gpu_layers", "next_load"),
        ("local_model.speculative.draft_max", "next_load"),
        ("local_model.default_temperature", "apply"),
        ("local_model.description", "apply"),
        ("local_model.env", "next_start"),
        ("alias.model", "apply"),
        ("endpoint.base_url", "apply"),
        ("model.upstream", "apply"),
        ("model.capabilities.images", "apply"),
        ("stt_model.source", "next_start"),
    ] {
        assert_eq!(key(&made, name)["x-applies"], applies, "{name}");
    }
}

/// Whether `value` passes `schema`, for the parts of JSON Schema the
/// values below need; a part it cannot judge (a pattern) fails the test.
fn accepts(schema: &Value, value: &Value) -> bool {
    if let Some(Value::Array(any)) = schema.get("anyOf") {
        return any.iter().any(|one| accepts(one, value));
    }
    assert!(
        schema.get("pattern").is_none() && schema.get("not").is_none(),
        "a pattern is not judged here: {schema}"
    );
    let typed = match schema.get("type").and_then(Value::as_str) {
        None => true,
        Some("string") => value.is_string(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("number") => value.is_number(),
        Some("boolean") => value.is_boolean(),
        Some("array") => value.is_array(),
        Some("object") => value.is_object(),
        Some(other) => panic!("unknown type {other}"),
    };
    let chars = value.as_str().map(|text| text.chars().count());
    let number = value.as_f64();
    let within = |bound: &str, ok: fn(f64, f64) -> bool, of: Option<f64>| {
        schema
            .get(bound)
            .and_then(Value::as_f64)
            .is_none_or(|bound| of.is_none_or(|of| ok(of, bound)))
    };
    #[expect(clippy::cast_precision_loss, reason = "short test texts")]
    let length = chars.map(|count| count as f64);
    #[expect(clippy::cast_precision_loss, reason = "short test lists")]
    let items = value.as_array().map(|items| items.len() as f64);
    typed
        && schema
            .get("enum")
            .and_then(Value::as_array)
            .is_none_or(|allowed| allowed.contains(value))
        && schema.get("const").is_none_or(|only| only == value)
        && within("minLength", |of, bound| of >= bound, length)
        && within("maxLength", |of, bound| of <= bound, length)
        && within("minimum", |of, bound| of >= bound, number)
        && within("maximum", |of, bound| of <= bound, number)
        && within("maxItems", |of, bound| of <= bound, items)
        && schema.get("items").is_none_or(|shape| {
            value
                .as_array()
                .is_none_or(|items| items.iter().all(|item| accepts(shape, item)))
        })
        && value.as_object().is_none_or(|object| {
            let properties = schema.get("properties").and_then(Value::as_object);
            let required = schema.get("required").and_then(Value::as_array);
            required.is_none_or(|required| {
                required
                    .iter()
                    .all(|name| name.as_str().is_some_and(|name| object.contains_key(name)))
            }) && object.iter().all(|(name, inner)| {
                match properties.and_then(|properties| properties.get(name)) {
                    Some(shape) => accepts(shape, inner),
                    None => schema.get("additionalProperties") != Some(&json!(false)),
                }
            })
        })
}

/// Whether the Gateway's own check of the `[[local_model]]` key `name`
/// accepts `value`.
fn gateway_accepts(name: &str, value: &toml::Value) -> bool {
    use crate::settings::keys::shape;
    use crate::settings::schema::{Rule, Shape};
    let Some(Shape::Entries { keys, .. }) = shape("local_model") else {
        panic!("[[local_model]] is a list of entries");
    };
    let key = keys.iter().find(|key| key.name == name).unwrap();
    let Rule::Custom(check) = key.rule else {
        panic!("{name} has its own check");
    };
    (check.check)(value).is_none()
}

#[test]
fn e2_3_s11_2_s15_1_values_the_gateway_accepts_pass_the_schema() {
    // The Gateway trims and folds letter case before it checks
    // memory_mapping (S-11.2), and trims an adapter's path before counting
    // its 512 characters (S-15.1): the schema must not refuse such values.
    let made = made();
    let long = format!("  {}  ", "a".repeat(512));
    let cases = [
        ("memory_mapping", json!(" MMAP ")),
        ("memory_mapping", json!("Direct-IO")),
        ("memory_mapping", json!("auto")),
        ("adapters", json!([{"path": long, "scale": 1.5}])),
        ("adapters", json!([{"path": "lora.gguf"}])),
    ];
    for (name, value) in cases {
        let as_toml: toml::Value = serde_json::from_value(value.clone()).unwrap();
        assert!(gateway_accepts(name, &as_toml), "{name}: {value}");
        let shape = key(&made, &format!("local_model.{name}"));
        assert!(accepts(shape, &value), "{name}: {value} against {shape}");
    }
}
