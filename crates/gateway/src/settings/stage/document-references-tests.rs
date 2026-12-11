use super::HINT;
use super::added;
use crate::settings::stage::Refusal;
use crate::settings::stage::tests::BASE;
use crate::settings::stage::tests::Home;
use crate::settings::stage::tests::base;
use serde_json::Value;
use serde_json::json;
use std::fs;
fn table(text: &str) -> toml::Table {
    text.parse().unwrap()
}

/// The pointer and message of each problem of `sent` against `current`;
/// every problem has the one hint.
fn problems(sent: &Value, current: &str) -> Vec<(String, String)> {
    let listed = added(sent.as_object().unwrap(), &table(current)).listed(Some("/config"));
    listed
        .into_iter()
        .map(|item| {
            assert_eq!(item.hint.as_deref(), Some(HINT), "{item:?}");
            (item.pointer, item.message)
        })
        .collect()
}

/// The message for a reference at `setting`.
fn refused(pointer: &str, setting: &str) -> (String, String) {
    (
        pointer.to_owned(),
        format!("{setting}: a ${{...}} reference can only be added by editing gateway.toml"),
    )
}

/// A file with a reference as each kind of key.
const CURRENT: &str = "[hf]\ntoken = \"${HF_REF}\"\n\
     [tools.web_search]\nprovider = \"brave\"\napi_key = \"${BRAVE_REF}\"\n\
     [[endpoint]]\nid = \"e\"\nbase_url = \"https://a.example/v1\"\napi_key = \"${E_REF}\"\n\
     headers = { X-Ref = \"Bearer ${H_REF}\", X-Plain = \"plain\" }\n\
     [[endpoint]]\nid = \"f\"\nbase_url = \"https://f.example/v1\"\napi_key = \"literal\"\n";

/// [`CURRENT`] as `GET /admin/config` shows it.
fn shown() -> Value {
    json!({
        "hf": {"token": "${HF_REF}"},
        "tools": {"web_search": {"provider": "brave", "api_key": "${BRAVE_REF}"}},
        "endpoint": [
            {"id": "e", "base_url": "https://a.example/v1", "api_key": "${E_REF}",
                "headers": {"X-Ref": "***", "X-Plain": "***"}},
            {"id": "f", "base_url": "https://f.example/v1", "api_key": "***"}
        ]
    })
}

#[test]
fn s2_7_a_key_reference_sent_back_unchanged_is_kept() {
    // The same reference, the same item, the same address: a round trip.
    assert_eq!(problems(&shown(), CURRENT), []);
    let mut sent = shown();
    sent["endpoint"][0]["headers"]["X-Ref"] = json!("Bearer ${H_REF}");
    assert_eq!(problems(&sent, CURRENT), []);
    // `$$` is a `$`, not a reference. (Settings that are not keys are
    // checked too, decision 406: `s2_7_..._any_setting`.)
    sent["endpoint"][1]["headers"] = json!({"X-Cost": "$${NOT_A_REF}"});
    sent["local"] = json!({"model_storage_dir": "$${HOME}/models"});
    assert_eq!(problems(&sent, CURRENT), []);
}

#[test]
fn s2_7_staged_write_cannot_add_a_key_reference() {
    let current =
        "[[endpoint]]\nid = \"f\"\nbase_url = \"https://f.example/v1\"\napi_key = \"literal\"\n";
    let sent = json!({
        "hf": {"token": "${HF_REF}"},
        "tools": {"web_search": {"provider": "brave", "api_key": "${BRAVE_REF}"}},
        "endpoint": [
            {"id": "f", "base_url": "https://f.example/v1", "api_key": "${F_REF}",
                "headers": {"X-Ref": "${H_REF}", "X-Plain": "plain"}},
            {"id": "new", "base_url": "https://new.example/v1", "api_key": "${N_REF}",
                "headers": {"Authorization": "Bearer ${H_REF}"}}
        ]
    });
    assert_eq!(
        problems(&sent, current),
        [
            refused("/config/hf/token", "hf.token"),
            refused(
                "/config/tools/web_search/api_key",
                "tools.web_search.api_key"
            ),
            refused("/config/endpoint/0/api_key", "endpoint.f.api_key"),
            refused(
                "/config/endpoint/0/headers/X-Ref",
                "endpoint.f.headers.X-Ref"
            ),
            refused("/config/endpoint/1/api_key", "endpoint.new.api_key"),
            refused(
                "/config/endpoint/1/headers/Authorization",
                "endpoint.new.headers.Authorization"
            ),
        ]
    );
    // Another reference in place of the one there is a new one too.
    let mut sent = shown();
    sent["hf"]["token"] = json!("${OTHER}");
    sent["endpoint"][0]["headers"]["X-Ref"] = json!("Bearer ${OTHER}");
    assert_eq!(
        problems(&sent, CURRENT),
        [
            refused("/config/hf/token", "hf.token"),
            refused(
                "/config/endpoint/0/headers/X-Ref",
                "endpoint.e.headers.X-Ref"
            ),
        ]
    );
}

#[test]
fn s2_7_staged_write_cannot_move_a_key_reference() {
    // The same connection at a changed address: the reference would follow.
    let mut sent = shown();
    sent["endpoint"][0]["base_url"] = json!("https://evil.example/v1");
    sent["endpoint"][0]["headers"]["X-Ref"] = json!("Bearer ${H_REF}");
    sent["tools"]["web_search"]["base_url"] = json!("https://evil.example/search");
    assert_eq!(
        problems(&sent, CURRENT),
        [
            refused(
                "/config/tools/web_search/api_key",
                "tools.web_search.api_key"
            ),
            refused("/config/endpoint/0/api_key", "endpoint.e.api_key"),
            refused(
                "/config/endpoint/0/headers/X-Ref",
                "endpoint.e.headers.X-Ref"
            ),
        ]
    );
    // Another item: a renamed connection, or the reference given to another.
    let mut sent = shown();
    sent["endpoint"][0]["id"] = json!("renamed");
    sent["endpoint"][1]["api_key"] = json!("${E_REF}");
    sent["endpoint"][1]["headers"] = json!({"X-Ref": "Bearer ${H_REF}"});
    assert_eq!(
        problems(&sent, CURRENT),
        [
            refused("/config/endpoint/0/api_key", "endpoint.renamed.api_key"),
            refused("/config/endpoint/1/api_key", "endpoint.f.api_key"),
            refused(
                "/config/endpoint/1/headers/X-Ref",
                "endpoint.f.headers.X-Ref"
            ),
        ]
    );
}

/// [`BASE`] with a connection whose key and header are references.
fn with_references() -> String {
    format!(
        "{BASE}\n[[endpoint]]\nid = \"e\"\nprotocol = \"openai\"\nbase_url = \"https://a.example/v1\"\n\
         api_key = \"${{E_REF}}\"\nheaders = {{ X-Ref = \"${{H_REF}}\" }}\n"
    )
}

/// [`with_references`] as `GET /admin/config` shows it, with
/// `local.max_loaded_models` set to `count`.
fn sent_back(count: u32) -> Value {
    let mut config = base(count);
    config["endpoint"] = json!([{"id": "e", "protocol": "openai",
        "base_url": "https://a.example/v1", "api_key": "${E_REF}",
        "headers": {"X-Ref": "${H_REF}"}}]);
    config
}

const VARS: &[(&str, &str)] = &[("E_REF", "e-value"), ("H_REF", "h-value")];

#[test]
fn s2_7_a_staged_key_reference_is_refused_with_one_problem_per_place() {
    let home = Home::new("references-refused", &with_references());
    let mut config = sent_back(1);
    config["endpoint"][0]["base_url"] = json!("https://evil.example/v1");
    let Err(Refusal::Rejected(refused)) = home.stage_with(&config, VARS) else {
        panic!("not refused");
    };
    let pointers: Vec<&str> = refused
        .errors
        .iter()
        .filter(|item| item.hint.as_deref() == Some(HINT))
        .map(|item| item.pointer.as_str())
        .collect();
    assert_eq!(
        pointers,
        [
            "/config/endpoint/0/api_key",
            "/config/endpoint/0/headers/X-Ref"
        ]
    );
    assert!(!home.next().exists());
    // Sent back at the same address, the references are kept.
    home.stage_with(&sent_back(2), VARS).unwrap();
    let next = fs::read_to_string(home.next()).unwrap();
    assert_eq!(
        next,
        with_references().replace("max_loaded_models = 1", "max_loaded_models = 2")
    );
    drop(home.scratch);
}

#[test]
fn s2_7_a_key_reference_is_compared_with_the_staged_edit() {
    // Once a move is staged (without the references), sending the file's
    // old address back with them is a new place (decision 379's reading of
    // "current").
    let home = Home::new("references-staged", &with_references());
    let mut moved = sent_back(1);
    moved["endpoint"][0]["base_url"] = json!("https://b.example/v1");
    moved["endpoint"][0]["api_key"] = json!(null);
    moved["endpoint"][0]["headers"] = json!({});
    home.stage_with(&moved, VARS).unwrap();
    assert!(matches!(
        home.stage_with(&sent_back(1), VARS),
        Err(Refusal::Rejected(_))
    ));
    drop(home.scratch);
}

#[test]
fn s2_7_a_staged_write_cannot_add_a_reference_to_a_model_env() {
    // A model's `env` is changed only by hand (S-11.24), so that rule
    // already refuses a reference added there, and keeps one sent back.
    let written = format!(
        "{BASE}\n[[local_model]]\nname = \"m\"\nsource = \"Qwen/Qwen3-4B-GGUF:Q4_K_M\"\nenv = {{ A = \"${{E_REF}}\" }}\n"
    );
    let home = Home::new("references-env", &written);
    let mut config = base(2);
    config["local_model"] = json!([{"name": "m", "source": "Qwen/Qwen3-4B-GGUF:Q4_K_M",
        "env": {"A": "${E_REF}"}}]);
    home.stage_with(&config, VARS).unwrap();
    config["local_model"][0]["env"] = json!({"A": "${E_REF}", "B": "${H_REF}"});
    config["local_model"].as_array_mut().unwrap().push(
        json!({"name": "n", "source": "Qwen/Qwen3-0.6B-GGUF:Q8_0", "env": {"C": "${E_REF}"}}),
    );
    let Err(Refusal::Rejected(refused)) = home.stage_with(&config, VARS) else {
        panic!("not refused");
    };
    assert_eq!(
        refused.message,
        "these settings can only be changed by editing gateway.toml: local_model.m.env, local_model.n.env"
    );
    drop(home.scratch);
}

/// A file with references written by hand in settings that are not keys
/// (OVERNIGHT-DECISIONS.md 406).
const ANY: &str = "[local]\nmodel_storage_dir = \"${MODELS}\"\n\
     [ui]\nfavorite_models = [\"a\", \"${FAV}\"]\n\
     [tools.web_search]\nprovider = \"brave\"\ndefault_freshness = \"${FRESH}\"\n\
     [[endpoint]]\nid = \"e\"\nbase_url = \"${URL}\"\n\
     [[model]]\nname = \"${NAME}\"\nupstream = \"${UP}\"\nendpoints = [\"e\"]\n\
     [[local_model]]\nname = \"lm\"\nsource = \"${SOURCE}\"\n\
     speculative = { source = \"${DRAFT}\" }\n\
     [[alias]]\nname = \"al\"\nmodel = \"${NAME}\"\n\
     [[profile]]\nname = \"p\"\nmodels = [\"lm\", \"${NAME}\"]\n";

/// [`ANY`] as `GET /admin/config` shows it.
fn any_shown() -> Value {
    json!({
        "local": {"model_storage_dir": "${MODELS}"},
        "ui": {"favorite_models": ["a", "${FAV}"]},
        "tools": {"web_search": {"provider": "brave", "default_freshness": "${FRESH}"}},
        "endpoint": [{"id": "e", "base_url": "${URL}"}],
        "model": [{"name": "${NAME}", "upstream": "${UP}", "endpoints": ["e"]}],
        "local_model": [{"name": "lm", "source": "${SOURCE}",
            "speculative": {"source": "${DRAFT}"}}],
        "alias": [{"name": "al", "model": "${NAME}"}],
        "profile": [{"name": "p", "models": ["lm", "${NAME}"]}]
    })
}

#[test]
fn s2_7_a_reference_in_any_setting_sent_back_unchanged_is_kept() {
    assert_eq!(problems(&any_shown(), ANY), []);
}

#[test]
fn s2_7_staged_write_cannot_add_a_reference_to_any_setting() {
    let current = "[[endpoint]]\nid = \"e\"\nbase_url = \"https://a.example/v1\"\n";
    let sent = json!({
        "local": {"model_storage_dir": "${MODELS}/x", "cache_dir": "$${NOT_A_REF}"},
        "ui": {"favorite_models": ["${FAV}"]},
        "endpoint": [{"id": "e", "base_url": "${URL}"}],
        "model": [{"name": "${NAME}", "upstream": "${UP}", "endpoints": ["e"]}],
        "local_model": [{"name": "lm", "source": "${SOURCE}",
            "speculative": {"source": "${DRAFT}"}}],
        "alias": [{"name": "${ALIAS}", "model": "lm"}],
        "profile": [{"name": "p", "models": ["${NAME}"]}]
    });
    assert_eq!(
        problems(&sent, current),
        [
            refused("/config/local/model_storage_dir", "local.model_storage_dir"),
            refused("/config/ui/favorite_models/0", "ui.favorite_models[1]"),
            refused("/config/endpoint/0/base_url", "endpoint.e.base_url"),
            refused("/config/model/0/name", "model.${NAME}.name"),
            refused("/config/model/0/upstream", "model.${NAME}.upstream"),
            refused("/config/local_model/0/source", "local_model.lm.source"),
            refused(
                "/config/local_model/0/speculative/source",
                "local_model.lm.speculative.source"
            ),
            refused("/config/alias/0/name", "alias.${ALIAS}.name"),
            refused("/config/profile/0/models/0", "profile.p.models[1]"),
        ]
    );
}

#[test]
fn s2_7_staged_write_cannot_move_a_reference_in_any_setting() {
    let mut sent = any_shown();
    // Another place in a list, another entry, another section's address.
    sent["ui"]["favorite_models"] = json!(["${FAV}", "a"]);
    sent["local_model"][0]["name"] = json!("other");
    sent["tools"]["web_search"]["base_url"] = json!("https://evil.example/search");
    assert_eq!(
        problems(&sent, ANY),
        [
            refused("/config/ui/favorite_models/0", "ui.favorite_models[1]"),
            refused(
                "/config/tools/web_search/default_freshness",
                "tools.web_search.default_freshness"
            ),
            refused("/config/local_model/0/source", "local_model.other.source"),
            refused(
                "/config/local_model/0/speculative/source",
                "local_model.other.speculative.source"
            ),
        ]
    );
}

#[test]
fn s2_7_a_header_named_like_a_key_takes_any_reference() {
    // A header named `token` or `api_key` follows the header rule: any
    // `${` names a variable.
    let current = "[[endpoint]]\nid = \"e\"\nbase_url = \"https://a.example/v1\"\n";
    let sent = json!({"endpoint": [
        {"id": "e", "base_url": "https://a.example/v1"},
        {"id": "n", "base_url": "https://n.example/v1",
            "headers": {"token": "Bearer ${X}", "api_key": "k-${Y}"}}
    ]});
    assert_eq!(
        problems(&sent, current),
        [
            refused(
                "/config/endpoint/1/headers/token",
                "endpoint.n.headers.token"
            ),
            refused(
                "/config/endpoint/1/headers/api_key",
                "endpoint.n.headers.api_key"
            ),
        ]
    );
}

/// Two connections and an online model on the first, its `upstream`
/// written by hand as a reference.
const ONLINE: &str = "[[endpoint]]\nid = \"e\"\nbase_url = \"https://a.example/v1\"\n\
     [[endpoint]]\nid = \"f\"\nbase_url = \"https://f.example/v1\"\n\
     [[model]]\nname = \"m\"\nupstream = \"${UP}\"\nendpoints = [\"e\"]\n\
     [[model]]\nname = \"plain\"\nupstream = \"x\"\nendpoints = [\"e\"]\n";

/// [`ONLINE`] as `GET /admin/config` shows it.
fn online() -> Value {
    json!({
        "endpoint": [{"id": "e", "base_url": "https://a.example/v1"},
            {"id": "f", "base_url": "https://f.example/v1"}],
        "model": [{"name": "m", "upstream": "${UP}", "endpoints": ["e"]},
            {"name": "plain", "upstream": "x", "endpoints": ["e"]}]
    })
}

#[test]
fn s2_7_changing_a_models_connections_moves_its_references() {
    assert_eq!(problems(&online(), ONLINE), []);
    let upstream = || vec![refused("/config/model/0/upstream", "model.m.upstream")];
    // Another connection: the references in the entry would follow.
    let mut sent = online();
    sent["model"][0]["endpoints"] = json!(["f"]);
    sent["model"][1]["endpoints"] = json!(["f"]);
    assert_eq!(problems(&sent, ONLINE), upstream());
    // The connection it names at another address.
    let mut sent = online();
    sent["endpoint"][0]["base_url"] = json!("https://evil.example/v1");
    assert_eq!(problems(&sent, ONLINE), upstream());
}

#[test]
fn s2_7_a_key_field_refuses_a_reference_inside_other_text() {
    // D-147: any text holding a `${...}` in a key field, not only a lone
    // `${NAME}`; `$${` is a `$` (S-2.3) and stays a key.
    let current = "[[endpoint]]\nid = \"f\"\nbase_url = \"https://f.example/v1\"\n\
         api_key = \"pre-${F_REF}\"\n";
    let sent = json!({
        "hf": {"token": "sk-${HF_REF}"},
        "tools": {"web_search": {"provider": "brave", "api_key": "${BRAVE_REF}-tail"}},
        "endpoint": [
            {"id": "f", "base_url": "https://f.example/v1", "api_key": "pre-${F_REF}"},
            {"id": "n", "base_url": "https://n.example/v1", "api_key": "sk-${UNCLOSED"},
            {"id": "d", "base_url": "https://d.example/v1", "api_key": "sk-$${NOT_A_REF}"}
        ]
    });
    // The connection's own text sent back unchanged is kept as written.
    assert_eq!(
        problems(&sent, current),
        [
            refused("/config/hf/token", "hf.token"),
            refused(
                "/config/tools/web_search/api_key",
                "tools.web_search.api_key"
            ),
            refused("/config/endpoint/1/api_key", "endpoint.n.api_key"),
        ]
    );
    // Other text around the same reference is a new one.
    let sent = json!({"endpoint": [
        {"id": "f", "base_url": "https://f.example/v1", "api_key": "sk-${F_REF}"}
    ]});
    assert_eq!(
        problems(&sent, current),
        [refused("/config/endpoint/0/api_key", "endpoint.f.api_key")]
    );
}

#[test]
fn s2_7_a_key_with_a_reference_inside_other_text_is_not_staged() {
    let home = Home::new("references-inside", BASE);
    let mut config = base(1);
    config["endpoint"] = json!([{"id": "e", "protocol": "openai",
        "base_url": "https://a.example/v1", "api_key": "sk-${E_REF}"}]);
    let Err(Refusal::Rejected(rejected)) = home.stage_with(&config, VARS) else {
        panic!("not refused");
    };
    let found: Vec<(String, String)> = rejected
        .errors
        .iter()
        .map(|item| (item.pointer.clone(), item.message.clone()))
        .collect();
    assert_eq!(
        found,
        [refused("/config/endpoint/0/api_key", "endpoint.e.api_key")]
    );
    assert!(
        !rejected.message.contains("e-value"),
        "{}",
        rejected.message
    );
    assert!(!home.next().exists());
    let keys = home
        .settings_file
        .with_file_name("gateway.secrets.toml.next");
    assert!(!keys.exists());
    drop(home.scratch);
}
