//! E-1.21: an import stages a key it cannot keep without a value, and keeps
//! the settings only a hand edit changes as they are on disk.

use super::Imported;
use super::Refusal;
use super::files;
use super::import_as;
use super::keep_from_disk;
use super::review::By;
use super::review::Kind;
use super::stage_as;
use crate::settings::apply::test_home::BASE;
use crate::settings::apply::test_home::Home;
use crate::settings::apply::test_home::base;
use serde_json::Value;
use serde_json::json;
use std::fs;
fn body(config: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"config": config})).unwrap()
}

fn import(home: &Home, config: &Value) -> Result<Imported, Refusal> {
    let caller = By::kind(Kind::GatewayKey);
    home.with_place(|place| import_as(place, &body(config), &caller))
        .map(|(_, imported)| imported)
}

/// An export from another computer: keys it held as `"***"`, its own
/// address, a model with an `env`, and a connection with a header.
fn export() -> Value {
    let mut config = base(2);
    config["server"]["bind"] = json!("127.0.0.1:4242");
    config["hf"] = json!({"token": "***"});
    config["endpoint"] = json!([{
        "id": "custom", "protocol": "openai",
        "base_url": "https://custom.example/v1", "api_key": "***",
        "headers": {"X-Team": "***"}
    }]);
    config
}

#[test]
fn e1_21_settings_only_a_hand_edit_changes_are_kept_from_disk() {
    let disk: toml::Table =
        format!("{BASE}\n[[local_model]]\nname = \"m\"\nsource = \"a\"\nenv = {{ A = \"1\" }}\n")
            .parse()
            .unwrap();
    let mut sent = base(1).as_object().unwrap().clone();
    sent["server"]["bind"] = json!("0.0.0.0:9");
    sent["server"]["trust_loopback"] = json!(false);
    sent.insert(
        "local_model".to_owned(),
        json!([{"name": "m", "source": "a", "env": {"B": "***"}},
               {"name": "new", "source": "b", "env": {"C": "3"}}]),
    );
    let kept = keep_from_disk(&mut sent, &disk);
    assert_eq!(
        kept,
        [
            "server.bind",
            "server.trust_loopback",
            "local_model.m.env",
            "local_model.new.env"
        ]
    );
    assert_eq!(sent["server"]["bind"], "127.0.0.1:0");
    assert!(sent["server"].get("trust_loopback").is_none());
    // The env on disk, as GET /admin/config shows it (its values hidden).
    assert_eq!(sent["local_model"][0]["env"], json!({"A": "***"}));
    assert!(sent["local_model"][1].get("env").is_none());
    // As on disk already: nothing to keep.
    let mut same = base(1).as_object().unwrap().clone();
    assert!(keep_from_disk(&mut same, &disk).is_empty());
}

#[test]
fn e1_21_an_import_stages_keys_it_cannot_keep_without_a_value() {
    let home = Home::new("import-missing", BASE);
    // As a normal write, every "***" with nothing to keep is refused.
    let caller = By::kind(Kind::GatewayKey);
    let refused = home.with_place(|place| stage_as(place, &body(&export()), &caller));
    assert!(matches!(refused, Err(Refusal::Rejected(_))), "{refused:?}");
    let imported = import(&home, &export()).unwrap();
    assert_eq!(
        imported.secrets_missing,
        [
            "hf.token",
            "endpoint.custom.api_key",
            "endpoint.custom.headers.X-Team"
        ]
    );
    assert_eq!(imported.kept_from_disk, ["server.bind"]);
    let staged = fs::read_to_string(files::next_file(&home.settings_file)).unwrap();
    assert!(!staged.contains("***"), "{staged}");
    assert!(!staged.contains("X-Team"), "{staged}");
    assert!(!staged.contains("token"), "{staged}");
    assert!(staged.contains("bind = \"127.0.0.1:0\""), "{staged}");
    assert!(staged.contains("max_loaded_models = 2"), "{staged}");
    // The file's own key is kept, as written.
    assert!(staged.contains("apply-test-key-0123"), "{staged}");
}

#[test]
fn e1_21_an_import_keeps_a_key_this_computer_has() {
    let home = Home::new("import-kept", BASE);
    home.stage(&json!({
        "config-version": 0,
        "server": {"bind": "127.0.0.1:0", "api_key": "***"},
        "local": {"max_loaded_models": 1},
        "hf": {"token": "hf_import_marker_token_01"}
    }));
    home.apply().unwrap();
    let imported = import(&home, &export()).unwrap();
    assert_eq!(
        imported.secrets_missing,
        ["endpoint.custom.api_key", "endpoint.custom.headers.X-Team"]
    );
}

#[test]
fn e1_21_decision_406_an_import_may_not_add_a_reference() {
    let home = Home::new("import-reference", BASE);
    let mut config = base(2);
    config["ui"] = json!({"favorite_models": ["${RGW_IMPORT}"]});
    let refused = import(&home, &config);
    let Err(Refusal::Rejected(refused)) = refused else {
        panic!("{refused:?}");
    };
    assert!(
        refused
            .message
            .contains("a ${...} reference can only be added by editing gateway.toml"),
        "{}",
        refused.message
    );
    assert!(!files::next_file(&home.settings_file).exists());
}

#[test]
fn e1_21_a_key_left_behind_by_a_changed_address_is_listed_as_missing() {
    let written = format!(
        "{BASE}\n[[endpoint]]\nid = \"custom\"\nprotocol = \"openai\"\n\
         base_url = \"https://here.example/v1\"\napi_key = \"key-here-0001\"\n\
         headers = {{ X-Team = \"team-here\" }}\n"
    );
    let home = Home::new("import-moved", &written);
    let imported = import(&home, &export()).unwrap();
    assert_eq!(
        imported.secrets_missing,
        [
            "hf.token",
            "endpoint.custom.api_key",
            "endpoint.custom.headers.X-Team"
        ]
    );
    let staged = fs::read_to_string(files::next_file(&home.settings_file)).unwrap();
    assert!(!staged.contains("key-here-0001"), "{staged}");
    assert!(!staged.contains("team-here"), "{staged}");
}

#[test]
fn e1_21_a_setting_kept_from_disk_keeps_its_hand_written_reference() {
    let home = Home::new("import-kept-reference", BASE);
    // An edit staged, then a reference written by hand into a setting
    // only a hand edit changes.
    home.stage(&base(3));
    fs::write(
        home.settings_file.with_file_name(".env"),
        "RGW_BASE=https://hub.example\n",
    )
    .unwrap();
    let text = home.text();
    fs::write(
        &home.settings_file,
        format!("{text}\n[hf]\nbase_url = \"${{RGW_BASE}}\"\n"),
    )
    .unwrap();
    let mut config = base(2);
    config["hf"] = json!({"base_url": "https://elsewhere.example"});
    let imported = import(&home, &config).unwrap();
    assert_eq!(imported.kept_from_disk, ["hf.base_url"]);
    let staged = fs::read_to_string(files::next_file(&home.settings_file)).unwrap();
    assert!(staged.contains("${RGW_BASE}"), "{staged}");
}
