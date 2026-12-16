//! E-1.5: a staging refusal lists every problem with a pointer into the
//! body as sent, and an apply's (which sends no body) with `""`.

use super::Refusal;
use super::tests::BASE;
use super::tests::Home;
use super::tests::base;
use crate::http::error::ErrorItem;
use serde_json::json;
/// The list of a refusal.
fn listed(refusal: Result<Vec<std::path::PathBuf>, Refusal>) -> Vec<ErrorItem> {
    match refusal {
        Err(Refusal::Rejected(refused) | Refusal::SetByEnvironment(refused)) => refused.errors,
        other => panic!("not refused with a list: {other:?}"),
    }
}

/// The pointer and hint of the problem whose message starts with `start`.
fn find(errors: &[ErrorItem], start: &str) -> (String, Option<String>) {
    let found = errors
        .iter()
        .find(|item| item.message.starts_with(start))
        .unwrap_or_else(|| panic!("no {start:?} in {errors:?}"));
    (found.pointer.clone(), found.hint.clone())
}

#[test]
fn e1_5_a_staging_refusal_points_into_the_document_as_sent() {
    let home = Home::new("e1_5_points", BASE);
    let mut config = base(1);
    config["timeouts"] = json!({"load_stall_seconds": 0});
    config["local_model"] = json!([
        {"name": "a", "source": "C:/m/a.gguf"},
        {"name": "b", "source": "C:/m/b.gguf", "context": 0}
    ]);
    config["endpoint"] = json!([
        {"id": "e", "protocol": "openai", "base_url": "https://x.example", "api_key": "***"}
    ]);
    config["profile"] = json!([{"name": "p", "models": ["a", "nope"]}]);
    let Err(Refusal::Rejected(refused)) = home.stage(&config) else {
        panic!("not rejected");
    };
    // `error.message` stays S-2.4's joined message, of the same problems.
    let joined: Vec<&str> = refused
        .errors
        .iter()
        .map(|item| item.message.as_str())
        .collect();
    assert!(refused.message.ends_with(&joined.join("; ")), "{refused:?}");
    let errors = refused.errors;
    for (start, pointer) in [
        (
            "timeouts.load_stall_seconds",
            "/config/timeouts/load_stall_seconds",
        ),
        ("local_model \"b\"", "/config/local_model/1/context"),
        ("endpoint.e.api_key", "/config/endpoint/0/api_key"),
        ("profile \"p\" names \"nope\"", "/config/profile/0/models/1"),
    ] {
        assert_eq!(find(&errors, start).0, pointer, "{start}");
    }
    assert_eq!(
        find(&errors, "timeouts.load_stall_seconds").1,
        None,
        "a check with no hint gives null"
    );
    assert!(find(&errors, "endpoint.e.api_key").1.is_some());
    assert!(!home.next().exists());
    drop(home.scratch);
}

#[test]
fn e1_5_refusals_before_the_checks_point_at_their_settings() {
    let home = Home::new("e1_5_before", BASE);
    let mut config = base(1);
    config["active_profile"] = json!("default");
    let errors = listed(home.stage(&config));
    assert_eq!(errors.len(), 1);
    assert_eq!(find(&errors, "active_profile").0, "/config/active_profile");
    // A hand-edit-only setting: one problem for each, with a hint.
    let mut config = base(1);
    config["server"]["bind"] = json!("0.0.0.0:0");
    config["server"]["trust_loopback"] = json!(false);
    let errors = listed(home.stage(&config));
    let pointers: Vec<&str> = errors.iter().map(|item| item.pointer.as_str()).collect();
    assert_eq!(
        pointers,
        ["/config/server/bind", "/config/server/trust_loopback"]
    );
    assert_eq!(
        errors[0].message,
        "these settings can only be changed by editing gateway.toml: server.bind"
    );
    assert!(errors.iter().all(|item| item.hint.is_some()));
    // A value an environment variable decides.
    let mut config = base(1);
    config["hf"] = json!({"cache_dir": "C:/elsewhere"});
    let errors = listed(home.stage_with(&config, &[("HF_HOME", "C:/hf")]));
    assert_eq!(
        find(&errors, "The Hugging Face cache").0,
        "/config/hf/cache_dir"
    );
    drop(home.scratch);
}

#[test]
fn e1_5_no_key_sent_is_in_a_refusal() {
    let home = Home::new("e1_5_no_key", BASE);
    let marker = "hf_e1_5_marker_key_never_shown";
    let mut config = base(1);
    config["hf"] = json!({"token": marker});
    config["timeouts"] = json!({"keepalive_seconds": 0});
    config["endpoint"] = json!([
        {"id": "e", "protocol": "nope", "base_url": "https://x.example", "api_key": marker}
    ]);
    let refused = home.stage(&config);
    let shown = format!("{refused:?}");
    assert!(matches!(refused, Err(Refusal::Rejected(_))), "{shown}");
    assert!(!shown.contains(marker), "{shown}");
    drop(home.scratch);
}

#[test]
fn e1_5_a_changed_env_points_at_its_entry_as_sent() {
    let models = "[[local_model]]\nname = \"a\"\nsource = \"C:/m/a.gguf\"\n\
        [[local_model]]\nname = \"m\"\nsource = \"C:/m/m.gguf\"\nenv = { A = \"1\" }\n";
    let home = Home::new("e1_5_env", &format!("{BASE}{models}"));
    let mut config = base(1);
    config["local_model"] = json!([
        {"name": "a", "source": "C:/m/a.gguf"},
        {"name": "m", "source": "C:/m/m.gguf", "env": {"A": "2"}}
    ]);
    let errors = listed(home.stage(&config));
    assert_eq!(
        find(&errors, "these settings").0,
        "/config/local_model/1/env"
    );
    drop(home.scratch);
}

#[test]
fn e1_5_neither_the_gateway_key_nor_a_dot_env_value_is_in_a_refusal() {
    let home = Home::new("e1_5_no_key_or_env", BASE);
    let env_value = "env-value-e1-5-marker-0001";
    let dot_env = home.next().with_file_name(".env");
    std::fs::write(&dot_env, format!("E1_5_KEY={env_value}\n")).unwrap();
    let mut config = base(1);
    config["timeouts"] = json!({"keepalive_seconds": 0});
    config["endpoint"] = json!([
        {"id": "e", "protocol": "nope", "base_url": "https://x.example", "api_key": "${E1_5_KEY}"}
    ]);
    let mut refusals = vec![format!("{:?}", home.stage(&config))];
    // A changed Gateway key is a hand edit: named, never shown.
    config["server"]["api_key"] = json!("typed-gateway-key-e1-5");
    refusals.push(format!("{:?}", home.stage(&config)));
    for shown in &refusals {
        assert!(shown.contains("Rejected"), "{shown}");
        for secret in [env_value, "stage-test-key-0123", "typed-gateway-key-e1-5"] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
    }
    drop(home.scratch);
}

#[test]
fn e1_5_an_overlap_points_at_the_folder_setting_sent() {
    let home = Home::new("e1_5_overlap", BASE);
    let mut config = base(1);
    let cache = home.scratch.join(".runvil").join("models").join("hub");
    std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
    // Only the cache is in the document: the overlap points at it.
    config["hf"] = json!({"cache_dir": cache.to_string_lossy()});
    let errors = listed(home.stage(&config));
    assert_eq!(
        find(&errors, "local.model_storage_dir").0,
        "/config/hf/cache_dir"
    );
    // With the models folder sent too, at that one.
    config["local"]["model_storage_dir"] = json!(cache.parent().unwrap().to_string_lossy());
    let errors = listed(home.stage(&config));
    assert_eq!(
        find(&errors, "local.model_storage_dir").0,
        "/config/local/model_storage_dir"
    );
    drop(home.scratch);
}

#[test]
fn s2_12_a_staging_refusal_never_shows_a_variables_value() {
    // 14.2 review, finding 2: a name that is a reference is quoted as
    // written, never as the value it gives.
    let home = Home::new("s2_12_no_value", BASE);
    let marker = "env-marker-3e2d1c0b9a";
    let mut config = base(1);
    config["model"] = json!([{"name": "${S2_12_NAME}"}]);
    config["alias"] = json!([{"name": "${S2_12_NAME}!", "model": ""}]);
    let refusal = home.stage_with(&config, &[("S2_12_NAME", marker)]);
    let Err(Refusal::Rejected(refused)) = refusal else {
        panic!("not refused: {refusal:?}");
    };
    let shown = format!("{refused:?}");
    assert!(!shown.contains(marker), "{shown}");
    assert!(shown.contains("${S2_12_NAME}"), "{shown}");
    drop(home.scratch);
}
