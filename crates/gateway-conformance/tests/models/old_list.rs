//! An old `[[local_model]]` entry's own fields in `GET /v1/models` (C-5.1,
//! S-9.2, C-12.3), and an embedding entry listed as never thinking (S-6.21,
//! C-5.2), checked from outside with the fake llama-server, whose chat
//! template can think.

use gateway_fakes::llama::Control;
use harness_gateway_client::fetch_model_catalog;
use serde_json::Value;

use super::harness_client::{api_root, block_on};
use super::tests::{finish, launch, setup, wait_for_list};

/// A `[[local_model]]` entry as the existing Gateway's files write it: its
/// list keys, and keys accepted with no effect (S-2.32).
const OLD_ENTRY: &str = "kind = \"chat\"\ndescription = \"A local model\"\ncontext = 32768\n\
    thinking = \"switchable\"\nmax_output = 8192\ndefault_temperature = 0.6\nimages = true\n\
    parallel_tool_calls = true\nvram_gb = 6.5\neffort_levels = [\"low\"]\ndefault_effort = \"low\"\n\
    adaptive_thinking = false\nvoices = []\nprovider = \"local\"\n";

/// The ids the Harness client takes from the list (C-5.2): all or nothing.
fn harness_ids(found: &gateway_conformance::discovery::Discovery) -> Vec<String> {
    let catalog = block_on(fetch_model_catalog(&api_root(found), &found.api_key)).unwrap();
    catalog
        .models()
        .iter()
        .map(|model| model.id().name().to_owned())
        .collect()
}

/// Whether Workshop counts `entry` as a chat model (C-5.2): a non-empty
/// `id` and no `kind` or `kind: "chat"`.
fn workshop_chat(entry: &Value) -> bool {
    entry["id"].as_str().is_some_and(|id| !id.is_empty())
        && entry.get("kind").is_none_or(|kind| kind == "chat")
}

#[test]
fn c5_1_s9_2_c12_3_an_old_entry_shows_its_list_fields() {
    let setup = setup(
        "old_entry_shows_its_list_fields",
        &Control::default(),
        &[("local-chat", OLD_ENTRY), ("plain", "")],
        "",
    );
    let (gateway, found) = launch(&setup);
    let list = wait_for_list(&found, &["local-chat", "plain"]);
    let old = &list["data"][0];
    assert_eq!(old["kind"], "chat", "{old}");
    assert_eq!(old["description"], "A local model", "{old}");
    assert_eq!(old["context"], 32768, "{old}");
    assert_eq!(old["thinking"], "switchable", "{old}");
    // Pictures are not built yet (feature 19), whatever `images` says.
    assert_eq!(old["images"], false, "{old}");
    assert_eq!(old["parallel_tool_calls"], true, "{old}");
    assert_eq!(old["max_output"], 8192, "{old}");
    assert_eq!(old["default_temperature"], 0.6, "{old}");
    // No effort or voice fields for local models (S-6.21, S-9.2).
    for key in [
        "effort_levels",
        "default_effort",
        "adaptive_thinking",
        "voices",
        "provider",
    ] {
        assert!(old.get(key).is_none(), "{key} in {old}");
    }
    // An entry without those keys: the defaults, and the two left out.
    let plain = &list["data"][1];
    assert_eq!(plain["kind"], "chat", "{plain}");
    assert_eq!(plain["description"], "", "{plain}");
    // Several tool calls for a chat entry that doesn't say (D-141).
    assert_eq!(plain["parallel_tool_calls"], true, "{plain}");
    assert!(plain.get("max_output").is_none(), "{plain}");
    assert!(plain.get("default_temperature").is_none(), "{plain}");
    assert!(workshop_chat(old) && workshop_chat(plain));
    assert_eq!(harness_ids(&found), ["local-chat", "plain"]);
    finish(setup, gateway);
}

#[test]
fn s6_21_c5_2_an_embedding_entry_is_listed_with_thinking_never() {
    let setup = setup(
        "embedding_entry_is_listed_with_thinking_never",
        &Control::default(),
        &[
            ("embed", "kind = \"embedding\"\n"),
            // Its own key says otherwise.
            (
                "embed-told",
                "kind = \"embedding\"\nthinking = \"switchable\"\n",
            ),
            ("chat", ""),
        ],
        "",
    );
    let (gateway, found) = launch(&setup);
    let list = wait_for_list(&found, &["embed", "embed-told", "chat"]);
    let entries = list["data"].as_array().unwrap();
    for entry in &entries[..2] {
        assert_eq!(entry["kind"], "embedding", "{entry}");
        assert_eq!(entry["thinking"], "never", "{entry}");
        // An embedding model makes no tool calls (S-9.2, D-141).
        assert_eq!(entry["parallel_tool_calls"], false, "{entry}");
        assert!(!workshop_chat(entry), "not in Workshop's chat picker");
    }
    // The fake's template can think: a chat model says so.
    assert_eq!(entries[2]["kind"], "chat");
    assert_eq!(entries[2]["thinking"], "switchable");
    assert_eq!(entries[2]["parallel_tool_calls"], true);
    assert!(workshop_chat(&entries[2]));
    // The Harness client still takes the whole list (C-5.2).
    assert_eq!(harness_ids(&found), ["embed", "embed-told", "chat"]);
    finish(setup, gateway);
}
