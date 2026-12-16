use super::Fields;
use super::ModelKind;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use crate::settings::LocalModel;
use serde_json::Value;
use serde_json::json;
/// The `[[local_model]]` entry written `lines` (after its name and
/// source), read as the settings file reads it.
fn entry(lines: &str) -> LocalModel {
    toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap()
}

/// The list entry of the ready model `m` loaded from `model`.
fn listed(model: &LocalModel) -> Value {
    let models = Models::new(["m".to_owned()], 1_700_000_000);
    let fields = Fields::of(model, false);
    let listing = Listing {
        context: Some(8192),
        thinking: Thinking::of(fields.kind.never_thinks(), model.thinking.as_deref(), None),
        own_limit: None,
        fields,
        file: crate::llama::models::FileFacts::default(),
    };
    let upstream = Upstream {
        port: 1,
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("m", listing, upstream));
    let list: Value = serde_json::from_slice(&models.list_body()).unwrap();
    list["data"][0].clone()
}

#[test]
fn s9_2_entry_kind_description_and_capabilities_are_listed() {
    let model = entry(
        "kind = \"embedding\"\ndescription = \"Finds similar notes\"\nparallel_tool_calls = true\n\
         max_output = 512\ndefault_temperature = 0.6\n",
    );
    assert_eq!(
        Fields::of(&model, false),
        Fields {
            kind: ModelKind::Embedding,
            description: "Finds similar notes".to_owned(),
            parallel_tool_calls: Some(true),
            max_output: Some(512),
            default_temperature: Some(0.6),
        }
    );
    assert_eq!(
        listed(&model),
        json!({
            "id": "m",
            "object": "model",
            "created": 1_700_000_000,
            "owned_by": "runvil-gateway",
            "kind": "embedding",
            "description": "Finds similar notes",
            "context": 8192,
            "thinking": "never",
            "images": false,
            "parallel_tool_calls": true,
            "max_output": 512,
            "default_temperature": 0.6
        })
    );
    // S-9.2's order: the capability fields after `thinking`.
    let models = Models::new(["c".to_owned()], 0);
    let fields = Fields::of(
        &entry("kind = \"classifier\"\nmax_output = 7\ndefault_temperature = 1\n"),
        false,
    );
    assert_eq!(fields.kind, ModelKind::Classifier);
    let listing = Listing {
        context: Some(4),
        thinking: Thinking::Never,
        own_limit: None,
        fields,
        file: crate::llama::models::FileFacts::default(),
    };
    let upstream = Upstream {
        port: 1,
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    models.ready("c", listing, upstream);
    let body = String::from_utf8(models.list_body()).unwrap();
    assert!(
        body.contains(r#""kind":"classifier","description":"","context":4,"thinking":"never","images":false,"parallel_tool_calls":false,"max_output":7,"default_temperature":1.0}"#),
        "{body}"
    );
}

#[test]
fn s9_2_max_output_and_default_temperature_left_out_when_not_set() {
    let model = entry("kind = \"chat\"\n");
    let found = listed(&model);
    let keys: Vec<&str> = found
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert!(!keys.contains(&"max_output"), "{found}");
    assert!(!keys.contains(&"default_temperature"), "{found}");
    assert_eq!(found["kind"], "chat");
    assert_eq!(found["description"], "");
    assert_eq!(found["parallel_tool_calls"], true);
    // Left out altogether: the same defaults.
    assert_eq!(Fields::of(&entry(""), false), Fields::of(&model, false));
    assert_eq!(Fields::of(&entry(""), false), Fields::default());
}

#[test]
fn s9_2_images_stays_false_until_pictures_work() {
    // Pictures are feature 19: until then no model says it takes them.
    let found = listed(&entry("images = true\n"));
    assert_eq!(found["images"], false, "{found}");
}

#[test]
fn s9_2_parallel_tool_calls_is_the_entry_s_else_true_for_a_chat_model() {
    // D-141: the entry's key; when not set, `true` for a chat entry
    // (D-116) and `false` for an embedding or classifier entry.
    for (lines, listed_as) in [
        ("", true),
        ("kind = \"chat\"\n", true),
        ("parallel_tool_calls = false\n", false),
        ("kind = \"chat\"\nparallel_tool_calls = true\n", true),
        ("kind = \"embedding\"\n", false),
        ("kind = \"classifier\"\n", false),
        ("kind = \"embedding\"\nparallel_tool_calls = true\n", true),
    ] {
        let found = listed(&entry(lines));
        assert_eq!(
            found["parallel_tool_calls"], listed_as,
            "{lines:?}: {found}"
        );
    }
}

#[test]
fn s9_2_s9_16_without_a_kind_key_the_file_decides_embedding() {
    // No `kind`: the file's rules say (S-9.16), and such a model makes no
    // tool calls and never thinks.
    let found = Fields::of(&entry(""), true);
    assert_eq!(found.kind, ModelKind::Embedding);
    assert!(!found.parallel_tool_calls());
    assert!(found.kind.never_thinks());
    // The entry's `kind` comes first.
    assert_eq!(
        Fields::of(&entry("kind = \"chat\"\n"), true).kind,
        ModelKind::Chat
    );
    assert_eq!(
        Fields::of(&entry("kind = \"classifier\"\n"), true).kind,
        ModelKind::Classifier
    );
    assert_eq!(Fields::of(&entry(""), false).kind, ModelKind::Chat);
}
