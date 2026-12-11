//! S-16.25, S-16.27, S-16.28, S-16.32: the changes the endpoint routes
//! make, on the settings as `GET /admin/config` shows them.

use super::BUILT_IN;
use super::Connect;
use super::Given;
use super::KeyNow;
use super::ModelItem;
use super::check_id;
use super::connect;
use super::connect_body;
use super::disconnect;
use crate::download::sheet::Sheet;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

fn given<'a>(id: &'a str, disk: &'a Map<String, Value>, key: KeyNow) -> Given<'a> {
    Given {
        id,
        disk,
        key,
        sheet: None,
        keys_allowed: true,
    }
}

fn body(value: Value) -> Connect {
    connect_body(&object(value)).unwrap()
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

fn sheet() -> Sheet {
    serde_json::from_value(json!({
        "schema_version": 1,
        "generated_at": "2999-01-01T00:00:00Z",
        "providers": {"openai": {
            "display_name": "OpenAI", "tier": "prime", "status": "ok",
            "fetched_at": null, "openai_base_url": "https://api.openai.com/v1",
            "env_vars": [], "models": [
                {"id": "gpt-think", "display_name": "GPT Think", "family": "gpt",
                 "variant_of": null, "variant": null, "kind": "chat",
                 "context_window": 200_000, "max_output": 32_000, "languages": [],
                 "images": true, "pdf_input": false, "video_input": false,
                 "audio_input": false, "batch": false, "citations": false,
                 "code_execution": false, "structured_outputs": true, "tool_calling": true,
                 "thinking": {"supported": true, "enabled": true, "adaptive": true},
                 "effort_levels": ["low", "high"], "default_effort": "high",
                 "pricing": null, "deprecation": null, "released_at": null},
                {"id": "gpt-plain", "display_name": "GPT Plain", "family": "gpt",
                 "variant_of": null, "variant": null, "kind": "chat",
                 "context_window": null, "max_output": null, "languages": [],
                 "images": false, "pdf_input": false, "video_input": false,
                 "audio_input": false, "batch": false, "citations": false,
                 "code_execution": false, "structured_outputs": false, "tool_calling": false,
                 "thinking": {"supported": false, "enabled": false, "adaptive": false},
                 "effort_levels": [], "default_effort": null,
                 "pricing": null, "deprecation": null, "released_at": null}
            ]
        }}
    }))
    .unwrap()
}

#[test]
fn s16_25_the_built_in_list_has_fifteen_providers_sorted_by_hand() {
    assert_eq!(BUILT_IN.len(), 15);
    let gemini = BUILT_IN.iter().find(|(id, _, _)| *id == "gemini").unwrap();
    assert_eq!(
        gemini,
        &(
            "gemini",
            "gemini",
            "https://generativelanguage.googleapis.com/v1beta"
        )
    );
    let anthropic = BUILT_IN
        .iter()
        .find(|(id, _, _)| *id == "anthropic")
        .unwrap();
    assert_eq!(anthropic.1, "anthropic");
}

#[test]
fn s16_27_ids_are_letters_digits_dashes_and_underscores() {
    for fine in ["openai", "my-proxy_2"] {
        assert!(check_id(fine).is_ok(), "{fine}");
    }
    for bad in ["", "a b", "a/b", "é", "a.b"] {
        let error = check_id(bad).unwrap_err();
        assert_eq!(
            refused(&error),
            (
                400,
                "malformed_request",
                "endpoint ids are letters, digits, - and _".to_owned(),
                String::new()
            ),
            "{bad}"
        );
    }
}

#[test]
fn s16_27_e1_5_a_body_of_the_wrong_shape_points_at_its_field() {
    let cases = [
        (json!({"api_key": 5}), "/api_key"),
        (json!({"base_url": []}), "/base_url"),
        (json!({"models": "x"}), "/models"),
        (json!({"models": ["ok", 3]}), "/models/1"),
        (json!({"models": [{"context": 5}]}), "/models/0/upstream"),
        (json!({"models": [" "]}), "/models/0"),
        // The route names the model and its connection (decision 443).
        (
            json!({"models": [{"upstream": "m", "name": "x"}]}),
            "/models/0/name",
        ),
        (
            json!({"models": [{"upstream": "m", "endpoints": ["y"]}]}),
            "/models/0/endpoints",
        ),
        (json!({"other": 1}), "/other"),
    ];
    for (sent, pointer) in cases {
        let error = connect_body(&object(sent.clone())).unwrap_err();
        let (status, code, _, at) = refused(&error);
        assert_eq!(
            (status, code, at.as_str()),
            (400, "malformed_request", pointer),
            "{sent}"
        );
    }
    let read =
        body(json!({"api_key": "  sk-new  ", "models": ["a", {"upstream": "b", "context": 9}]}));
    assert_eq!(read.api_key.as_deref(), Some("sk-new"));
    assert_eq!(
        read.models,
        vec![
            ModelItem {
                upstream: "a".to_owned(),
                keys: Map::new()
            },
            ModelItem {
                upstream: "b".to_owned(),
                keys: object(json!({"context": 9}))
            },
        ]
    );
    assert_eq!(body(json!({"api_key": "   "})).api_key, None);
}

#[test]
fn s16_27_s16_32_a_listed_provider_is_connected_with_its_key_and_models() {
    let disk = Map::new();
    let mut doc = object(json!({"config-version": 0}));
    let sheet = sheet();
    let mut with_sheet = given("openai", &disk, KeyNow::Missing);
    with_sheet.sheet = Some(&sheet);
    let sent = body(json!({"api_key": "sk-typed-key-123", "models": [
        "gpt-think", {"upstream": "gpt-plain", "context": 8192, "description": "mine"},
        {"upstream": "custom", "context": 4096}, "gpt-think"
    ]}));
    let done = connect(&mut doc, sent, &with_sheet).unwrap();
    assert_eq!(done.endpoint, 0);
    assert_eq!(done.models, vec![(0, 0), (1, 1), (2, 2)]);
    assert_eq!(
        doc["endpoint"],
        json!([{"id": "openai", "base_url": "https://api.openai.com/v1", "api_key": "sk-typed-key-123"}])
    );
    assert_eq!(
        doc["model"],
        json!([
            {"name": "openai/gpt-think", "upstream": "gpt-think", "endpoints": ["openai"],
             "kind": "chat", "description": "GPT Think", "context": 200_000,
             "thinking": "switchable", "images": true, "max_output": 32_000,
             "adaptive_thinking": true, "effort_levels": ["low", "high"],
             "default_effort": "high"},
            {"name": "openai/gpt-plain", "upstream": "gpt-plain", "endpoints": ["openai"],
             "context": 8192, "description": "mine", "kind": "chat",
             "thinking": "never", "images": false},
            {"name": "openai/custom", "upstream": "custom", "endpoints": ["openai"],
             "context": 4096, "kind": "chat", "description": "", "thinking": "never"}
        ])
    );
    // Anthropic keeps its own protocol.
    let mut doc = Map::new();
    let sent = body(json!({"api_key": "k"}));
    connect(&mut doc, sent, &given("anthropic", &disk, KeyNow::Missing)).unwrap();
    assert_eq!(doc["endpoint"][0]["protocol"], "anthropic");
    // Google Gemini in its own format, at its own address (decision 627).
    let mut doc = Map::new();
    let sent = body(json!({"api_key": "k"}));
    connect(&mut doc, sent, &given("gemini", &disk, KeyNow::Missing)).unwrap();
    assert_eq!(
        doc["endpoint"],
        json!([{"id": "gemini", "base_url": "https://generativelanguage.googleapis.com/v1beta",
            "api_key": "k", "protocol": "gemini"}])
    );
}

/// Decisions 449 and 627: a Gemini connection saved the OpenAI way keeps
/// its address and format when models or a new key are added.
#[test]
fn s16_27_d449_a_gemini_connection_saved_the_openai_way_keeps_working() {
    let address = "https://generativelanguage.googleapis.com/v1beta/openai";
    let disk = object(json!({"endpoint": [{"id": "gemini", "base_url": address}]}));
    let mut doc = disk.clone();
    let sent = body(json!({"api_key": "new-key", "models": [{"upstream": "g", "context": 8192}]}));
    connect(&mut doc, sent, &given("gemini", &disk, KeyNow::Set)).unwrap();
    assert_eq!(
        doc["endpoint"],
        json!([{"id": "gemini", "base_url": address, "api_key": "new-key"}])
    );
}

#[test]
fn s16_27_a_model_with_no_context_is_refused_at_its_item() {
    let disk = Map::new();
    let sheet = sheet();
    let mut with_sheet = given("openai", &disk, KeyNow::Missing);
    with_sheet.sheet = Some(&sheet);
    for (model, at) in [("gpt-plain", "/models/1"), ("unknown", "/models/1")] {
        let mut doc = Map::new();
        let sent = body(json!({"api_key": "k", "models": ["gpt-think", model]}));
        let error = connect(&mut doc, sent, &with_sheet).unwrap_err();
        assert_eq!(
            refused(&error),
            (
                422,
                "config_write_rejected",
                format!(
                    "`openai/{model}`: context is required (the cloud model sheet gives none for this model)"
                ),
                at.to_owned()
            )
        );
    }
}

#[test]
fn s16_27_s16_24_addresses_and_keys_are_checked_in_order() {
    let disk =
        object(json!({"endpoint": [{"id": "local", "base_url": "http://127.0.0.1:11434/v1"}]}));
    let refusal = |doc: &mut Map<String, Value>, id: &str, sent: Value, key: KeyNow| {
        let error = connect(doc, body(sent), &given(id, &disk, key)).unwrap_err();
        let (status, code, message, at) = refused(&error);
        assert_eq!((status, code), (400, "malformed_request"));
        (message, at)
    };
    let mut doc = disk.clone();
    assert_eq!(
        refusal(&mut doc, "mine", json!({"api_key": "k"}), KeyNow::Missing),
        (
            "`mine` is not a known provider: send its base_url".to_owned(),
            String::new()
        )
    );
    for (address, reason) in [
        ("ftp://x.example/v1", "must start with http:// or https://"),
        (
            "https://169.254.169.254/v1",
            "points at a cloud metadata address, which is not allowed",
        ),
        (
            "http://192.168.1.10:1234/v1",
            "is on this computer or the home network: such an address can only be written in gateway.toml by hand",
        ),
    ] {
        assert_eq!(
            refusal(
                &mut doc,
                "mine",
                json!({"api_key": "k", "base_url": address}),
                KeyNow::Missing
            ),
            (
                format!("endpoint \"mine\".base_url: {address} {reason}"),
                "/base_url".to_owned()
            )
        );
    }
    // A new connection needs a key.
    assert_eq!(
        refusal(&mut doc, "openai", json!({}), KeyNow::Missing),
        (
            "an API key is needed to connect this provider".to_owned(),
            "/api_key".to_owned()
        )
    );
    // The connection's own address, already in the file, stays allowed;
    // its key is kept when it can be read, refused when it can't, needed
    // when there is none.
    let sent = json!({"models": [{"upstream": "llama3", "context": 8192}]});
    assert_eq!(
        refusal(&mut doc, "local", sent.clone(), KeyNow::Reenter).0,
        "the saved API key for `local` can't be read and must be entered again"
    );
    assert_eq!(
        refusal(&mut doc, "local", sent.clone(), KeyNow::Missing).0,
        "an API key is needed to connect this provider"
    );
    let done = connect(&mut doc, body(sent), &given("local", &disk, KeyNow::Set)).unwrap();
    assert_eq!(done.models, vec![(0, 0)]);
    assert_eq!(doc["endpoint"], disk["endpoint"], "the entry is unchanged");
    // A new address clears the key: a new one must come with it.
    let moved = json!({"base_url": "https://proxy.example/v1"});
    assert_eq!(
        refusal(&mut doc, "local", moved, KeyNow::Set).0,
        "changing the address of `local` clears its saved API key: enter the key again"
    );
    let moved = json!({"base_url": "https://proxy.example/v1", "api_key": "sk-new"});
    connect(&mut doc, body(moved), &given("local", &disk, KeyNow::Set)).unwrap();
    assert_eq!(
        doc["endpoint"][0],
        json!({"id": "local", "base_url": "https://proxy.example/v1", "api_key": "sk-new"})
    );
    // A trailing `/` is no new address (S-16.1).
    let mut doc = object(
        json!({"endpoint": [{"id": "openai", "base_url": "https://api.openai.com/v1/", "api_key": "***"}]}),
    );
    connect(
        &mut doc,
        body(json!({"models": [{"upstream": "m", "context": 5}]})),
        &given("openai", &disk, KeyNow::Set),
    )
    .unwrap();
    assert_eq!(doc["endpoint"][0]["base_url"], "https://api.openai.com/v1/");
}

#[test]
fn s16_28_a_disconnect_removes_the_connection_its_own_models_and_their_aliases() {
    let mut doc = object(json!({
        "endpoint": [{"id": "a", "base_url": "https://a.example/v1", "api_key": "***"},
                     {"id": "b", "base_url": "https://b.example/v1"}],
        "model": [{"name": "a/one", "endpoints": ["a"]},
                  {"name": "shared", "endpoints": ["a", "b"]},
                  {"name": "b/two", "endpoints": ["b"]}],
        "alias": [{"name": "first", "model": "a/one"}, {"name": "second", "model": "b/two"}]
    }));
    let removed = disconnect(&mut doc, "a").unwrap();
    assert_eq!(removed.endpoint, "a");
    assert_eq!(removed.models, ["a/one"]);
    assert_eq!(removed.aliases, ["first"]);
    assert_eq!(
        doc["endpoint"],
        json!([{"id": "b", "base_url": "https://b.example/v1"}])
    );
    assert_eq!(
        doc["model"],
        json!([{"name": "shared", "endpoints": ["b"]}, {"name": "b/two", "endpoints": ["b"]}])
    );
    assert_eq!(doc["alias"], json!([{"name": "second", "model": "b/two"}]));
    let error = disconnect(&mut doc, "a").unwrap_err();
    assert_eq!(
        refused(&error),
        (
            404,
            "endpoint_not_found",
            "no endpoint `a`".to_owned(),
            String::new()
        )
    );
    disconnect(&mut doc, "b").unwrap();
    assert!(
        !doc.contains_key("endpoint") && !doc.contains_key("model") && !doc.contains_key("alias")
    );
}

#[test]
fn s16_27_s16_32_d445_the_item_s_keys_win_and_sheet_extras_never_conflict() {
    let disk = Map::new();
    let sheet = sheet();
    let mut with_sheet = given("openai", &disk, KeyNow::Missing);
    with_sheet.sheet = Some(&sheet);
    let mut doc = Map::new();
    let cases = [
        (
            json!({"upstream": "gpt-think", "thinking": "never"}),
            json!({"name": "openai/gpt-think", "upstream": "gpt-think", "endpoints": ["openai"],
                "thinking": "never", "kind": "chat", "description": "GPT Think",
                "context": 200_000, "images": true, "max_output": 32_000}),
        ),
        (
            json!({"upstream": "gpt-think", "kind": "embedding"}),
            json!({"name": "openai/gpt-think", "upstream": "gpt-think", "endpoints": ["openai"],
                "kind": "embedding", "description": "GPT Think", "context": 200_000,
                "images": true, "max_output": 32_000}),
        ),
        (
            json!({"upstream": "gpt-think", "context": 1000}),
            json!({"name": "openai/gpt-think", "upstream": "gpt-think", "endpoints": ["openai"],
                "context": 1000, "kind": "chat", "description": "GPT Think", "images": true,
                "thinking": "switchable", "adaptive_thinking": true,
                "effort_levels": ["low", "high"], "default_effort": "high"}),
        ),
        (
            json!({"upstream": "gpt-think", "effort_levels": ["max"]}),
            json!({"name": "openai/gpt-think", "upstream": "gpt-think", "endpoints": ["openai"],
                "effort_levels": ["max"], "kind": "chat", "description": "GPT Think",
                "context": 200_000, "images": true, "max_output": 32_000,
                "thinking": "switchable", "adaptive_thinking": true}),
        ),
    ];
    for (item, expected) in cases {
        doc.clear();
        let sent = body(json!({"api_key": "k", "models": [item.clone()]}));
        connect(&mut doc, sent, &with_sheet).unwrap();
        assert_eq!(doc["model"][0], expected, "{item}");
    }
}

#[test]
fn s16_27_stars_are_no_new_key_and_a_trailing_slash_is_the_same_address() {
    assert_eq!(body(json!({"api_key": "***"})).api_key, None);
    let disk =
        object(json!({"endpoint": [{"id": "local", "base_url": "http://127.0.0.1:11434/v1/"}]}));
    // The hand-written address, sent without its trailing `/`, is the
    // connection's own: allowed.
    let mut doc = disk.clone();
    let sent = body(json!({"base_url": "http://127.0.0.1:11434/v1",
                           "models": [{"upstream": "m", "context": 5}]}));
    connect(&mut doc, sent, &given("local", &disk, KeyNow::Set)).unwrap();
    assert_eq!(doc["endpoint"], disk["endpoint"]);
    // "***" keeps nothing across a new address, and gives no key to a new
    // connection.
    let refusal = |doc: &mut Map<String, Value>, id: &str, sent: Value, key: KeyNow| {
        let error = connect(doc, body(sent), &given(id, &disk, key)).unwrap_err();
        refused(&error).2
    };
    let moved = json!({"base_url": "https://proxy.example/v1", "api_key": "***"});
    assert_eq!(
        refusal(&mut doc, "local", moved, KeyNow::Set),
        "changing the address of `local` clears its saved API key: enter the key again"
    );
    assert_eq!(
        refusal(&mut doc, "openai", json!({"api_key": "***"}), KeyNow::Set),
        "an API key is needed to connect this provider"
    );
}

#[test]
fn s16_27_d449_an_existing_connection_keeps_its_own_address_when_none_is_sent() {
    // SPEC-QUESTIONS.md row 40, the owner's answer (decision 449): a listed
    // provider written by hand with its own address (`openai` through a
    // proxy) keeps that address and its key when models are added.
    let disk = object(json!({"endpoint": [
        {"id": "openai", "base_url": "https://proxy.example/v1"},
    ]}));
    let mut doc = disk.clone();
    let models = json!({"models": [{"upstream": "gpt-x", "context": 8192}]});
    let done = connect(&mut doc, body(models), &given("openai", &disk, KeyNow::Set)).unwrap();
    assert_eq!(done.models, vec![(0, 0)]);
    assert_eq!(doc["endpoint"], disk["endpoint"], "the entry is unchanged");
    // A key that can't be read must still be entered again.
    let error = connect(
        &mut doc,
        body(json!({"models": []})),
        &given("openai", &disk, KeyNow::Reenter),
    )
    .unwrap_err();
    assert_eq!(
        refused(&error).2,
        "the saved API key for `openai` can't be read and must be entered again"
    );
    // An entry with no address of its own takes the list's, as before.
    let disk = object(json!({"endpoint": [{"id": "groq"}]}));
    let mut doc = disk.clone();
    connect(
        &mut doc,
        body(json!({"api_key": "gsk-new"})),
        &given("groq", &disk, KeyNow::Missing),
    )
    .unwrap();
    let listed = BUILT_IN
        .iter()
        .find(|(id, _, _)| *id == "groq")
        .map(|(_, _, address)| *address)
        .unwrap();
    assert_eq!(doc["endpoint"][0]["base_url"], listed);
}
