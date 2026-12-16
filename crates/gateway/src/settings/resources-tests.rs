//! E-1.6: the engine every resource route shares: JSON Merge Patch, the
//! settings a write changes (the staged edit, else the file, as
//! `GET /admin/config` shows them) and the pointers of a refusal.

use super::current;
use super::merge_patch;
use crate::http::error::ErrorItem;
use crate::llama::scratch::Scratch;
use crate::settings::problem::Refused;
use crate::settings::stage::Refusal;
use crate::settings::stage::files;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Who;
use crate::settings::stage::routes::Failed;
use gateway_secrets::SecretStore as Store;
use serde_json::Value;
use serde_json::json;
use std::fs;
/// RFC 7396's own examples (its appendix A), and a patch that is not an
/// object replacing the whole target.
#[test]
fn e1_6_patch_is_json_merge_patch() {
    for (target, patch, result) in [
        (json!({"a": "b"}), json!({"a": "c"}), json!({"a": "c"})),
        (
            json!({"a": "b"}),
            json!({"b": "c"}),
            json!({"a": "b", "b": "c"}),
        ),
        (json!({"a": "b"}), json!({"a": null}), json!({})),
        (
            json!({"a": "b", "b": "c"}),
            json!({"a": null}),
            json!({"b": "c"}),
        ),
        (json!({"a": ["b"]}), json!({"a": "c"}), json!({"a": "c"})),
        (json!({"a": "c"}), json!({"a": ["b"]}), json!({"a": ["b"]})),
        (
            json!({"a": {"b": "c"}}),
            json!({"a": {"b": "d", "c": null}}),
            json!({"a": {"b": "d"}}),
        ),
        (
            json!({"a": [{"b": "c"}]}),
            json!({"a": [1]}),
            json!({"a": [1]}),
        ),
        (json!(["a", "b"]), json!(["c", "d"]), json!(["c", "d"])),
        (json!({"a": "b"}), json!(["c"]), json!(["c"])),
        (json!({"a": "foo"}), json!(null), json!(null)),
        (json!({"a": "foo"}), json!("bar"), json!("bar")),
        (
            json!({"e": null}),
            json!({"a": 1}),
            json!({"e": null, "a": 1}),
        ),
        (
            json!([1, 2]),
            json!({"a": "b", "c": null}),
            json!({"a": "b"}),
        ),
        (
            json!({}),
            json!({"a": {"bb": {"ccc": null}}}),
            json!({"a": {"bb": {}}}),
        ),
    ] {
        let mut merged = target.clone();
        merge_patch(&mut merged, &patch);
        assert_eq!(merged, result, "{target} with {patch}");
    }
}

/// A settings file and its saved keys in a scratch folder.
fn home(test: &str, written: &str) -> (Scratch, std::path::PathBuf, Store) {
    let scratch = Scratch::new(&format!("resources-{test}"));
    let state = scratch.join(".runvil");
    fs::create_dir(&state).unwrap();
    let settings_file = state.join("gateway.toml");
    fs::write(&settings_file, written).unwrap();
    let store = Store::new(state.join("gateway.secrets.toml"), state.join("secret.key"));
    (scratch, settings_file, store)
}

const FILE: &str = "config-version = 0\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"resources-key-0123456789\"\n[local]\nmax_loaded_models = 1\n";

#[test]
fn e1_6_a_write_changes_the_file_as_get_config_shows_it_when_nothing_is_staged() {
    let (scratch, settings_file, store) = home("file", FILE);
    store
        .save("hf.token", "hf_saved_token_marker_0001")
        .unwrap();
    let found = current(&settings_file, &store).unwrap();
    assert_eq!(
        Value::Object(found),
        json!({
            "config-version": 0,
            "server": {"bind": "127.0.0.1:0", "api_key": "***"},
            "local": {"max_loaded_models": 1},
            "hf": {"token": "***"}
        })
    );
    drop(scratch);
}

#[test]
fn e1_6_a_write_changes_the_staged_edit_when_there_is_one_hand_edit_settings_from_disk() {
    let (scratch, settings_file, store) = home("staged", FILE);
    // A staged edit whose `bind` a hand edit has since changed on disk.
    let staged = FILE.replace("max_loaded_models = 1", "max_loaded_models = 3");
    let who = Who::new(&By::kind(crate::settings::stage::review::Kind::GatewayKey));
    files::write_by(&settings_file, &store, (&staged, FILE), None, &who).unwrap();
    let edited = FILE.replace("127.0.0.1:0", "127.0.0.1:9000");
    fs::write(&settings_file, edited).unwrap();
    let found = current(&settings_file, &store).unwrap();
    assert_eq!(found["local"], json!({"max_loaded_models": 3}));
    assert_eq!(found["server"]["bind"], json!("127.0.0.1:9000"));
    assert_eq!(found["server"]["api_key"], json!("***"));
    drop(scratch);
}

#[test]
fn e1_6_e1_5_a_refusal_points_into_the_body_as_the_route_took_it() {
    let item = |pointer: &str| ErrorItem::new(pointer.to_owned(), "m".to_owned(), None);
    let refused = Refused {
        message: "m".to_owned(),
        errors: vec![
            item("/config/tools/web_search/max_count"),
            item("/config/tools/web_search"),
            item("/config/tools/web_searcher/x"),
            item("/config/local/max_queue"),
            item(""),
        ],
    };
    let failed = Failed::Refused(Refusal::Rejected(refused)).repointed("/config/tools/web_search");
    let Failed::Refused(Refusal::Rejected(refused)) = failed else {
        panic!("still a refusal");
    };
    let pointers: Vec<&str> = refused
        .errors
        .iter()
        .map(|item| item.pointer.as_str())
        .collect();
    assert_eq!(pointers, ["/max_count", "", "", "", ""]);
}

/// The staged keys' settings and marks (what tells two saves apart).
fn staged_keys(settings_file: &std::path::Path, store: &Store) -> Vec<(String, String)> {
    files::staged_edit(settings_file, store)
        .unwrap()
        .and_then(|(_, keys)| keys)
        .unwrap_or_default()
        .iter()
        .map(|raw| (raw.setting().to_owned(), raw.mark()))
        .collect()
}

#[test]
fn e1_6_s2_7_a_write_on_a_staged_new_key_and_header_keeps_both_through_their_stars() {
    use crate::settings::stage::{Place, stage};
    let (scratch, settings_file, store) = home("stars", FILE);
    let home_dir: std::ffi::OsString = scratch.path().into();
    let places = crate::startup::places::Places::from_env(|name| {
        (name == crate::startup::places::HOME_VARIABLE).then(|| home_dir.clone())
    })
    .unwrap();
    let (var, var_os) = (|_: &str| None, |_: &str| None);
    let place = Place {
        settings_file: &settings_file,
        store: &store,
        places: &places,
        var: &var,
        var_os: &var_os,
        deadline: None,
    };
    let send = |config: &Value| {
        stage(
            &place,
            &serde_json::to_vec(&json!({"config": config})).unwrap(),
        )
    };
    // A staged edit with a new token and a connection with a header.
    let mut first = Value::Object(current(&settings_file, &store).unwrap());
    first["hf"] = json!({"token": "hf_staged_marker_token_0003"});
    first["endpoint"] = json!([{
        "id": "acme",
        "protocol": "openai",
        "base_url": "https://api.acme.example/v1",
        "headers": {"X-Org": "org-marker-0004"}
    }]);
    send(&first).unwrap();
    let keys = staged_keys(&settings_file, &store);
    assert_eq!(keys.len(), 1);
    // The write's base shows both as "***".
    let mut base = Value::Object(current(&settings_file, &store).unwrap());
    assert_eq!(base["hf"]["token"], "***");
    assert_eq!(base["endpoint"][0]["headers"]["X-Org"], "***");
    // A section write on top keeps both.
    base["local"]["max_loaded_models"] = json!(2);
    send(&base).unwrap();
    assert_eq!(staged_keys(&settings_file, &store), keys);
    let staged = fs::read_to_string(settings_file.with_file_name("gateway.toml.next")).unwrap();
    assert!(staged.contains("org-marker-0004"), "{staged}");
    assert!(staged.contains("max_loaded_models = 2"), "{staged}");
    drop(scratch);
}
