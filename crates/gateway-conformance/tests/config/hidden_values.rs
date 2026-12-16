//! Milestone 14.1 (feature 26): the values of `[[endpoint]] headers` and of
//! a model's `env` are keys. `GET
//! /admin/config` shows them as `"***"` (S-2.6), and so does every other
//! answer showing the settings: the review, a dry run and a refusal.
//! `"***"` sent back keeps the value for the same connection at the same
//! address and the same model (S-2.7), and is never written. Seen from
//! outside: the answers, the files in the temporary home and the log.

use std::fs;

use gateway_conformance::discovery::{Discovery, log_path, settings_path, start_live};
use gateway_conformance::http::RawResponse;
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome};
use serde_json::{Value, json};

use super::staging::{config, file, files, get, holds, home_with, next, revised, send, stage};

/// A header's value written in the file.
const HEADER: &str = "hdr-marker-5a4b3c2d1e";
/// A model's `env` value written in the file.
const ENV: &str = "env-marker-9f8e7d6c5b";
/// The value `.env` gives the header written as a reference.
const REFERENCED: &str = "ref-marker-1a2b3c4d5e";
/// A header's new value, staged.
const STAGED: &str = "new-marker-0a9b8c7d6e";

/// The settings file: a connection with headers, a model with an `env`.
fn written() -> String {
    file(&format!(
        "\n[[endpoint]]\nid = \"custom\"\nprotocol = \"openai\"\nbase_url = \"https://custom.example/v1\"\n\
         headers = {{ X-Api-Key = \"{HEADER}\", X-Ref = \"${{RGW_REF}}\" }}\n\n\
         [[local_model]]\nname = \"m\"\nsource = \"Qwen/Qwen3-4B-GGUF:Q4_K_M\"\n\
         env = {{ RGW_SECRET_VAR = \"{ENV}\" }}\n"
    ))
}

/// A Gateway for `test` with [`written`] and `.env` beside it.
fn started(test: &str) -> (TestHome, RunningGateway, Discovery) {
    let home = home_with(test, &written());
    fs::write(
        settings_path(&home).with_file_name(".env"),
        format!("RGW_REF={REFERENCED}\n"),
    )
    .unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    (home, gateway, found)
}

/// `PUT path` with `config`, sent with the key.
fn put(found: &Discovery, path: &str, config: &Value) -> RawResponse {
    let body = json!({ "config": config }).to_string();
    send(found, "PUT", path, Some(&body))
}

/// No marker in `text`.
fn no_marker(text: &str) {
    for marker in [HEADER, ENV, REFERENCED, STAGED] {
        assert!(!text.contains(marker), "{marker} in {text}");
    }
}

#[test]
fn s2_6_config_hides_endpoint_header_and_model_env_values() {
    let (home, gateway, found) = started("s2_6_config_hides_endpoint_header_and_model_env");
    let mut answers = Vec::new();
    let shown = get(&found, "/admin/config");
    answers.push(shown.to_string());
    assert_eq!(
        shown["config"]["endpoint"][0]["headers"],
        json!({"X-Api-Key": "***", "X-Ref": "${RGW_REF}"})
    );
    assert_eq!(
        shown["config"]["local_model"][0]["env"],
        json!({"RGW_SECRET_VAR": "***"})
    );
    assert_eq!(
        shown["settings"]["local_model.m.env"]["value"],
        json!({"RGW_SECRET_VAR": "***"})
    );
    // A changed header: the dry run, the staging and the review show it
    // only as "***".
    let mut edited = shown["config"].clone();
    edited["endpoint"][0]["headers"]["X-Api-Key"] = json!(STAGED);
    let dry = put(&found, "/admin/config?dry_run=true", &edited);
    assert_eq!(dry.status, 200, "{}", dry.text());
    answers.push(dry.text());
    let staged = stage(&found, &edited);
    assert_eq!(staged.status, 200, "{}", staged.text());
    answers.push(staged.text());
    let pending = get(&found, "/admin/config-pending");
    answers.push(pending.to_string());
    assert_eq!(pending["changes"][0]["path"], "endpoint.custom.headers");
    assert_eq!(pending["changes"][0]["secret"], true);
    let dry: Value = serde_json::from_str(&answers[1]).unwrap();
    assert_eq!(dry["changes"][0]["secret"], true, "{dry}");
    assert_eq!(
        pending["changes"][0]["pending"],
        json!({"X-Api-Key": "***", "X-Ref": "***"})
    );
    assert_eq!(
        pending["config"]["endpoint"][0]["headers"]["X-Api-Key"],
        "***"
    );
    // Refusals: a changed `env`, a header's "***" with nothing to keep.
    let mut refused = shown["config"].clone();
    refused["local_model"][0]["env"]["RGW_SECRET_VAR"] = json!(STAGED);
    refused["endpoint"][0]["headers"]["X-New"] = json!("***");
    for path in [
        "/admin/config?dry_run=true",
        &revised(&found, "/admin/config"),
    ] {
        let answer = put(&found, path, &refused);
        assert_eq!(answer.status, 422, "{}", answer.text());
        answers.push(answer.text());
    }
    refused["local_model"][0]["env"]["RGW_SECRET_VAR"] = json!("***");
    let answer = stage(&found, &refused);
    assert_eq!(answer.status, 422, "{}", answer.text());
    assert!(
        answer.text().contains("there is no saved value to keep"),
        "{}",
        answer.text()
    );
    answers.push(answer.text());
    answers.push(get(&found, "/admin/config").to_string());
    gateway.kill().unwrap();
    for answer in &answers {
        no_marker(answer);
    }
    let log = fs::read_to_string(log_path(&home)).unwrap_or_default();
    no_marker(&log);
    home.remove().unwrap();
}

#[test]
fn s2_7_stars_sent_back_keep_header_and_env_values() {
    let (home, gateway, found) = started("s2_7_stars_sent_back_keep_header_and_env_values");
    // The settings as shown, sent back with one change, then applied.
    let mut edited = config(&found);
    edited["local"]["max_loaded_models"] = json!(2);
    let answer = stage(&found, &edited);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let applied = send(
        &found,
        "POST",
        &revised(&found, "/admin/config-apply"),
        None,
    );
    assert_eq!(applied.status, 200, "{}", applied.text());
    assert_eq!(
        fs::read_to_string(settings_path(&home)).unwrap(),
        written().replace("max_loaded_models = 1", "max_loaded_models = 2")
    );
    // Sent to another address, the header's value stays behind. (The
    // reference may not follow: milestone 14.2, `config/references.rs`.)
    let mut moved = config(&found);
    moved["endpoint"][0]["base_url"] = json!("https://elsewhere.example/v1");
    moved["endpoint"][0]["headers"]
        .as_object_mut()
        .unwrap()
        .remove("X-Ref");
    let answer = stage(&found, &moved);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let pending = get(&found, "/admin/config-pending");
    assert_eq!(pending["config"]["endpoint"][0]["headers"], json!({}));
    let staged = fs::read_to_string(next(&home)).unwrap();
    assert!(!staged.contains(HEADER), "{staged}");
    gateway.kill().unwrap();
    // A literal "***" is never written into a settings file (the change
    // log shows keys only as "***", E-1.19); no value reaches either log.
    for (path, bytes) in files(home.root()) {
        if path
            .file_name()
            .is_some_and(|name| name == "config-log.jsonl")
        {
            no_marker(&String::from_utf8_lossy(&bytes));
            continue;
        }
        assert!(!holds(&bytes, "\"***\""), "\"***\" in {}", path.display());
    }
    let log = fs::read_to_string(log_path(&home)).unwrap_or_default();
    no_marker(&log);
    home.remove().unwrap();
}
