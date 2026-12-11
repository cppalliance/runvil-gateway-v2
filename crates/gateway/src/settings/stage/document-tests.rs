use super::merged;
use crate::settings::view as config;
use serde_json::Value;
use serde_json::json;
/// The owner's file, with comments, a hand layout and spellings `GET
/// /admin/config` cannot show.
const FILE: &str = "\
# My settings.
config-version = 0

[server]
bind = \"127.0.0.1:0\"   # loopback only
api_key = 'my-literal-key'
trust_loopback = true

[local]
max_loaded_models = 0x2 # hex, as I like it
scan_dirs = [
  'C:/models',  # the big disk
]

# The first model.
[[local_model]]
name = \"a\"
source = \"C:/models/a.gguf\"
context = 8_192

# The second model.
[[local_model]]
name = \"b\"
source = \"C:/models/b.gguf\"
";

/// The file as `GET /admin/config` shows it, once its header and `env`
/// values sent back as `"***"` are worked out (`hidden_values`), as the
/// document reaches [`merged`].
fn shown(text: &str) -> serde_json::Map<String, Value> {
    let table = text.parse().unwrap();
    config::object_as(&table, &|text| text.to_owned(), config::Values::Written)
}

#[test]
fn s2_9_e1_22_a_document_sent_back_unchanged_keeps_the_file_byte_for_byte() {
    assert_eq!(merged(FILE, &shown(FILE)).unwrap(), FILE);
}

#[test]
fn e1_22_a_changed_value_keeps_its_comment_and_the_rest_its_layout() {
    let mut wanted = shown(FILE);
    wanted["local"]["max_loaded_models"] = json!(3);
    wanted["local_model"][1]["context"] = json!(4096);
    let text = merged(FILE, &wanted).unwrap();
    assert!(
        text.contains("max_loaded_models = 3 # hex, as I like it\n"),
        "{text}"
    );
    assert!(
        text.contains("bind = \"127.0.0.1:0\"   # loopback only\n"),
        "{text}"
    );
    assert!(text.contains("api_key = 'my-literal-key'\n"), "{text}");
    assert!(text.contains("context = 8_192\n"), "{text}");
    assert!(
        text.contains("# The second model.\n[[local_model]]\nname = \"b\""),
        "{text}"
    );
    assert!(text.contains("'C:/models',  # the big disk\n"), "{text}");
    let back = shown(&text);
    assert_eq!(back["local_model"][1]["context"], 4096);
    assert_eq!(back["local"]["max_loaded_models"], 3);
}

#[test]
fn s2_7_keys_left_out_or_null_are_removed_and_entries_match_by_name() {
    let mut wanted = shown(FILE);
    wanted["server"]
        .as_object_mut()
        .unwrap()
        .insert("trust_loopback".to_owned(), Value::Null);
    // The first model removed: the second keeps its comment.
    let second = wanted["local_model"][1].clone();
    wanted["local_model"] = json!([second]);
    let text = merged(FILE, &wanted).unwrap();
    assert!(!text.contains("trust_loopback"), "{text}");
    assert!(!text.contains("name = \"a\""), "{text}");
    assert!(
        text.contains("# The second model.\n[[local_model]]\nname = \"b\""),
        "{text}"
    );
}

#[test]
fn s2_1_a_new_section_goes_in_its_place() {
    let mut wanted = shown(FILE);
    wanted.insert("hf".to_owned(), json!({"cache_dir": "C:/hub"}));
    wanted.insert("timeouts".to_owned(), json!({"load_stall_seconds": 30}));
    wanted.insert(
        "tools".to_owned(),
        json!({"web_search": {"provider": "brave"}}),
    );
    wanted.insert(
        "endpoint".to_owned(),
        json!([{"id": "openai", "protocol": "openai", "headers": {"X-A": "1"}}]),
    );
    let text = merged(FILE, &wanted).unwrap();
    let at = |header: &str| {
        text.find(header)
            .unwrap_or_else(|| panic!("{header} in {text}"))
    };
    assert!(at("[server]") < at("[timeouts]"));
    assert!(at("[timeouts]") < at("[local]"));
    assert!(at("[local]") < at("[hf]"));
    assert!(at("[hf]") < at("[tools.web_search]"));
    assert!(at("[tools.web_search]") < at("[[endpoint]]"));
    assert!(at("[[endpoint]]") < at("[[local_model]]"));
    // `[tools]` holds only a table: no header of its own; an entry's table
    // is written inline.
    assert!(!text.contains("[tools]\n"), "{text}");
    assert!(text.contains("headers = { X-A = \"1\" }"), "{text}");
    let back = Value::Object(shown(&text));
    assert_eq!(back["tools"]["web_search"]["provider"], "brave");
    assert_eq!(back["endpoint"][0]["headers"]["X-A"], "1");
    assert_eq!(back["hf"]["cache_dir"], "C:/hub");
}

#[test]
fn s2_7_a_key_shown_as_stars_left_as_it_is_keeps_the_file_value() {
    let mut wanted = shown(FILE);
    assert_eq!(wanted["server"]["api_key"], "***");
    wanted["server"]["bind"] = json!("127.0.0.1:9000");
    let text = merged(FILE, &wanted).unwrap();
    assert!(text.contains("api_key = 'my-literal-key'\n"), "{text}");
    assert!(!text.contains("***"), "{text}");
}

#[test]
fn s2_7_a_file_that_is_not_toml_is_refused() {
    assert!(merged("not = [toml", &shown(FILE)).is_err());
}

#[test]
fn s2_7_entries_written_inline_keep_their_keys_and_never_get_stars() {
    let file = "config-version = 0\nendpoint = [{ id = \"a\", base_url = \"https://a.example\", api_key = \"sk-inline-literal\" }, { id = \"b\" }]\n";
    let mut wanted = shown(file);
    assert_eq!(wanted["endpoint"][0]["api_key"], "***");
    wanted["endpoint"][1]["base_url"] = json!("https://b.example");
    let text = merged(file, &wanted).unwrap();
    assert!(text.contains("api_key = \"sk-inline-literal\""), "{text}");
    assert!(!text.contains("***"), "{text}");
    let back = Value::Object(shown(&text));
    assert_eq!(back["endpoint"][1]["base_url"], "https://b.example");
}

#[test]
fn s2_7_entries_sent_in_another_order_are_written_in_that_order() {
    let mut wanted = shown(FILE);
    let entries = wanted["local_model"].as_array().unwrap().clone();
    wanted["local_model"] = json!([entries[1], entries[0]]);
    let text = merged(FILE, &wanted).unwrap();
    let (a, b) = (
        text.find("name = \"a\"").unwrap(),
        text.find("name = \"b\"").unwrap(),
    );
    assert!(b < a, "{text}");
    // Each keeps its own comment.
    assert!(
        text.contains("# The second model.\n[[local_model]]\nname = \"b\""),
        "{text}"
    );
    assert!(
        text.contains("# The first model.\n[[local_model]]\nname = \"a\""),
        "{text}"
    );
    let back = Value::Object(shown(&text));
    assert_eq!(back["local_model"][0]["name"], "b");
    assert_eq!(back["local_model"][1]["context"], 8192);
}

#[test]
fn s2_7_reordered_entries_take_their_nested_tables_with_them() {
    let file = "config-version = 0

[[local_model]]
name = \"a\"
source = \"a.gguf\"

[[local_model.adapters]]
path = \"a-adapter.gguf\"

[local_model.env]
A = \"1\"

[[local_model]]
name = \"b\"
source = \"b.gguf\"

[[local_model.adapters]]
path = \"b-adapter.gguf\"
";
    let mut wanted = shown(file);
    let entries = wanted["local_model"].as_array().unwrap().clone();
    wanted["local_model"] = json!([entries[1], entries[0]]);
    let text = merged(file, &wanted).unwrap();
    let back = Value::Object(shown(&text));
    assert_eq!(back["local_model"][0]["name"], "b", "{text}");
    assert_eq!(
        back["local_model"][0]["adapters"][0]["path"], "b-adapter.gguf",
        "{text}"
    );
    assert_eq!(back["local_model"][1]["name"], "a", "{text}");
    assert_eq!(
        back["local_model"][1]["adapters"][0]["path"], "a-adapter.gguf",
        "{text}"
    );
    assert_eq!(back["local_model"][1]["env"]["A"], "1", "{text}");
    assert_eq!(back["local_model"][0].get("env"), None, "{text}");
}
