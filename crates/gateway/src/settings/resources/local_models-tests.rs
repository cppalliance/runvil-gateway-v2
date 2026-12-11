//! E-1.8: `[[local_model]]` entries added, replaced, changed in part and
//! removed on the settings as `GET /admin/config` shows them, and listed
//! with how each differs from what runs (E-1.6).

use super::Item;
use super::OnDisk;
use super::Pending;
use super::add;
use super::listing;
use super::one;
use super::patch;
use super::remove;
use super::replace;
use crate::settings::stage::review::Change;
use crate::settings::view::entries::Applies;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// The settings with two local models, an online one, a speech one, two
/// profiles and three aliases, as `GET /admin/config` shows them.
fn config() -> Map<String, Value> {
    object(json!({
        "config-version": 0,
        "local_model": [
            {"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M", "context": 8192,
             "env": {"CUDA_VISIBLE_DEVICES": "***"}},
            {"name": "coder", "source": "D:/models/coder.gguf"}
        ],
        "model": [{"name": "online", "endpoint": "acme"}],
        "stt_model": [{"name": "ears", "role": "live", "source": "x"}],
        "profile": [
            {"name": "work", "models": ["chat", "coder"]},
            {"name": "play", "models": ["coder"]}
        ],
        "alias": [
            {"name": "talk", "model": " chat "},
            {"name": "write", "model": "coder"},
            {"name": "shout", "model": "Chat"}
        ]
    }))
}

fn status(error: &crate::http::error::ApiError) -> (u16, &'static str) {
    (error.status().as_u16(), error.code())
}

#[test]
fn e1_8_post_adds_an_entry_at_the_end_and_refuses_a_name_already_used() {
    let mut doc = config();
    let sent = object(json!({"name": "new", "source": "D:/m/new.gguf", "context": 4096}));
    assert_eq!(add(&mut doc, sent.clone(), None).unwrap(), 2);
    assert_eq!(doc["local_model"][2], Value::Object(sent));
    // Not found on disk: nothing is added to what was sent.
    assert!(doc["local_model"][2].get("cache_type_k").is_none());
    for used in ["chat", "online", "ears"] {
        let mut doc = config();
        let error = add(&mut doc, object(json!({"name": used, "source": "x"})), None).unwrap_err();
        assert_eq!(status(&error), (409, "local_model_exists"), "{used}");
        let object = error.object();
        assert_eq!(object["type"], "invalid_request_error");
        assert!(object["message"].as_str().unwrap().contains(used));
        assert_eq!(doc, config(), "nothing changed");
    }
    // Letter case counts: "Chat" is another name.
    let mut doc = config();
    assert!(
        add(
            &mut doc,
            object(json!({"name": "Chat", "source": "x"})),
            None
        )
        .is_ok()
    );
    // No name, or not text: 400.
    for sent in [json!({"source": "x"}), json!({"name": 3, "source": "x"})] {
        let error = add(&mut config(), object(sent), None).unwrap_err();
        assert_eq!(status(&error), (400, "malformed_request"));
    }
    // The settings with no local model yet.
    let mut empty = object(json!({"config-version": 0}));
    add(
        &mut empty,
        object(json!({"name": "a", "source": "x"})),
        None,
    )
    .unwrap();
    assert_eq!(empty["local_model"], json!([{"name": "a", "source": "x"}]));
}

#[test]
fn e1_8_s2_7_a_model_found_on_disk_gets_the_three_defaults_and_its_source() {
    let found = OnDisk {
        source: Some("acme/Big-GGUF:Q4_K_M".to_owned()),
    };
    let mut doc = config();
    let sent = object(json!({"name": "acme/Big-GGUF:Q4_K_M", "default_temperature": 0.2}));
    add(&mut doc, sent, Some(&found)).unwrap();
    assert_eq!(
        doc["local_model"][2],
        json!({
            "name": "acme/Big-GGUF:Q4_K_M",
            "default_temperature": 0.2,
            "source": "acme/Big-GGUF:Q4_K_M",
            "context": 32768,
            "cache_type_k": "q8_0",
            "cache_type_v": "q8_0"
        })
    );
    // What is sent wins; null counts as not sent.
    let mut doc = config();
    let sent = object(json!({
        "name": "acme/Big-GGUF:Q4_K_M", "source": "D:/mine.gguf",
        "context": 4096, "cache_type_k": "f16", "cache_type_v": null
    }));
    add(&mut doc, sent, Some(&found)).unwrap();
    let entry = &doc["local_model"][2];
    assert_eq!(entry["source"], "D:/mine.gguf");
    assert_eq!(entry["context"], 4096);
    assert_eq!(entry["cache_type_k"], "f16");
    assert_eq!(entry["cache_type_v"], "q8_0");
    // An Ollama model: the defaults, but no source filled in.
    let mut doc = config();
    let sent = object(json!({"name": "ollama/llama3:8b"}));
    add(&mut doc, sent, Some(&OnDisk { source: None })).unwrap();
    assert!(doc["local_model"][2].get("source").is_none());
    assert_eq!(doc["local_model"][2]["context"], 32768);
}

#[test]
fn e1_8_put_replaces_one_entry_keeping_its_env_and_refusing_a_rename() {
    let mut doc = config();
    let at = replace(
        &mut doc,
        "chat",
        object(json!({"source": "acme/Chat-GGUF:Q8_0"})),
    )
    .unwrap();
    assert_eq!(at, 0);
    assert_eq!(
        doc["local_model"][0],
        json!({"source": "acme/Chat-GGUF:Q8_0", "name": "chat",
               "env": {"CUDA_VISIBLE_DEVICES": "***"}})
    );
    assert_eq!(doc["local_model"][1], config()["local_model"][1]);
    // The same name in the body is fine; env sent is taken as sent.
    let mut doc = config();
    let sent = object(json!({"name": "chat", "source": "s", "env": {}}));
    replace(&mut doc, "chat", sent).unwrap();
    assert_eq!(doc["local_model"][0]["env"], json!({}));
    // Another name: 400, nothing changed.
    let mut doc = config();
    let error = replace(
        &mut doc,
        "chat",
        object(json!({"name": "other", "source": "s"})),
    )
    .unwrap_err();
    assert_eq!(status(&error), (400, "malformed_request"));
    assert_eq!(doc, config());
    // No such entry (an online or speech model is none): 404.
    for missing in ["nope", "online", "ears", "Chat"] {
        let error = replace(&mut config(), missing, object(json!({"source": "s"}))).unwrap_err();
        assert_eq!(status(&error), (404, "local_model_not_found"), "{missing}");
        assert_eq!(error.object()["type"], "invalid_request_error");
    }
}

#[test]
fn e1_8_e1_6_patch_merges_into_one_entry() {
    let mut doc = config();
    let changes = json!({"context": null, "gpu_layers": 20, "env": {"CUDA_VISIBLE_DEVICES": null}});
    assert_eq!(patch(&mut doc, "chat", &changes).unwrap(), 0);
    assert_eq!(
        doc["local_model"][0],
        json!({"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M", "env": {}, "gpu_layers": 20})
    );
    // Its own name may be sent; another, or null, is a rename: 400.
    patch(&mut doc, "chat", &json!({"name": "chat"})).unwrap();
    for name in [json!("other"), Value::Null] {
        let error = patch(&mut config(), "chat", &json!({"name": name})).unwrap_err();
        assert_eq!(status(&error), (400, "malformed_request"));
    }
    let error = patch(&mut config(), "nope", &json!({})).unwrap_err();
    assert_eq!(status(&error), (404, "local_model_not_found"));
}

#[test]
fn e1_8_s9_12_delete_removes_the_name_from_profiles_and_the_aliases_pointing_at_it() {
    let mut doc = config();
    let removed = remove(&mut doc, "chat").unwrap();
    assert_eq!(removed.local_model, "chat");
    assert_eq!(removed.profiles, ["work"]);
    // Matched by exact name, spaces trimmed: "Chat" is another model.
    assert_eq!(removed.aliases, ["talk"]);
    assert_eq!(doc["local_model"], json!([config()["local_model"][1]]));
    assert_eq!(
        doc["profile"],
        json!([{"name": "work", "models": ["coder"]}, {"name": "play", "models": ["coder"]}])
    );
    assert_eq!(
        doc["alias"],
        json!([{"name": "write", "model": "coder"}, {"name": "shout", "model": "Chat"}])
    );
    // The last entry: an emptied list of entries goes; a profile keeps
    // its (now empty) list of models.
    let removed = remove(&mut doc, "coder").unwrap();
    assert_eq!(removed.profiles, ["work", "play"]);
    assert_eq!(removed.aliases, ["write"]);
    assert!(doc.get("local_model").is_none());
    assert_eq!(doc["profile"][1], json!({"name": "play", "models": []}));
    let mut alone = object(json!({"local_model": [{"name": "a", "source": "x"}],
        "alias": [{"name": "b", "model": "a"}]}));
    remove(&mut alone, "a").unwrap();
    assert_eq!(Value::Object(alone), json!({}));
    let error = remove(&mut doc, "chat").unwrap_err();
    assert_eq!(status(&error), (404, "local_model_not_found"));
}

fn change(path: &[&str], running: Value, pending: Value) -> Change {
    let segments = path.iter().map(|piece| (*piece).to_owned()).collect();
    Change::at(segments, (running, pending), Applies::Apply, false)
}

fn names_and_pending(items: &[Item]) -> Vec<(String, Option<Pending>)> {
    items
        .iter()
        .map(|item| {
            let name = item.entry["name"].as_str().unwrap().to_owned();
            (name, item.pending)
        })
        .collect()
}

#[test]
fn e1_8_e1_6_the_list_says_how_each_entry_differs_from_what_runs_removed_ones_last() {
    let running = object(json!({"local_model": [
        {"name": "gone", "source": "g"},
        {"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M", "context": 4096},
        {"name": "coder", "source": "D:/models/coder.gguf"}
    ]}));
    let mut current = config();
    current["local_model"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "fresh", "source": "f"}));
    let rows = [
        change(
            &["local_model", "gone"],
            json!({"name": "gone"}),
            Value::Null,
        ),
        change(
            &["local_model", "chat", "context"],
            json!(4096),
            json!(8192),
        ),
        change(
            &["local_model", "fresh"],
            Value::Null,
            json!({"name": "fresh"}),
        ),
        change(&["local", "max_queue"], json!(1), json!(2)),
    ];
    let items = listing(&current, &running, &rows);
    assert_eq!(
        names_and_pending(&items),
        [
            ("chat".to_owned(), Some(Pending::Changed)),
            ("coder".to_owned(), None),
            ("fresh".to_owned(), Some(Pending::Added)),
            ("gone".to_owned(), Some(Pending::Removed)),
        ]
    );
    // An item shows as the settings show it, with `pending`.
    assert_eq!(
        serde_json::to_value(&items[0]).unwrap(),
        json!({"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M", "context": 8192,
               "env": {"CUDA_VISIBLE_DEVICES": "***"}, "pending": "changed"})
    );
    assert_eq!(
        serde_json::to_value(&items[1]).unwrap()["pending"],
        Value::Null
    );
    // One by name, with what runs; a removed one can still be read.
    let (item, running_now) = one(&current, &running, &rows, "chat").unwrap();
    assert_eq!(item.pending, Some(Pending::Changed));
    assert_eq!(running_now.unwrap()["context"], 4096);
    let (item, running_now) = one(&current, &running, &rows, "fresh").unwrap();
    assert_eq!(item.pending, Some(Pending::Added));
    assert!(running_now.is_none());
    let (item, running_now) = one(&current, &running, &rows, "gone").unwrap();
    assert_eq!(item.pending, Some(Pending::Removed));
    assert_eq!(item.entry["source"], "g");
    assert_eq!(running_now.unwrap()["name"], "gone");
    assert!(one(&current, &running, &rows, "online").is_none());
    assert!(one(&current, &running, &rows, "nope").is_none());
}

#[test]
fn e1_8_e1_5_a_local_model_that_is_not_a_list_is_refused_never_dropped() {
    let hand = || object(json!({"local_model": {"name": "x", "source": "a/b:Q4"}}));
    let check = |error: crate::http::error::ApiError, doc: &Map<String, Value>| {
        assert_eq!(status(&error), (422, "config_write_rejected"));
        let object = error.object();
        assert_eq!(object["type"], "invalid_request_error");
        assert_eq!(object["errors"][0]["pointer"], "");
        assert!(
            object["message"]
                .as_str()
                .unwrap()
                .contains("[[local_model]]"),
            "{object}"
        );
        assert_eq!(*doc, hand(), "nothing changed");
    };
    let mut doc = hand();
    let sent = object(json!({"name": "new", "source": "a/b:Q8"}));
    check(add(&mut doc, sent, None).unwrap_err(), &doc);
    let mut doc = hand();
    check(
        replace(&mut doc, "x", object(json!({"source": "s"}))).unwrap_err(),
        &doc,
    );
    let mut doc = hand();
    check(
        patch(&mut doc, "x", &json!({"context": 1})).unwrap_err(),
        &doc,
    );
    let mut doc = hand();
    check(remove(&mut doc, "x").unwrap_err(), &doc);
}
