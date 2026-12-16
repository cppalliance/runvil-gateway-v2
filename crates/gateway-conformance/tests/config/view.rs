//! Part 26b: `GET /admin/config` (S-2.6) answers the settings file as it
//! is on disk, with secrets only as `"***"` (a `${NAME}` reference as
//! written), and every setting's entry: the value in effect, where it comes
//! from (S-2.2), when a change takes effect and whether it can be changed
//! (S-2.11, S-11.24); secrets have a `status` and a `hint`, never a value
//! (S-2.12); the Hugging Face cache has its report (S-2.17). A file that
//! can no longer be read is 500 `config_read_error`.

use std::fs;

use gateway_conformance::discovery::{Discovery, log_path, settings_path, start_live};
use gateway_conformance::http::{RawResponse, request};
use gateway_conformance::{GatewayCommand, NO_HF, RunningGateway, TestHome};
use serde_json::{Value, json};

/// The Gateway's key, written in the file.
const KEY: &str = "view-test-key-0123456789";
/// A provider key written in the file.
const LITERAL: &str = "sk-view-literal-secret-6789";
/// The Hugging Face token, given by `.env`.
const TOKEN: &str = "hf_view_token_from_env_wxyz";

/// A Gateway in a new home for `test`, with the settings file `written`
/// (`.env` beside it gives the token); with `hf_home`, `HF_HOME` names
/// that new folder of the test's own.
fn start(
    test: &str,
    written: &str,
    hf_home: Option<&str>,
) -> (TestHome, RunningGateway, Discovery) {
    let home = TestHome::new(test).unwrap();
    let settings = settings_path(&home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, written).unwrap();
    fs::write(
        settings.with_file_name(".env"),
        format!("RGW_TOKEN={TOKEN}\n"),
    )
    .unwrap();
    let mut command = GatewayCommand::new(&home);
    if let Some(folder) = hf_home {
        let folder = home.root().join(folder);
        fs::create_dir_all(&folder).unwrap();
        command = command.env("HF_HOME", folder);
    }
    let (gateway, found) = start_live(&home, command).unwrap();
    (home, gateway, found)
}

/// The settings file with the key and the token, and `more`.
fn with_keys(more: &str) -> String {
    format!(
        "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"{KEY}\"\n\n\
         [hf]\nbase_url = \"{NO_HF}\"\ntoken = \"${{RGW_TOKEN}}\"\n{more}"
    )
}

fn ask(found: &Discovery) -> RawResponse {
    request(found.port, "GET", "/admin/config", &[&found.bearer()]).unwrap()
}

/// No secret's text in `text`.
fn no_secret(text: &str) {
    for secret in [KEY, LITERAL, TOKEN] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

#[test]
fn s2_6_config_is_the_file_on_disk_with_literal_secrets_as_stars() {
    let text = with_keys(&format!(
        "\n[local]\nmax_loaded_models = 2\n\n[[endpoint]]\nid = \"openai\"\nprotocol = \"openai\"\n\
         base_url = \"https://api.openai.example/v1\"\napi_key = \"{LITERAL}\"\n"
    ));
    let (home, gateway, found) = start("s2_6_config_is_the_file_on_disk", &text, None);
    let answer = ask(&found);
    assert_eq!(answer.status, 200, "{}", answer.text());
    no_secret(&answer.text());
    let body: Value = answer.json().unwrap();
    assert_eq!(body["config"]["server"]["api_key"], "***");
    assert_eq!(body["config"]["hf"]["token"], "${RGW_TOKEN}");
    assert_eq!(body["config"]["endpoint"][0]["api_key"], "***");
    assert_eq!(body["config"]["endpoint"][0]["id"], "openai");
    assert_eq!(body["config"]["local"]["max_loaded_models"], 2);
    assert_eq!(
        body["settings"]["local.max_loaded_models"],
        json!({"value": 2, "default": 1, "source": "file", "applies": "next_load", "changeable": true})
    );
    // A hand edit after the start shows in `config`, not in `value`.
    fs::write(
        settings_path(&home),
        text.replace("max_loaded_models = 2", "max_loaded_models = 3"),
    )
    .unwrap();
    let body: Value = ask(&found).json().unwrap();
    assert_eq!(body["config"]["local"]["max_loaded_models"], 3);
    assert_eq!(body["settings"]["local.max_loaded_models"]["value"], 2);
    gateway.kill().unwrap();
    no_secret(&fs::read_to_string(log_path(&home)).unwrap_or_default());
}

#[test]
fn s2_6_secret_settings_have_status_and_hint_never_value() {
    let text = with_keys(&format!(
        "\n[[endpoint]]\nid = \"openai\"\nprotocol = \"openai\"\n\
         base_url = \"https://api.openai.example/v1\"\napi_key = \"{LITERAL}\"\n"
    ));
    // The models folder and the cache wait for the next start until this
    // build takes them while running (13.6 review); the token is used from
    // the next request (S-2.25, milestone 14.7).
    let (home, gateway, found) = start("s2_6_secret_settings_have_status", &text, None);
    let body: Value = ask(&found).json().unwrap();
    let settings = &body["settings"];
    assert_eq!(
        settings["hf.token"],
        json!({"default": null, "source": "file", "applies": "next_request", "changeable": true, "status": "set", "hint": "hf_\u{2026}wxyz"})
    );
    assert_eq!(
        settings["server.api_key"],
        json!({"default": null, "source": "file", "applies": "next_start", "changeable": false, "status": "set", "hint": "vie\u{2026}6789"})
    );
    assert_eq!(
        settings["endpoint.openai.api_key"],
        json!({"default": null, "source": "file", "applies": "apply", "changeable": true, "status": "set", "hint": "sk-\u{2026}6789"})
    );
    assert_eq!(settings["tools.web_search.api_key"]["status"], "missing");
    assert_eq!(settings["tools.web_search.api_key"]["hint"], Value::Null);
    for (name, entry) in settings.as_object().unwrap() {
        if entry.get("status").is_some() {
            assert!(entry.get("value").is_none(), "{name}");
        }
    }
    gateway.kill().unwrap();
    drop(home);
}

#[test]
fn s2_15_s2_6_the_gateways_own_key_is_stored_and_not_in_config() {
    let text = format!("config-version = 0\n\n[hf]\nbase_url = \"{NO_HF}\"\n");
    let (home, gateway, found) = start("s2_15_s2_6_the_gateways_own_key", &text, None);
    let answer = ask(&found);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert!(!answer.text().contains(&found.api_key), "{}", answer.text());
    let body: Value = answer.json().unwrap();
    assert_eq!(body["config"].get("server"), None);
    assert_eq!(body["settings"]["server.api_key"]["source"], "stored");
    assert_eq!(body["settings"]["server.api_key"]["status"], "set");
    assert_eq!(body["settings"]["hf.token"]["status"], "missing");
    gateway.kill().unwrap();
    drop(home);
}

#[test]
fn s2_11_s11_24_hand_edit_only_settings_are_not_changeable() {
    let text = with_keys(
        "\n[[local_model]]\nname = \"envmodel\"\nsource = \"Qwen/Qwen3-4B-GGUF:Q4_K_M\"\n\
         env = { LLAMA_ARG_THREADS = \"4\" }\n",
    );
    let (home, gateway, found) = start("s2_11_s11_24_hand_edit_only", &text, None);
    let body: Value = ask(&found).json().unwrap();
    let settings = &body["settings"];
    for name in [
        "server.bind",
        "server.api_key",
        "server.trust_loopback",
        "local.cache_dir",
        "local.llama_server_path",
        "hf.base_url",
    ] {
        assert_eq!(settings[name]["changeable"], false, "{name}");
        assert_eq!(settings[name]["applies"], "next_start", "{name}");
    }
    assert_eq!(settings["local.model_storage_dir"]["changeable"], true);
    assert_eq!(settings["local.model_storage_dir"]["applies"], "next_start");
    assert_eq!(
        settings["local_model.envmodel.env"],
        // Its values show as keys do.
        json!({"value": {"LLAMA_ARG_THREADS": "***"}, "default": {}, "source": "file", "applies": "next_start", "changeable": false})
    );
    // Keys accepted with no effect have no entry (S-2.32).
    assert_eq!(settings.get("local.llama_backend"), None);
    gateway.kill().unwrap();
    drop(home);
}

#[test]
fn s2_17_the_hf_cache_report_and_set_by() {
    let text = with_keys("");
    let (home, gateway, found) = start("s2_17_the_hf_cache_report", &text, Some("hfhome"));
    let hf_home = home.root().join("hfhome");
    let body: Value = ask(&found).json().unwrap();
    let cache = &body["settings"]["hf.cache_dir"];
    let shown = |path: &std::path::Path| Value::String(path.display().to_string());
    assert_eq!(cache["source"], "environment");
    assert_eq!(cache["changeable"], false);
    assert_eq!(cache["applies"], "next_start");
    assert_eq!(cache["set_by"], "HF_HOME");
    assert_eq!(cache["home_dir"], shown(&hf_home));
    assert_eq!(cache["hub_dir"], shown(&hf_home.join("hub")));
    assert_eq!(cache["xet_dir"], shown(&hf_home.join("xet")));
    assert_eq!(cache["exists"], true);
    assert_eq!(cache["writable"], true);
    if cfg!(windows) {
        assert!(cache["free_bytes"].is_u64(), "{cache}");
    } else {
        // Drive-space reporting is unavailable on non-Windows platforms.
        assert_eq!(cache["free_bytes"], Value::Null, "{cache}");
    }
    // Nothing is made in it.
    assert_eq!(fs::read_dir(&hf_home).unwrap().count(), 0);
    gateway.kill().unwrap();
    drop(home);
}

#[test]
fn s2_6_a_vanished_file_is_config_read_error() {
    let (home, gateway, found) = start("s2_6_a_vanished_file", &with_keys(""), None);
    fs::remove_file(settings_path(&home)).unwrap();
    let answer = ask(&found);
    assert_eq!(answer.status, 500, "{}", answer.text());
    let body: Value = answer.json().unwrap();
    assert_eq!(body["error"]["code"], "config_read_error");
    assert_eq!(body["error"]["type"], "server_error");
    let text = answer.text();
    let root = home.root().display().to_string();
    assert!(!text.contains(&root), "{text}");
    assert!(!text.contains(&root.replace('\\', "\\\\")), "{text}");
    gateway.kill().unwrap();
}

#[test]
fn s1_5_s2_6_scan_dirs_show_only_the_folders_in_use() {
    let home = TestHome::new("s1_5_s2_6_scan_dirs_in_use").unwrap();
    let first = home.root().join("first");
    let second = home.root().join("second");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let settings = settings_path(&home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let toml_text = |path: &std::path::Path| path.display().to_string().replace('\\', "/");
    fs::write(
        &settings,
        with_keys(&format!(
            "\n[local]\nscan_dirs = [\"{}\"]\n",
            toml_text(&first)
        )),
    )
    .unwrap();
    fs::write(
        settings.with_file_name(".env"),
        format!("RGW_TOKEN={TOKEN}\n"),
    )
    .unwrap();
    let command = GatewayCommand::new(&home)
        .arg("--scan-dir")
        .arg(&first)
        .arg("--scan-dir")
        .arg(r"\\server\share")
        .arg("--scan-dir")
        .arg(home.root().join(".unsloth").join("models"))
        .arg("--scan-dir")
        .arg(&second);
    let (gateway, found) = start_live(&home, command).unwrap();
    let body: Value = ask(&found).json().unwrap();
    let entry = &body["settings"]["local.scan_dirs"];
    assert_eq!(entry["source"], "file", "{entry}");
    let compared = |path: &std::path::Path| {
        if cfg!(windows) {
            std::path::PathBuf::from(path.as_os_str().to_ascii_lowercase())
        } else {
            path.to_path_buf()
        }
    };
    let shown: Vec<std::path::PathBuf> = entry["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|folder| compared(std::path::Path::new(folder.as_str().unwrap())))
        .collect();
    let expected: Vec<std::path::PathBuf> = [&first, &second]
        .iter()
        .map(|folder| compared(folder))
        .collect();
    // The folder named twice appears once; the skipped one not at all.
    assert_eq!(shown, expected, "{entry}");
    gateway.kill().unwrap();
}
