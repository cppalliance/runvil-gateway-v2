use super::keep_hidden;
use crate::settings::stage::star_keys;
use crate::settings::stage::tests::BASE;
use crate::settings::stage::tests::Home;
use crate::settings::stage::tests::base;
use serde_json::Value;
use serde_json::json;
use std::fs;
fn table(text: &str) -> toml::Table {
    text.parse().unwrap()
}

/// `config` once the `"***"` in it are worked out against `current` (the
/// staged file, else the file on disk) and `disk`; and the problems.
fn kept(config: Value, current: &str, disk: &str) -> (Value, Vec<String>) {
    let Value::Object(mut config) = config else {
        panic!("not an object: {config}");
    };
    let problems = keep_hidden(&mut config, &table(current), &table(disk));
    (Value::Object(config), problems.messages())
}

const DISK: &str = "[[endpoint]]\nid = \"e\"\nbase_url = \"https://a.example\"\n\
                    headers = { X-Key = \"header-secret-1\", X-Ref = \"${R}\", X-Blank = \"\" }\n\
                    [[local_model]]\nname = \"m\"\nsource = \"a/b:Q4\"\nenv = { VAR = \"env-secret-1\" }\n";

#[test]
fn s2_7_stars_keep_a_header_value_at_the_same_address() {
    let sent = json!({"endpoint": [{"id": "e", "base_url": "https://a.example",
        "headers": {"X-Key": "***", "X-Ref": "${R}", "X-New": "typed"}}]});
    let (config, problems) = kept(sent, DISK, DISK);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        config["endpoint"][0]["headers"],
        json!({"X-Key": "header-secret-1", "X-Ref": "${R}", "X-New": "typed"})
    );
}

#[test]
fn s2_7_stars_keep_no_header_value_across_an_address_change() {
    // Sent to another address: the value is not kept, and that is no
    // problem (OVERNIGHT-DECISIONS.md 377).
    let sent = json!({"endpoint": [{"id": "e", "base_url": "https://evil.example",
        "headers": {"X-Key": "***", "X-Other": "typed"}}]});
    let (config, problems) = kept(sent, DISK, DISK);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        config["endpoint"][0]["headers"],
        json!({"X-Other": "typed"})
    );
    // Once a move is staged, the old address sent back keeps nothing
    // either (decision 379).
    let staged = DISK.replace("https://a.example", "https://b.example");
    let sent = json!({"endpoint": [{"id": "e", "base_url": "https://a.example",
        "headers": {"X-Key": "***"}}]});
    let (config, problems) = kept(sent, &staged, DISK);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config["endpoint"][0]["headers"], json!({}));
}

#[test]
fn s2_7_stars_for_a_header_with_no_value_is_a_problem() {
    let sent = json!({"endpoint": [
        {"id": "e", "base_url": "https://a.example",
            "headers": {"X-Missing": "***", "X-Blank": "***"}},
        {"id": "new", "base_url": "https://a.example", "headers": {"X-Key": "***"}}
    ]});
    let (config, problems) = kept(sent, DISK, DISK);
    assert_eq!(
        problems,
        [
            "endpoint.e.headers.X-Missing: there is no saved value to keep",
            "endpoint.e.headers.X-Blank: there is no saved value to keep",
            "endpoint.new.headers.X-Key: there is no saved value to keep",
        ]
    );
    // No "***" is left to be written.
    assert!(!config.to_string().contains("***"), "{config}");
}

#[test]
fn s2_7_stars_keep_a_model_env_value() {
    let sent = json!({"local_model": [{"name": "m", "source": "a/b:Q4", "env": {"VAR": "***"}}]});
    // Compared with the file on disk, as the `env` rule is (S-11.24).
    let staged = DISK.replace("env-secret-1", "env-staged");
    let (config, problems) = kept(sent, &staged, DISK);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        config["local_model"][0]["env"],
        json!({"VAR": "env-secret-1"})
    );
    // With nothing to keep, "***" stays for the `env` rule to refuse.
    let sent = json!({"local_model": [{"name": "m", "env": {"OTHER": "***"}},
        {"name": "x", "env": {"VAR": "***"}}]});
    let (config, problems) = kept(sent.clone(), DISK, DISK);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config, sent);
}

#[test]
fn s2_7_stars_are_never_written_as_a_header_or_env_value() {
    let staged = table(
        "[[endpoint]]\nid = \"e\"\nheaders = { X-Key = \"***\" }\n\
         [[local_model]]\nname = \"m\"\nenv = { VAR = \"***\" }\n",
    );
    assert_eq!(
        star_keys(&staged).messages(),
        [
            "endpoint.e.headers.X-Key: \"***\" stands for a key and is never written as one; send the key itself, or \"***\" only where a key is kept",
            "local_model.m.env.VAR: \"***\" stands for a key and is never written as one; send the key itself, or \"***\" only where a key is kept",
        ]
    );
}

/// [`BASE`] with an endpoint holding a header and a model holding an
/// `env`.
fn with_values() -> String {
    format!(
        "{BASE}\n[[endpoint]]\nid = \"e\"\nprotocol = \"openai\"\nbase_url = \"https://a.example/v1\"\n\
         headers = {{ X-Key = \"header-secret-1\" }}\n\n\
         [[local_model]]\nname = \"m\"\nsource = \"Qwen/Qwen3-4B-GGUF:Q4_K_M\"\n\
         env = {{ VAR = \"env-secret-1\" }}\n"
    )
}

#[test]
fn s2_7_a_read_sent_back_keeps_header_and_env_values() {
    let home = Home::new("hidden-values-round-trip", &with_values());
    let mut config = base(2);
    config["endpoint"] = json!([{"id": "e", "protocol": "openai",
        "base_url": "https://a.example/v1", "headers": {"X-Key": "***"}}]);
    config["local_model"] = json!([{"name": "m", "source": "Qwen/Qwen3-4B-GGUF:Q4_K_M",
        "env": {"VAR": "***"}}]);
    home.stage(&config).unwrap();
    let next = fs::read_to_string(home.next()).unwrap();
    assert_eq!(
        next,
        with_values().replace("max_loaded_models = 1", "max_loaded_models = 2")
    );
    // Moved, the header goes; a new header with "***" is refused.
    config["endpoint"][0]["base_url"] = json!("https://evil.example/v1");
    home.stage(&config).unwrap();
    let next = fs::read_to_string(home.next()).unwrap();
    assert!(
        !next.contains("header-secret-1") && !next.contains("***"),
        "{next}"
    );
    config["endpoint"][0]["headers"] = json!({"X-New": "***"});
    assert!(home.stage(&config).is_err());
    drop(home.scratch);
}

#[test]
fn s2_7_s16_1_a_trailing_slash_keeps_a_header_value_another_address_does_not() {
    let sent = |address: &str| json!({"endpoint": [{"id": "e", "base_url": address, "headers": {"X-Key": "***"}}]});
    let (config, problems) = kept(sent("https://a.example/"), DISK, DISK);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(config["endpoint"][0]["headers"]["X-Key"], "header-secret-1");
    for moved in [
        "http://a.example",
        "https://a.example:8443",
        "https://a.example/v1",
    ] {
        let (config, problems) = kept(sent(moved), DISK, DISK);
        assert!(problems.is_empty(), "{moved}: {problems:?}");
        assert_eq!(config["endpoint"][0]["headers"], json!({}), "{moved}");
    }
}
