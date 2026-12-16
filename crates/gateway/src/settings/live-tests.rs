use super::Live;
use super::not_yet_live;
use super::waits_for_start;
use crate::settings::parse;
use crate::settings::stage::review::Change;
use crate::settings::view::entries::Applies;
use std::path::Path;
const RUNNING: &str = r#"config-version = 0
[server]
bind = "127.0.0.1:0"
api_key = "live-key-one"
lan_port = 8090
[timeouts]
load_stall_seconds = 600
first_token_seconds = 1200
[hf]
base_url = "https://huggingface.co"
[[local_model]]
name = "m"
source = "C:/models/m.gguf"
context = 8192
[[profile]]
name = "default"
models = ["m"]
"#;

const APPLIED: &str = r#"config-version = 0
[server]
bind = "127.0.0.1:9999"
api_key = "live-key-two"
lan_port = 8091
max_request_mb = 2
[timeouts]
load_stall_seconds = 30
first_token_seconds = 5
[hf]
base_url = "https://example.test"
[[local_model]]
name = "m"
source = "C:/models/m.gguf"
context = 4096
[[local_model]]
name = "n"
source = "C:/models/n.gguf"
[[profile]]
name = "default"
models = ["m"]
[[profile]]
name = "more"
models = ["n"]
"#;

#[test]
fn s2_9_settings_in_effect_keep_what_waits_for_the_next_start() {
    let path = Path::new("gateway.toml");
    let live = Live::new(parse(path, RUNNING).unwrap());
    let (before, after) = live.apply(parse(path, APPLIED).unwrap());
    assert_eq!(before.local_models.len(), 1);
    // Taken at once, or from the next request, load or download.
    assert_eq!(after.local_models.len(), 2);
    assert_eq!(after.local_models[0].context, Some(4096));
    assert_eq!(after.profiles.len(), 2);
    assert_eq!(after.load_stall_seconds, 30);
    assert_eq!(after.first_token_seconds, 5);
    assert_eq!(after.request_limit, 2 * 1024 * 1024);
    // Only a hand edit changes these, at the next start (S-2.11).
    assert_eq!(after.bind, before.bind);
    assert_eq!(after.api_key, before.api_key);
    assert_eq!(after.hf_base_url, "https://huggingface.co");
    // Not yet taken while running in this build.
    assert_eq!(after.home_network, before.home_network);
    assert_eq!(live.get(), after);
}

fn change(path: &str, applies: Applies) -> Change {
    Change::new(
        path,
        (serde_json::Value::Null, serde_json::Value::Null),
        applies,
        false,
    )
}

#[test]
fn s2_9_what_this_build_does_not_yet_take_while_running_waits_for_the_next_start() {
    assert!(waits_for_start(&change(
        "stt.window_seconds",
        Applies::NextStart
    )));
    // One list: the settings' entries and the review's rows both say so.
    let setting = |name: &str| {
        crate::settings::view::entries::SETTINGS
            .iter()
            .find(|setting| setting.name == name)
            .unwrap()
            .applies()
    };
    assert_eq!(setting("server.lan_access"), Applies::NextStart);
    assert_eq!(setting("hf.cache_dir"), Applies::NextStart);
    assert_eq!(setting("local.max_loaded_models"), Applies::NextLoad);
    assert!(!waits_for_start(&change(
        "local_model.m.context",
        Applies::NextLoad
    )));
    assert!(!waits_for_start(&change(
        "timeouts.keepalive_seconds",
        Applies::NextRequest
    )));
    assert!(!not_yet_live("local.max_loaded_models"));
}

#[test]
fn s2_25_the_hf_token_takes_effect_at_the_next_request() {
    let path = Path::new("gateway.toml");
    let live = Live::new(parse(path, RUNNING).unwrap());
    let applied = APPLIED.replace(
        "base_url = \"https://example.test\"",
        "base_url = \"https://example.test\"\ntoken = \"hf_applied_live_token\"",
    );
    let (before, after) = live.apply(parse(path, &applied).unwrap());
    assert_eq!(before.hf_token, None);
    assert_eq!(after.hf_token.as_deref(), Some("hf_applied_live_token"));
    // `[hf] base_url` still waits for the next start (S-2.11).
    assert_eq!(after.hf_base_url, before.hf_base_url);
    assert!(!not_yet_live("hf.token"));
}

#[test]
fn s2_9_s23_8_a_changed_search_section_takes_effect_at_apply() {
    let path = Path::new("gateway.toml");
    let running = format!(
        "{RUNNING}[tools.web_search]\nprovider = \"brave\"\ndefault_count = 5\nmax_count = 5\napi_key = \"BSA-running-0001\"\n"
    );
    let applied = format!(
        "{APPLIED}[tools.web_search]\nprovider = \"brave\"\ndefault_count = 5\nmax_count = 9\napi_key = \"BSA-applied-0001\"\n"
    );
    let live = Live::new(parse(path, &running).unwrap());
    let (_, after) = live.apply(parse(path, &applied).unwrap());
    let search = after.web_search.as_ref().unwrap();
    assert_eq!(search.max_count, 9);
    assert_eq!(search.api_key.as_deref(), Some("BSA-applied-0001"));
    assert!(!not_yet_live("tools.web_search.max_count"));
    // A removed section: no search from the apply on.
    let (_, after) = live.apply(parse(path, APPLIED).unwrap());
    assert_eq!(after.web_search, None);
}

#[test]
fn s2_9_s19_15_scan_folders_take_effect_at_apply() {
    let path = Path::new("gateway.toml");
    let running =
        format!("{RUNNING}[local]\nmodel_storage_dir = \"C:/kept\"\nscan_dirs = [\"C:/a\"]\n");
    let applied = format!(
        "{APPLIED}[local]\nmodel_storage_dir = \"C:/changed\"\nscan_dirs = [{{ path = \"C:/b\", subfolders = true }}]\n"
    );
    let live = Live::new(parse(path, &running).unwrap());
    let (before, after) = live.apply(parse(path, &applied).unwrap());
    assert_eq!(before.folders.scan_dirs, ["C:/a"]);
    assert_eq!(after.folders.scan_dirs, ["C:/b"]);
    assert_eq!(after.folders.scan_subfolders, [true]);
    // The models folder still waits for the next start in this build.
    assert_eq!(after.folders.model_storage_dir.as_deref(), Some("C:/kept"));
    assert!(!not_yet_live("local.scan_dirs"));
    let when = crate::settings::view::entries::SETTINGS
        .iter()
        .find(|setting| setting.name == "local.scan_dirs")
        .unwrap()
        .applies();
    assert_eq!(when, Applies::Apply);
}

#[test]
fn s15_39_s15_37_the_embedding_model_takes_effect_at_apply() {
    let path = Path::new("gateway.toml");
    let live = Live::new(parse(path, RUNNING).unwrap());
    let applied = format!("{APPLIED}[local]\nembedding_model = \"acme/embed:Q8_0\"\n");
    let (before, after) = live.apply(parse(path, &applied).unwrap());
    assert_eq!(before.embedding_model, None);
    assert_eq!(after.embedding_model.as_deref(), Some("acme/embed:Q8_0"));
    assert!(!not_yet_live("local.embedding_model"));
    let when = crate::settings::view::entries::SETTINGS
        .iter()
        .find(|setting| setting.name == "local.embedding_model")
        .unwrap()
        .applies();
    assert_eq!(when, Applies::Apply);
}
