use super::read;
use crate::llama::scratch::Scratch;
use serde_json::json;
use std::fs;
const LITERAL: &str = "sk-literal-secret-6789";

/// A folder holding `gateway.toml` with `written`.
fn file(name: &str, written: &str) -> Scratch {
    let scratch = Scratch::new(&format!("view-config-{name}"));
    fs::write(scratch.join("gateway.toml"), written).unwrap();
    scratch
}

#[test]
fn s2_6_config_shows_literal_secrets_as_stars_and_references_as_written() {
    let scratch = file(
        "literal",
        &format!(
            "config-version = 0\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"{LITERAL}\"\n\
             [local]\nvram_fraction = 0.5\nscan_dirs = [\"C:/models\", {{ path = \"D:/more\", subfolders = true }}]\n\
             [hf]\ntoken = \"${{HF_SECRET}}\"\n\
             [tools.web_search]\nprovider = \"brave\"\napi_key = \"pre-${{HF_SECRET}}\"\n\
             [[endpoint]]\nid = \"openai\"\napi_key = \"{LITERAL}\"\n\
             [[endpoint]]\nid = \"empty\"\napi_key = \"\"\n\
             [[endpoint]]\nid = \"number\"\napi_key = 12345\n"
        ),
    );
    let config = read(&scratch.join("gateway.toml"), &[]).unwrap();
    let text = serde_json::to_string(&config).unwrap();
    assert!(!text.contains("literal-secret"), "{text}");
    assert!(!text.contains("12345"), "{text}");
    assert_eq!(
        serde_json::Value::Object(config),
        json!({
            "config-version": 0,
            "server": {"bind": "127.0.0.1:0", "api_key": "***"},
            "local": {"vram_fraction": 0.5, "scan_dirs": ["C:/models", {"path": "D:/more", "subfolders": true}]},
            "hf": {"token": "${HF_SECRET}"},
            "tools": {"web_search": {"provider": "brave", "api_key": "***"}},
            "endpoint": [
                {"id": "openai", "api_key": "***"},
                {"id": "empty", "api_key": ""},
                {"id": "number", "api_key": "***"},
            ],
        })
    );
}

#[test]
fn s2_6_a_key_hand_written_in_another_shape_is_still_hidden() {
    let scratch = file(
        "shape",
        &format!(
            "config-version = 0\n[endpoint]\napi_key = [\"{LITERAL}\"]\n[other]\ntoken = \"{LITERAL}\"\n"
        ),
    );
    let config = read(&scratch.join("gateway.toml"), &[]).unwrap();
    let text = serde_json::to_string(&config).unwrap();
    assert!(!text.contains("literal-secret"), "{text}");
}

#[test]
fn s2_6_config_hides_endpoint_header_and_model_env_values() {
    // OVERNIGHT-DECISIONS.md 397: the values of `[[endpoint]] headers` and
    // of a model's `env` are keys too; their names stay visible.
    let scratch = file(
        "headers-env",
        &format!(
            "config-version = 0\n\
             [[endpoint]]\nid = \"custom\"\nbase_url = \"https://x.example/v1\"\n\
             headers = {{ X-Api-Key = \"{LITERAL}\", X-Ref = \"${{HEADER_KEY}}\", X-Blank = \"\" }}\n\
             [[local_model]]\nname = \"m\"\nsource = \"a/b:Q4\"\n\
             [local_model.env]\nSECRET_VAR = \"{LITERAL}\"\nREF_VAR = \"${{ENV_KEY}}\"\n"
        ),
    );
    let config = read(&scratch.join("gateway.toml"), &[]).unwrap();
    let text = serde_json::to_string(&config).unwrap();
    assert!(!text.contains("literal-secret"), "{text}");
    assert_eq!(
        config["endpoint"],
        json!([{"id": "custom", "base_url": "https://x.example/v1",
            "headers": {"X-Api-Key": "***", "X-Ref": "${HEADER_KEY}", "X-Blank": ""}}])
    );
    assert_eq!(
        config["local_model"],
        json!([{"name": "m", "source": "a/b:Q4",
            "env": {"SECRET_VAR": "***", "REF_VAR": "${ENV_KEY}"}}])
    );
    // A hand edit into another shape still hides it.
    let scratch = file(
        "headers-shape",
        &format!("config-version = 0\n[[endpoint]]\nid = \"e\"\nheaders = \"{LITERAL}\"\n"),
    );
    let config = read(&scratch.join("gateway.toml"), &[]).unwrap();
    assert_eq!(config["endpoint"][0]["headers"], "***");
}

#[test]
fn s2_6_saved_keys_show_as_stars_where_the_file_has_none() {
    let scratch = file(
        "saved",
        "config-version = 0\n[server]\nbind = \"127.0.0.1:0\"\n\
         [[endpoint]]\nid = \"openai\"\n\
         [[endpoint]]\nid = \"kept\"\napi_key = \"${OTHER}\"\n\
         [[endpoint]]\nname = \"by-name\"\n",
    );
    let saved: Vec<String> = [
        "server.api_key",
        "hf.token",
        "tools.web_search.api_key",
        "endpoint.openai.api_key",
        "endpoint.kept.api_key",
        "endpoint.by-name.api_key",
        "endpoint.gone.api_key",
    ]
    .map(str::to_owned)
    .to_vec();
    let config = read(&scratch.join("gateway.toml"), &saved).unwrap();
    assert_eq!(
        serde_json::Value::Object(config),
        json!({
            "config-version": 0,
            // The Gateway's own key is never staged (S-2.11, S-2.15).
            "server": {"bind": "127.0.0.1:0"},
            "endpoint": [
                {"id": "openai", "api_key": "***"},
                // The file's reference wins (S-2.2).
                {"id": "kept", "api_key": "${OTHER}"},
                {"name": "by-name", "api_key": "***"},
            ],
            "hf": {"token": "***"},
        })
    );
    // The web search's key shows only in its own section.
    let scratch = file(
        "saved-search",
        "config-version = 0\n[hf]\ntoken = \"${T}\"\n[tools.web_search]\nprovider = \"brave\"\n",
    );
    let config = read(&scratch.join("gateway.toml"), &saved).unwrap();
    assert_eq!(config["hf"], json!({"token": "${T}"}));
    assert_eq!(
        config["tools"],
        json!({"web_search": {"provider": "brave", "api_key": "***"}})
    );
}

#[test]
fn s2_6_a_file_that_cannot_be_read_gives_the_reason_without_a_value() {
    let scratch = file("unreadable", "config-version = 0\n");
    let missing = read(&scratch.join("missing.toml"), &[]).unwrap_err();
    assert!(missing.starts_with("cannot read it"), "{missing}");
    fs::write(
        scratch.join("gateway.toml"),
        format!("config-version = 0\n[server]\napi_key = {LITERAL}\n"),
    )
    .unwrap();
    let broken = read(&scratch.join("gateway.toml"), &[]).unwrap_err();
    assert_eq!(broken, "it is not valid TOML (line 3)");
}

#[test]
fn s2_6_a_file_over_1_mib_is_not_read() {
    let scratch = file("over-cap", "config-version = 0\n");
    let mut text = String::from("config-version = 0\n");
    text.push_str(&"#".repeat(crate::settings::folders::READ_CAP));
    fs::write(scratch.join("gateway.toml"), text).unwrap();
    let refused = read(&scratch.join("gateway.toml"), &[]).unwrap_err();
    assert_eq!(refused, "cannot read it: the file is larger than 1 MiB");
}

#[test]
#[cfg(windows)]
fn s2_6_s2_18_a_file_on_a_refused_drive_is_never_touched() {
    use std::path::{Path, PathBuf};

    use crate::library::browse::{Fake, REMOTE, StandIn};
    let mut fake = Fake::here();
    fake.drives.push((
        'Z',
        Some(r"\Device\LanmanRedirector\;Z:0001\server\share".to_owned()),
        REMOTE,
        PathBuf::from(r"Z:\"),
    ));
    let no_device = fake.no_device_letter();
    let _stand_in = StandIn::put(std::sync::Arc::new(fake));
    for written in [r"Z:\gateway.toml", r"\\server\share\gateway.toml"] {
        let refused = read(Path::new(written), &[]).unwrap_err();
        assert!(
            refused.contains("network or device path"),
            "{written}: {refused}"
        );
    }
    let path = PathBuf::from(format!(r"{no_device}:\gateway.toml"));
    let refused = read(&path, &[]).unwrap_err();
    assert!(refused.contains("cannot read config file"), "{refused}");
}
