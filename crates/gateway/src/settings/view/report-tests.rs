use super::Report;
use super::Start;
use crate::library::disk::scan::ScanDir;
use crate::llama::scratch::Scratch;
use crate::settings::view::entries::Entry;
use gateway_secrets::Saved;
use gateway_secrets::SecretStore as Store;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
const KEY: &str = "gateway-key-0123456789abcdef";
const TOKEN: &str = "hf_token_from_somewhere_wxyz";

/// Keys saved in `scratch` for each `(setting, value)`; with `lose_key`
/// the key file is then removed, so every one must be entered again.
fn saved(scratch: &Scratch, keys: &[(&str, &str)], lose_key: bool) -> Saved {
    fs::create_dir_all(scratch.join("state")).unwrap();
    let store = Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("state").join("secret.key"),
    );
    for (setting, value) in keys {
        store.save(setting, value).unwrap();
    }
    if lose_key {
        fs::remove_file(scratch.join("state").join("secret.key")).unwrap();
    }
    store.read()
}

/// The entries for the file `text`, the environment `env`, the keys
/// `saved` and the scan folders in use `scan` (`(folder, subfolders)`).
fn report(
    text: &str,
    env: &[(&str, &str)],
    saved: &Saved,
    scan: &[(&str, bool)],
) -> BTreeMap<String, Entry> {
    let written: toml::Table = text.parse().unwrap();
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let var = |name: &str| {
        env.iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.clone())
    };
    let var_os = |name: &str| var(name).map(std::ffi::OsString::from);
    let scan: Vec<ScanDir> = scan
        .iter()
        .map(|(path, subfolders)| ScanDir {
            path: PathBuf::from(path),
            subfolders: *subfolders,
            written: (*path).to_owned(),
            source: crate::library::disk::scan::FolderSource::File,
        })
        .collect();
    let home = Path::new("/home/me");
    let report = Report::at_start(&Start {
        written: &written,
        api_key: KEY,
        saved,
        home,
        state_dir: &home.join(".runvil"),
        cache_dir: Path::new("/cache"),
        hf_cache: Path::new("/from-env/hub"),
        scan_dirs: &scan,
        var: &var,
        var_os: &var_os,
    });
    report.settings(&|_| None)
}

/// `entry` as JSON, without the cache's report.
fn shown(entry: &Entry) -> Value {
    let mut entry = entry.clone();
    entry.cache = None;
    serde_json::to_value(entry).unwrap()
}

#[test]
fn s2_2_source_order_for_ordinary_settings() {
    let none = Saved::default();
    let settings = report(
        "config-version = 0\n[local]\nmax_loaded_models = 2\nembedding_model = \"${MODEL}\"\n\
         model_storage_dir = \"D:/costs$$/models\"\n",
        &[
            ("HF_HUB_CACHE", "/from-env/hub"),
            ("RUNVIL_LLAMA_SERVER", "C:/llama/llama-server.exe"),
            ("MODEL", "secret-name"),
        ],
        &none,
        &[("E:/typed", false)],
    );
    assert_eq!(
        shown(&settings["local.max_loaded_models"]),
        json!({"value": 2, "default": 1, "source": "file", "applies": "next_load", "changeable": true})
    );
    assert_eq!(
        shown(&settings["timeouts.load_stall_seconds"]),
        json!({"value": 600, "default": 600, "source": "default", "applies": "next_load", "changeable": true})
    );
    // A reference is shown as written, never the variable's value; `$$` is one `$`.
    assert_eq!(
        settings["local.embedding_model"].value,
        Some(json!("${MODEL}"))
    );
    assert_eq!(
        settings["local.model_storage_dir"].value,
        Some(json!("D:/costs$/models"))
    );
    let hf_cache = &settings["hf.cache_dir"];
    assert_eq!(hf_cache.source, super::Source::Environment);
    assert_eq!(hf_cache.value, Some(json!("/from-env/hub")));
    assert!(!hf_cache.changeable);
    assert_eq!(
        serde_json::to_value(hf_cache).unwrap()["set_by"],
        json!("HF_HUB_CACHE")
    );
    assert_eq!(
        shown(&settings["local.llama_server_path"]),
        json!({"value": "C:/llama/llama-server.exe", "default": null, "source": "environment", "applies": "next_start", "changeable": false})
    );
    assert_eq!(
        shown(&settings["local.scan_dirs"]),
        json!({"value": ["E:/typed"], "default": [], "source": "command_line", "applies": "apply", "changeable": true})
    );
    assert_eq!(
        shown(&settings["local.cache_dir"])["default"],
        json!(Path::new("/home/me").join(".runvil").to_string_lossy())
    );
    // The file wins over the variables; the folders shown are those in use.
    let settings = report(
        "config-version = 0\n[hf]\ncache_dir = \"C:/hf\"\n[local]\nscan_dirs = [\"C:/m\"]\n",
        &[("HF_HUB_CACHE", "/from-env/hub")],
        &none,
        &[("C:/m", false), ("D:/sub", true)],
    );
    assert_eq!(settings["hf.cache_dir"].source, super::Source::File);
    assert_eq!(settings["hf.cache_dir"].value, Some(json!("C:/hf")));
    assert!(settings["hf.cache_dir"].changeable);
    assert_eq!(
        serde_json::to_value(&settings["hf.cache_dir"]).unwrap()["set_by"],
        Value::Null
    );
    assert_eq!(
        settings["local.scan_dirs"].value,
        Some(json!(["C:/m", {"path": "D:/sub", "subfolders": true}]))
    );
    assert_eq!(settings["local.scan_dirs"].source, super::Source::File);
}

#[test]
fn s2_2_source_order_for_secret_settings() {
    let scratch = Scratch::new("view-report-secrets");
    let keys = saved(
        &scratch,
        &[
            ("hf.token", "hf_saved_token_value_1234"),
            ("endpoint.openai.api_key", "sk-saved-openai-5678"),
        ],
        false,
    );
    let text = "config-version = 0\n[[endpoint]]\nid = \"openai\"\n[[endpoint]]\nid = \"file\"\napi_key = \"${OTHER}\"\n";
    // HF_TOKEN wins over the saved token, and then decides.
    let settings = report(
        text,
        &[("HF_TOKEN", TOKEN), ("OTHER", "sk-from-env-9999")],
        &keys,
        &[],
    );
    assert_eq!(
        shown(&settings["hf.token"]),
        json!({"default": null, "source": "environment", "applies": "next_request", "changeable": false, "status": "set", "hint": "hf_\u{2026}wxyz"})
    );
    let settings = report(text, &[("OTHER", "sk-from-env-9999")], &keys, &[]);
    assert_eq!(
        shown(&settings["hf.token"]),
        json!({"default": null, "source": "stored", "applies": "next_request", "changeable": true, "status": "set", "hint": "hf_\u{2026}1234"})
    );
    assert_eq!(
        shown(&settings["endpoint.openai.api_key"]),
        json!({"default": null, "source": "stored", "applies": "apply", "changeable": true, "status": "set", "hint": "sk-\u{2026}5678"})
    );
    assert_eq!(
        shown(&settings["endpoint.file.api_key"]),
        json!({"default": null, "source": "file", "applies": "apply", "changeable": true, "status": "set", "hint": "sk-\u{2026}9999"})
    );
    assert_eq!(
        shown(&settings["tools.web_search.api_key"]),
        json!({"default": null, "source": "default", "applies": "apply", "changeable": true, "status": "missing", "hint": null})
    );
    // The Gateway's own key when the file has none (S-2.15).
    assert_eq!(
        shown(&settings["server.api_key"]),
        json!({"default": null, "source": "stored", "applies": "next_start", "changeable": false, "status": "set", "hint": "gat\u{2026}cdef"})
    );
    // A file's token wins over HF_TOKEN.
    let settings = report(
        "config-version = 0\n[hf]\ntoken = \"${T}\"\n[server]\napi_key = \"${K}\"\n",
        &[("HF_TOKEN", TOKEN), ("T", "short"), ("K", KEY)],
        &keys,
        &[],
    );
    assert_eq!(settings["hf.token"].source, super::Source::File);
    assert_eq!(
        settings["hf.token"].hint,
        Some(Some("\u{2022}\u{2022}\u{2022}\u{2022}".to_owned()))
    );
    assert!(settings["hf.token"].changeable);
    assert_eq!(settings["server.api_key"].source, super::Source::File);
    // No secret has a value, and no value appears anywhere.
    let all = serde_json::to_string(&settings).unwrap();
    for value in [
        "hf_saved_token_value",
        "sk-saved-openai",
        "sk-from-env",
        TOKEN,
        KEY,
    ] {
        assert!(!all.contains(value), "{value} in {all}");
    }
    for name in ["hf.token", "server.api_key", "tools.web_search.api_key"] {
        assert_eq!(settings[name].value, None, "{name}");
    }
}

#[test]
fn s2_14_a_saved_key_that_cannot_be_read_is_reenter() {
    let scratch = Scratch::new("view-report-reenter");
    let keys = saved(&scratch, &[("hf.token", "hf_saved_token_value_1234")], true);
    let settings = report("config-version = 0\n", &[], &keys, &[]);
    assert_eq!(
        shown(&settings["hf.token"]),
        json!({"default": null, "source": "stored", "applies": "next_request", "changeable": true, "status": "reenter", "hint": null})
    );
}

#[test]
fn s2_11_s11_24_hand_edit_only_settings_are_not_changeable() {
    let settings = report(
        "config-version = 0\n[server]\nbind = \"127.0.0.1:0\"\ntrust_loopback = false\n\
         [[local_model]]\nname = \"m\"\nsource = \"a/b:Q4\"\nenv = { LLAMA_ARG_PORT = \"9\", KEY = \"${K}\" }\n\
         [[local_model]]\nname = \"plain\"\nsource = \"a/c:Q4\"\n",
        &[("K", "from-env")],
        &Saved::default(),
        &[],
    );
    for name in [
        "server.bind",
        "server.trust_loopback",
        "server.api_key",
        "local.cache_dir",
        "local.llama_server_path",
        "hf.base_url",
    ] {
        assert!(!settings[name].changeable, "{name}");
        assert_eq!(settings[name].applies, super::Applies::NextStart, "{name}");
    }
    assert!(settings["local.max_loaded_models"].changeable);
    assert_eq!(
        shown(&settings["local_model.m.env"]),
        json!({"value": {"LLAMA_ARG_PORT": "***", "KEY": "${K}"}, "default": {}, "source": "file", "applies": "next_start", "changeable": false})
    );
    assert!(!settings.contains_key("local_model.plain.env"));
}

#[test]
fn s2_6_settings_show_a_model_env_value_as_stars() {
    // OVERNIGHT-DECISIONS.md 397: an `env` value is a key; its name stays.
    let settings = report(
        "config-version = 0\n[[local_model]]\nname = \"m\"\nsource = \"a/b:Q4\"\n\
         env = { SECRET_VAR = \"sk-env-literal-secret-1\", BLANK = \"\", REF = \"${K}\" }\n",
        &[("K", "from-env-secret")],
        &Saved::default(),
        &[],
    );
    let entry = shown(&settings["local_model.m.env"]);
    assert_eq!(
        entry["value"],
        json!({"SECRET_VAR": "***", "BLANK": "", "REF": "${K}"})
    );
    let text = entry.to_string();
    assert!(
        !text.contains("literal-secret") && !text.contains("from-env"),
        "{text}"
    );
}

#[test]
fn e1_23_the_log_level_is_a_setting_rust_log_decides_when_set() {
    let none = Saved::default();
    let settings = report("config-version = 0\n", &[], &none, &[]);
    assert_eq!(
        shown(&settings["server.log_level"]),
        json!({"value": "info", "default": "info", "source": "default", "applies": "apply", "changeable": true})
    );
    let file = "config-version = 0\n[server]\nlog_level = \"debug\"\n";
    let settings = report(file, &[], &none, &[]);
    assert_eq!(
        shown(&settings["server.log_level"]),
        json!({"value": "debug", "default": "info", "source": "file", "applies": "apply", "changeable": true})
    );
    // RUST_LOG may come from `.env`, whose values are never shown (S-2.12;
    // decision 414): null while it decides.
    let settings = report(file, &[("RUST_LOG", "gateway=trace")], &none, &[]);
    assert_eq!(
        shown(&settings["server.log_level"]),
        json!({"value": null, "default": "info", "source": "environment", "applies": "apply", "changeable": false})
    );
    // Present at all, it decides, whatever its text (14.4 review).
    let blank = report(file, &[("RUST_LOG", "")], &none, &[]);
    assert_eq!(blank["server.log_level"].source, super::Source::Environment);
}

#[test]
fn e1_23_c12_5_a_rust_log_that_is_not_text_decides_too() {
    let written: toml::Table = "config-version = 0
[server]
log_level = \"debug\"
"
    .parse()
    .unwrap();
    let home = Path::new("/home/me");
    let none = Saved::default();
    // Read as text it is missing; read as it is, it is there.
    let var = |_: &str| None;
    let var_os = |name: &str| (name == "RUST_LOG").then(crate::llama::scratch::not_text);
    let report = Report::at_start(&Start {
        written: &written,
        api_key: KEY,
        saved: &none,
        home,
        state_dir: &home.join(".runvil"),
        cache_dir: Path::new("/cache"),
        hf_cache: Path::new("/from-env/hub"),
        scan_dirs: &[],
        var: &var,
        var_os: &var_os,
    });
    let settings = report.settings(&|_| None);
    let entry = &settings["server.log_level"];
    assert_eq!(entry.source, super::Source::Environment);
    assert!(!entry.changeable);
}
