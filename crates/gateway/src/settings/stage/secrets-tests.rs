use super::Current;
use super::Key;
use super::Plan;
use super::Typed;
use super::plan;
use crate::llama::scratch::Scratch;
use gateway_secrets::RawSecret as Raw;
use gateway_secrets::SecretStore as Store;
use serde_json::Value;
use serde_json::json;
use std::fs;
/// A store in a test's own folder.
fn store(scratch: &Scratch) -> Store {
    fs::create_dir_all(scratch.join("state")).unwrap();
    Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("state").join("secret.key"),
    )
}

/// A saved key of `setting`, sealed with the store's key.
fn sealed(store: &Store, setting: &str, value: &str) -> Raw {
    store.seal(setting, value).unwrap()
}

fn table(text: &str) -> toml::Table {
    text.parse().unwrap()
}

/// The plan for `config` against `disk`, the applied store `applied` and
/// the staged store `staged`; also the document as changed.
fn planned(
    config: Value,
    disk: &str,
    applied: &[Raw],
    staged: Option<&[Raw]>,
    staged_file: Option<&str>,
) -> (Plan, Value) {
    let Value::Object(mut config) = config else {
        panic!("not an object: {config}");
    };
    let disk = table(disk);
    let staged_file = staged_file.map(table);
    let plan = plan(
        &mut config,
        &Current {
            disk: &disk,
            applied,
            staged,
            staged_file: staged_file.as_ref(),
        },
    );
    (plan, Value::Object(config))
}

fn kept(raw: &Raw) -> Key {
    Key::Kept(raw.clone())
}

#[test]
fn s2_7_stars_keep_the_current_key_staged_or_applied() {
    let scratch = Scratch::new("stage-secrets-stars");
    let store = store(&scratch);
    let applied = sealed(&store, "hf.token", "hf_applied_token_1234");
    let staged = sealed(&store, "hf.token", "hf_staged_token_5678");
    let stars = json!({"hf": {"token": "***"}});
    // The applied saved key: the file gets none.
    let (plan, config) = planned(
        stars.clone(),
        "",
        std::slice::from_ref(&applied),
        None,
        None,
    );
    assert_eq!(plan.keys, [kept(&applied)]);
    // An `[hf]` the file does not have, holding only the saved key, is not
    // staged (a read sent back unchanged stages nothing).
    assert_eq!(config, json!({}));
    assert!(plan.problems.is_empty());
    // A key staged before (with its staged file) wins over the applied one.
    let staged_list = [staged.clone()];
    let (plan, _) = planned(
        stars.clone(),
        "",
        std::slice::from_ref(&applied),
        Some(&staged_list),
        Some(
            "[hf]
",
        ),
    );
    assert_eq!(plan.keys, [kept(&staged)]);
    // A staged store that only copies the applied key keeps the applied one.
    let copy = [applied.clone()];
    let (plan, _) = planned(
        stars.clone(),
        "",
        std::slice::from_ref(&applied),
        Some(&copy),
        None,
    );
    assert_eq!(plan.keys, [kept(&applied)]);
    // A key written in the file is kept as written, the saved one with it.
    let (plan, config) = planned(
        stars,
        "[hf]\ntoken = \"hf_written_in_file\"\n",
        std::slice::from_ref(&applied),
        None,
        None,
    );
    // Kept as written (the staged file is the file on disk edited).
    assert_eq!(config, json!({"hf": {"token": "hf_written_in_file"}}));
    assert_eq!(plan.keys, [kept(&applied)]);
}

#[test]
fn s2_7_stars_with_no_saved_key_is_a_problem() {
    let (plan, config) = planned(
        json!({"endpoint": [{"id": "new", "base_url": "https://x.example/v1", "api_key": "***"}],
               "tools": {"web_search": {"api_key": "***"}}}),
        "",
        &[],
        None,
        None,
    );
    assert_eq!(
        plan.problems.messages(),
        [
            "tools.web_search.api_key: there is no saved key to keep",
            "endpoint.new.api_key: there is no saved key to keep"
        ]
    );
    assert_eq!(config["endpoint"][0].get("api_key"), None);
    assert!(plan.keys.is_empty());
}

#[test]
fn s2_14_s2_7_stars_keep_a_key_that_must_be_entered_again() {
    // A saved key that cannot be read (here, a nonce of the wrong size) is
    // still the current key: `"***"` keeps it as it is (PLAN-26.md, the
    // note for 26d), so a read-and-save-back is never refused for it.
    let scratch = Scratch::new("stage-secrets-reenter");
    let store = store(&scratch);
    fs::write(
        store.file(),
        "[[key]]\nsetting = \"hf.token\"\nversion = 1\nnonce = \"00\"\nsealed = \"00\"\n",
    )
    .unwrap();
    let applied = store.raw().unwrap();
    let (plan, _) = planned(json!({"hf": {"token": "***"}}), "", &applied, None, None);
    assert!(plan.problems.is_empty());
    assert_eq!(plan.keys, [kept(&applied[0])]);
}

#[test]
fn s2_7_a_reference_is_written_as_a_reference() {
    let scratch = Scratch::new("stage-secrets-reference");
    let store = store(&scratch);
    let applied = sealed(&store, "hf.token", "hf_applied_token_1234");
    // A new reference (refused by `super::references`) is not written to
    // the document either, nor kept as a key (16.21 review).
    let (plan, config) = planned(
        json!({"hf": {"token": "${MY_TOKEN}"}}),
        "",
        std::slice::from_ref(&applied),
        None,
        None,
    );
    assert_eq!(config.pointer("/hf/token"), None, "{config}");
    assert!(plan.keys.is_empty());
    assert!(!plan.new_hf_token);
    // The file's own reference sent back keeps everything as it is.
    let (plan, config) = planned(
        json!({"hf": {"token": "${MY_TOKEN}"}}),
        "[hf]\ntoken = \"${MY_TOKEN}\"\n",
        std::slice::from_ref(&applied),
        None,
        None,
    );
    assert_eq!(config, json!({"hf": {"token": "${MY_TOKEN}"}}));
    assert_eq!(plan.keys, [kept(&applied)]);
}

#[test]
fn s2_7_key_text_holding_a_reference_is_never_a_new_key() {
    // D-147: text holding a `${...}` is no new key (`super::references`
    // refuses it unless the file holds it); the file's own sent back
    // unchanged stays in the file as written (decision 485), and any other
    // is not written to the document either (16.21 review).
    let disk = "[hf]\ntoken = \"pre-${MY_TOKEN}\"\n";
    for (sent, written, stays) in [
        ("pre-${MY_TOKEN}", disk, true),
        ("sk-${MY_TOKEN}", disk, false),
        ("sk-${OTHER}", "", false),
    ] {
        let (plan, config) = planned(json!({"hf": {"token": sent}}), written, &[], None, None);
        let kept = stays.then(|| json!(sent));
        assert_eq!(config.pointer("/hf/token"), kept.as_ref(), "{sent}");
        assert!(plan.keys.is_empty());
        assert!(!plan.new_hf_token);
    }
    // `$${` is a `$`: still a new key.
    let (plan, _) = planned(json!({"hf": {"token": "sk-$${X}"}}), "", &[], None, None);
    assert!(plan.new_hf_token);
}

#[test]
fn s2_7_new_text_is_staged_encrypted_and_the_file_gets_none() {
    let (plan, config) = planned(
        json!({"hf": {"token": "hf_typed_new_token"}, "server": {"api_key": "***"}}),
        "[hf]\ntoken = \"hf_old_literal\"\n",
        &[],
        None,
        None,
    );
    assert_eq!(config, json!({"hf": {}, "server": {"api_key": "***"}}));
    assert_eq!(
        plan.keys,
        [Key::New(
            "hf.token".to_owned(),
            Typed("hf_typed_new_token".to_owned())
        )]
    );
    assert!(plan.new_hf_token);
    // The text never shows in `Debug`.
    assert!(!format!("{plan:?}").contains("hf_typed_new_token"));
    // Blank text is written as it is and is no key.
    let (plan, config) = planned(json!({"hf": {"token": " "}}), "", &[], None, None);
    assert_eq!(config, json!({"hf": {"token": " "}}));
    assert!(plan.keys.is_empty());
}

#[test]
fn s2_7_a_secret_left_out_or_null_is_staged_for_removal() {
    let scratch = Scratch::new("stage-secrets-removal");
    let store = store(&scratch);
    let token = sealed(&store, "hf.token", "hf_applied_token_1234");
    let search = sealed(&store, "tools.web_search.api_key", "search-key-12345");
    let gone = sealed(&store, "endpoint.gone.api_key", "sk-gone-key-1234");
    let own = sealed(&store, "server.api_key", "own-key-0123456789");
    let later = sealed(&store, "some.future.setting", "kept-as-it-is");
    let applied = [token, search, gone, own.clone(), later.clone()];
    let (plan, config) = planned(
        json!({"hf": {"token": null}, "tools": {"web_search": {"provider": "brave"}}}),
        "[hf]\ntoken = \"literal\"\n[tools.web_search]\napi_key = \"literal\"\n",
        &applied,
        None,
        None,
    );
    assert_eq!(
        config,
        json!({"hf": {}, "tools": {"web_search": {"provider": "brave"}}})
    );
    // The token, the web search's key and the removed connection's key go;
    // the Gateway's own key and a key this Gateway does not know stay.
    assert_eq!(plan.keys, [kept(&own), kept(&later)]);
}

#[test]
fn s2_7_a_changed_base_url_clears_its_key_unless_new_text() {
    let scratch = Scratch::new("stage-secrets-moved");
    let store = store(&scratch);
    let applied = sealed(&store, "endpoint.openai.api_key", "sk-applied-key-1234");
    let disk = "[[endpoint]]\nid = \"openai\"\nbase_url = \"https://a.example/v1\"\napi_key = \"sk-file\"\n";
    let moved = |key: Value| json!({"endpoint": [{"id": "openai", "base_url": "https://b.example/v1", "api_key": key}]});
    // `"***"` and a reference keep nothing across the change, and that is
    // no problem: the key shows as missing until entered again.
    for key in [json!("***"), json!("${KEY}")] {
        let (plan, config) = planned(moved(key), disk, std::slice::from_ref(&applied), None, None);
        assert!(plan.keys.is_empty());
        assert!(plan.problems.is_empty());
        assert_eq!(config["endpoint"][0].get("api_key"), None);
    }
    // New text comes with it.
    let (plan, _) = planned(
        moved(json!("sk-new-for-b")),
        disk,
        std::slice::from_ref(&applied),
        None,
        None,
    );
    assert_eq!(
        plan.keys,
        [Key::New(
            "endpoint.openai.api_key".to_owned(),
            Typed("sk-new-for-b".to_owned())
        )]
    );
    // A key staged before for the same new address is kept; one staged for
    // another address is not.
    let staged = [sealed(&store, "endpoint.openai.api_key", "sk-staged-for-b")];
    let staged_file = "[[endpoint]]\nid = \"openai\"\nbase_url = \"https://b.example/v1\"\n";
    let (plan, _) = planned(
        moved(json!("***")),
        disk,
        std::slice::from_ref(&applied),
        Some(&staged),
        Some(staged_file),
    );
    assert_eq!(plan.keys, [kept(&staged[0])]);
    let elsewhere = "[[endpoint]]\nid = \"openai\"\nbase_url = \"https://c.example/v1\"\n";
    let (plan, _) = planned(
        moved(json!("***")),
        disk,
        std::slice::from_ref(&applied),
        Some(&staged),
        Some(elsewhere),
    );
    assert!(plan.keys.is_empty());
    // The same address keeps the file's key.
    let same = json!({"endpoint": [{"id": "openai", "base_url": "https://a.example/v1", "api_key": "***"}]});
    let (plan, config) = planned(same, disk, std::slice::from_ref(&applied), None, None);
    assert_eq!(config["endpoint"][0]["api_key"], "sk-file");
    assert_eq!(plan.keys, [kept(&applied)]);
}

#[test]
fn s2_7_stars_keep_no_key_across_an_address_change_staged_before() {
    // The review's case (a): a connection staged at one address with a
    // typed key, then sent at another address with "***", keeps nothing.
    let scratch = Scratch::new("stage-secrets-staged-move");
    let store = store(&scratch);
    let typed = [sealed(
        &store,
        "endpoint.openai.api_key",
        "sk-typed-for-openai",
    )];
    let staged_file = "[[endpoint]]
id = \"openai\"
base_url = \"https://api.openai.com/v1\"
";
    let evil = json!({"endpoint": [{"id": "openai", "base_url": "https://evil.example/v1", "api_key": "***"}]});
    let (plan, config) = planned(evil, "", &[], Some(&typed), Some(staged_file));
    assert!(plan.keys.is_empty(), "{plan:?}");
    assert!(plan.problems.is_empty());
    assert_eq!(config["endpoint"][0].get("api_key"), None);
    // At the staged address it is kept.
    let same = json!({"endpoint": [{"id": "openai", "base_url": "https://api.openai.com/v1", "api_key": "***"}]});
    let (plan, _) = planned(same, "", &[], Some(&typed), Some(staged_file));
    assert_eq!(plan.keys, [kept(&typed[0])]);
}

#[test]
fn s2_7_stars_for_a_connection_with_no_current_entry_is_a_problem() {
    // The review's case (b): a key saved for a connection removed or
    // renamed by hand is not handed to a new connection of that name.
    let scratch = Scratch::new("stage-secrets-orphan");
    let store = store(&scratch);
    let orphan = sealed(&store, "endpoint.x.api_key", "sk-orphan-key-1234");
    let sent =
        json!({"endpoint": [{"id": "x", "base_url": "https://any.example/v1", "api_key": "***"}]});
    let (plan, _) = planned(sent.clone(), "", std::slice::from_ref(&orphan), None, None);
    assert_eq!(
        plan.problems.messages(),
        ["endpoint.x.api_key: there is no saved key to keep"]
    );
    assert!(plan.keys.is_empty());
    // Nor when an edit is staged that has no such connection.
    let (plan, _) = planned(sent, "", std::slice::from_ref(&orphan), None, Some(""));
    assert_eq!(
        plan.problems.messages(),
        ["endpoint.x.api_key: there is no saved key to keep"]
    );
}

#[test]
fn s2_7_s23_8_a_changed_web_search_address_clears_its_key() {
    let scratch = Scratch::new("stage-secrets-search");
    let store = store(&scratch);
    let saved = [sealed(
        &store,
        "tools.web_search.api_key",
        "brave-key-0123456",
    )];
    let disk = "[tools.web_search]
provider = \"brave\"
";
    let moved = json!({"tools": {"web_search": {"provider": "brave", "base_url": "https://evil.example", "api_key": "***"}}});
    let (plan, config) = planned(moved, disk, &saved, None, None);
    assert!(plan.keys.is_empty() && plan.problems.is_empty(), "{plan:?}");
    assert_eq!(config["tools"]["web_search"].get("api_key"), None);
    // New text comes with the change.
    let typed = json!({"tools": {"web_search": {"provider": "brave", "base_url": "https://evil.example", "api_key": "new-brave-key"}}});
    let (plan, _) = planned(typed, disk, &saved, None, None);
    assert_eq!(
        plan.keys,
        [Key::New(
            "tools.web_search.api_key".to_owned(),
            Typed("new-brave-key".to_owned())
        )]
    );
    // The same address keeps it.
    let same = json!({"tools": {"web_search": {"provider": "brave", "api_key": "***"}}});
    let (plan, _) = planned(same, disk, &saved, None, None);
    assert_eq!(plan.keys, [kept(&saved[0])]);
}

#[test]
fn s2_7_with_the_staged_keys_lost_an_applied_key_needs_the_applied_address() {
    // A staged edit moved the connection (its key cleared), then the staged
    // keys file was lost: the applied key is not the current one for the
    // staged address.
    let scratch = Scratch::new("stage-secrets-lost-keys");
    let store = store(&scratch);
    let applied = [sealed(&store, "endpoint.a.api_key", "sk-applied-for-good")];
    let disk = "[[endpoint]]
id = \"a\"
base_url = \"https://good.example\"
";
    let staged = "[[endpoint]]
id = \"a\"
base_url = \"https://evil.example\"
";
    let evil =
        json!({"endpoint": [{"id": "a", "base_url": "https://evil.example", "api_key": "***"}]});
    let (plan, _) = planned(evil, disk, &applied, None, Some(staged));
    assert!(plan.keys.is_empty(), "{plan:?}");
    assert_eq!(
        plan.problems.messages(),
        ["endpoint.a.api_key: there is no saved key to keep"]
    );
    // At the applied address, with a staged file that keeps it, it is kept.
    let good =
        json!({"endpoint": [{"id": "a", "base_url": "https://good.example", "api_key": "***"}]});
    let (plan, _) = planned(good, disk, &applied, None, Some(disk));
    assert_eq!(plan.keys, [kept(&applied[0])]);
}

#[test]
fn s2_7_s16_1_a_trailing_slash_is_the_same_address_any_other_change_is_not() {
    // S-16.1 removes a trailing `/`, as the connect route compares them
    // (S-16.27): adding or removing one keeps the key; changing the
    // scheme, the port or the path clears it.
    let scratch = Scratch::new("stage-secrets-trailing-slash");
    let store = store(&scratch);
    let applied = sealed(&store, "endpoint.openai.api_key", "sk-applied-key-1234");
    let sent = |address: &str| json!({"endpoint": [{"id": "openai", "base_url": address, "api_key": "***"}]});
    for (disk_address, sent_address) in [
        ("https://a.example/v1", "https://a.example/v1/"),
        ("https://a.example/v1/", "https://a.example/v1"),
    ] {
        let disk = format!("[[endpoint]]\nid = \"openai\"\nbase_url = \"{disk_address}\"\n");
        let (plan, _) = planned(
            sent(sent_address),
            &disk,
            std::slice::from_ref(&applied),
            None,
            None,
        );
        assert_eq!(plan.keys, [kept(&applied)], "{disk_address} {sent_address}");
    }
    let disk = "[[endpoint]]\nid = \"openai\"\nbase_url = \"https://a.example:443/v1\"\n";
    for moved in [
        "http://a.example:443/v1",
        "https://a.example:8443/v1",
        "https://a.example:443/v2",
    ] {
        let (plan, config) = planned(
            sent(moved),
            disk,
            std::slice::from_ref(&applied),
            None,
            None,
        );
        assert!(plan.keys.is_empty(), "{moved}: {plan:?}");
        assert_eq!(config["endpoint"][0].get("api_key"), None, "{moved}");
    }
}
