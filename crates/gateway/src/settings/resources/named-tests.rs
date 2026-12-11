//! E-1.11, E-1.12: `[[alias]]` and `[[profile]]` entries added, replaced,
//! changed in part and removed on the settings as `GET /admin/config`
//! shows them, and listed with how each differs from what runs (E-1.6),
//! as the local model entries are (E-1.8, decisions 417 and 418).

use super::ALIAS;
use super::Item;
use super::Kind;
use super::PROFILE;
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

/// The settings with two local models, two profiles and two aliases, as
/// `GET /admin/config` shows them.
fn config() -> Map<String, Value> {
    object(json!({
        "config-version": 0,
        "local_model": [
            {"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M"},
            {"name": "coder", "source": "D:/models/coder.gguf"}
        ],
        "profile": [
            {"name": "work", "models": ["chat", "coder"]},
            {"name": "play", "models": ["coder"]}
        ],
        "alias": [
            {"name": " talk ", "model": "chat"},
            {"name": "write", "model": "coder"}
        ]
    }))
}

fn status(error: &crate::http::error::ApiError) -> (u16, &'static str) {
    (error.status().as_u16(), error.code())
}

#[test]
fn e1_11_post_adds_an_alias_and_refuses_a_name_an_alias_has_letter_case_ignored() {
    let mut doc = config();
    let sent = object(json!({"name": "fast", "model": "chat"}));
    assert_eq!(add(&ALIAS, &mut doc, sent.clone()).unwrap(), 2);
    assert_eq!(doc["alias"][2], Value::Object(sent));
    for used in ["talk", "TALK", " Write "] {
        let mut doc = config();
        let sent = object(json!({"name": used, "model": "chat"}));
        let error = add(&ALIAS, &mut doc, sent).unwrap_err();
        assert_eq!(status(&error), (409, "alias_exists"), "{used}");
        let object = error.object();
        assert_eq!(object["type"], "invalid_request_error");
        assert_eq!(object["errors"][0]["pointer"], "/name");
        let message = object["message"].as_str().unwrap();
        assert!(
            message.ends_with("is already the name of an alias"),
            "{message}"
        );
        assert_eq!(doc, config(), "nothing changed");
    }
    // Only plain letters' case is ignored (S-9.12): the Kelvin sign is not
    // "k", so S-9.12's own check refuses it (422), not a 409 here.
    let mut doc = object(json!({"alias": [{"name": "k", "model": "chat"}]}));
    let sent = object(json!({"name": "\u{212A}", "model": "chat"}));
    assert_eq!(add(&ALIAS, &mut doc, sent).unwrap(), 1);
    let mut doc = object(json!({"alias": [{"name": "k", "model": "chat"}]}));
    let error = remove(&ALIAS, &mut doc, "\u{212A}").unwrap_err();
    assert_eq!(status(&error), (404, "alias_not_found"));
    assert_eq!(remove(&ALIAS, &mut doc, "K").unwrap(), "k");
    // A model's name is S-9.12's own check (422), not a 409 here.
    let mut doc = config();
    add(
        &ALIAS,
        &mut doc,
        object(json!({"name": "chat", "model": "coder"})),
    )
    .unwrap();
    // No name, or not text: 400 at /name.
    for sent in [
        json!({"model": "chat"}),
        json!({"name": 3, "model": "chat"}),
    ] {
        let error = add(&ALIAS, &mut config(), object(sent)).unwrap_err();
        assert_eq!(status(&error), (400, "malformed_request"));
        assert_eq!(error.object()["errors"][0]["pointer"], "/name");
    }
    // The settings with no alias yet.
    let mut empty = object(json!({"config-version": 0}));
    add(
        &ALIAS,
        &mut empty,
        object(json!({"name": "a", "model": "m"})),
    )
    .unwrap();
    assert_eq!(empty["alias"], json!([{"name": "a", "model": "m"}]));
}

#[test]
fn e1_12_post_adds_a_profile_and_refuses_a_name_a_profile_has_exactly() {
    let mut doc = config();
    let sent = object(json!({"name": "home", "models": ["chat"]}));
    assert_eq!(add(&PROFILE, &mut doc, sent.clone()).unwrap(), 2);
    assert_eq!(doc["profile"][2], Value::Object(sent));
    let mut doc = config();
    let error = add(&PROFILE, &mut doc, object(json!({"name": "work"}))).unwrap_err();
    assert_eq!(status(&error), (409, "profile_exists"));
    assert_eq!(error.object()["type"], "invalid_request_error");
    let message = error.object()["message"].as_str().unwrap().to_owned();
    assert!(
        message.ends_with("is already the name of a profile"),
        "{message}"
    );
    assert_eq!(doc, config());
    // Profile names count letter case and spaces (S-2.5 refuses the
    // spaces itself).
    for other in ["Work", " work"] {
        add(&PROFILE, &mut config(), object(json!({"name": other}))).unwrap();
    }
}

#[test]
fn e1_11_e1_12_put_replaces_one_entry_and_never_renames_it() {
    let mut doc = config();
    let at = replace(&ALIAS, &mut doc, "TALK", object(json!({"model": "coder"}))).unwrap();
    assert_eq!(at, 0);
    // Its name stays as written.
    assert_eq!(doc["alias"][0], json!({"model": "coder", "name": " talk "}));
    assert_eq!(doc["alias"][1], config()["alias"][1]);
    // Its own name (as the path matches it) may be sent; null is left out.
    for name in [json!("talk"), json!("Talk"), Value::Null] {
        let mut doc = config();
        let sent = object(json!({"name": name, "model": "coder"}));
        replace(&ALIAS, &mut doc, "talk", sent).unwrap();
        assert_eq!(doc["alias"][0]["name"], " talk ");
    }
    // Another name: 400 at /name, nothing changed.
    let mut doc = config();
    let sent = object(json!({"name": "other", "model": "coder"}));
    let error = replace(&ALIAS, &mut doc, "talk", sent).unwrap_err();
    assert_eq!(status(&error), (400, "malformed_request"));
    assert_eq!(error.object()["errors"][0]["pointer"], "/name");
    assert_eq!(doc, config());
    // A profile: replaced whole; its name matched exactly.
    let mut doc = config();
    replace(&PROFILE, &mut doc, "play", object(json!({"models": []}))).unwrap();
    assert_eq!(doc["profile"][1], json!({"models": [], "name": "play"}));
    let sent = object(json!({"name": "Play", "models": []}));
    let error = replace(&PROFILE, &mut config(), "play", sent).unwrap_err();
    assert_eq!(status(&error), (400, "malformed_request"));
    // No such entry: 404 with the kind's code.
    let error = replace(&ALIAS, &mut config(), "nope", Map::new()).unwrap_err();
    assert_eq!(status(&error), (404, "alias_not_found"));
    assert_eq!(error.object()["type"], "invalid_request_error");
    for missing in ["nope", "Work", "chat"] {
        let error = replace(&PROFILE, &mut config(), missing, Map::new()).unwrap_err();
        assert_eq!(status(&error), (404, "profile_not_found"), "{missing}");
    }
}

#[test]
fn e1_11_e1_12_e1_6_patch_merges_into_one_entry() {
    let mut doc = config();
    assert_eq!(
        patch(&PROFILE, &mut doc, "work", &json!({"models": ["chat"]})).unwrap(),
        0
    );
    assert_eq!(
        doc["profile"][0],
        json!({"name": "work", "models": ["chat"]})
    );
    patch(&PROFILE, &mut doc, "work", &json!({"models": null})).unwrap();
    assert_eq!(doc["profile"][0], json!({"name": "work"}));
    let mut doc = config();
    patch(&ALIAS, &mut doc, " Write", &json!({"model": "chat"})).unwrap();
    assert_eq!(doc["alias"][1], json!({"name": "write", "model": "chat"}));
    // Its own name in another spelling (letter case, spaces) is accepted,
    // and the name stays as written: a patch never renames.
    for spelling in ["WRITE", " write "] {
        let mut doc = config();
        let changes = json!({"name": spelling, "model": "chat"});
        patch(&ALIAS, &mut doc, "write", &changes).unwrap();
        assert_eq!(doc["alias"][1], json!({"name": "write", "model": "chat"}));
    }
    // Another name, or null, is a rename: 400.
    for name in [json!("other"), Value::Null] {
        let error = patch(&ALIAS, &mut config(), "write", &json!({"name": name})).unwrap_err();
        assert_eq!(status(&error), (400, "malformed_request"));
    }
    let error = patch(&PROFILE, &mut config(), "nope", &json!({})).unwrap_err();
    assert_eq!(status(&error), (404, "profile_not_found"));
}

#[test]
fn e1_11_e1_12_delete_removes_the_entry_and_drops_an_emptied_list() {
    let mut doc = config();
    assert_eq!(remove(&ALIAS, &mut doc, "Talk").unwrap(), " talk ");
    assert_eq!(doc["alias"], json!([{"name": "write", "model": "coder"}]));
    assert_eq!(remove(&ALIAS, &mut doc, "write").unwrap(), "write");
    assert!(doc.get("alias").is_none());
    // Removing a profile touches nothing else (the saved selection is
    // not in the settings, E-1.12).
    let mut doc = config();
    assert_eq!(remove(&PROFILE, &mut doc, "work").unwrap(), "work");
    let mut expected = config();
    expected.insert(
        "profile".to_owned(),
        json!([{"name": "play", "models": ["coder"]}]),
    );
    assert_eq!(doc, expected);
    remove(&PROFILE, &mut doc, "play").unwrap();
    assert!(doc.get("profile").is_none());
    let error = remove(&PROFILE, &mut doc, "play").unwrap_err();
    assert_eq!(status(&error), (404, "profile_not_found"));
    let error = remove(&ALIAS, &mut config(), "chat").unwrap_err();
    assert_eq!(status(&error), (404, "alias_not_found"));
}

#[test]
fn e1_11_e1_12_e1_5_an_entry_list_that_is_not_a_list_is_refused_never_dropped() {
    for (kind, section, name) in [(&ALIAS, "alias", "a"), (&PROFILE, "profile", "p")] {
        let hand = || object(json!({ section: {"name": name, "model": "m"} }));
        let check = |error: crate::http::error::ApiError, doc: &Map<String, Value>| {
            assert_eq!(status(&error), (422, "config_write_rejected"), "{section}");
            let object = error.object();
            assert_eq!(object["type"], "invalid_request_error");
            assert_eq!(object["errors"][0]["pointer"], "");
            let message = object["message"].as_str().unwrap();
            assert!(message.contains(&format!("[[{section}]]")), "{message}");
            assert_eq!(*doc, hand(), "nothing changed");
        };
        let mut doc = hand();
        let sent = object(json!({"name": "new", "model": "m"}));
        check(add(kind, &mut doc, sent).unwrap_err(), &doc);
        let mut doc = hand();
        check(replace(kind, &mut doc, name, Map::new()).unwrap_err(), &doc);
        let mut doc = hand();
        check(patch(kind, &mut doc, name, &json!({})).unwrap_err(), &doc);
        let mut doc = hand();
        check(remove(kind, &mut doc, name).unwrap_err(), &doc);
    }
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

/// Lists `kind` from `current` against `running` with `rows`, and reads
/// each name one at a time.
fn check_listing(kind: &Kind, section: &str) {
    let entry = |name: &str, field: Value| json!({"name": name, "x": field});
    let running = object(json!({ section: [
        entry("gone", json!(1)), entry("same", json!(1)), entry("moved", json!(1))
    ]}));
    let current = object(json!({ section: [
        entry("same", json!(1)), entry("moved", json!(2)), entry("fresh", json!(1))
    ]}));
    let rows = [
        change(&[section, "gone"], json!({"name": "gone"}), Value::Null),
        change(&[section, "moved", "x"], json!(1), json!(2)),
        change(&[section, "fresh"], Value::Null, json!({"name": "fresh"})),
        change(&["local", "max_queue"], json!(1), json!(2)),
    ];
    let items = listing(kind, &current, &running, &rows);
    assert_eq!(
        names_and_pending(&items),
        [
            ("same".to_owned(), None),
            ("moved".to_owned(), Some(Pending::Changed)),
            ("fresh".to_owned(), Some(Pending::Added)),
            ("gone".to_owned(), Some(Pending::Removed)),
        ],
        "{section}"
    );
    assert_eq!(
        serde_json::to_value(&items[1]).unwrap(),
        json!({"name": "moved", "x": 2, "pending": "changed"})
    );
    let (item, runs) = one(kind, &current, &running, &rows, "moved").unwrap();
    assert_eq!(item.pending, Some(Pending::Changed));
    assert_eq!(runs.unwrap()["x"], 1);
    let (item, runs) = one(kind, &current, &running, &rows, "fresh").unwrap();
    assert_eq!(item.pending, Some(Pending::Added));
    assert!(runs.is_none());
    // A removed one can still be read; a write to it is 404 (it is not in
    // the settings a write changes).
    let (item, runs) = one(kind, &current, &running, &rows, "gone").unwrap();
    assert_eq!(item.pending, Some(Pending::Removed));
    assert_eq!(runs.unwrap()["name"], "gone");
    let error = patch(kind, &mut current.clone(), "gone", &json!({})).unwrap_err();
    assert_eq!(error.status().as_u16(), 404);
    assert!(one(kind, &current, &running, &rows, "nope").is_none());
}

#[test]
fn e1_11_e1_12_e1_6_the_list_says_how_each_entry_differs_from_what_runs_removed_ones_last() {
    check_listing(&ALIAS, "alias");
    check_listing(&PROFILE, "profile");
    // An alias read by name: spaces trimmed, letter case ignored.
    let doc = config();
    let (item, runs) = one(&ALIAS, &doc, &doc, &[], "TALK").unwrap();
    assert_eq!(item.entry["name"], " talk ");
    assert_eq!(item.pending, None);
    assert_eq!(runs.unwrap()["model"], "chat");
    assert!(one(&PROFILE, &doc, &doc, &[], "WORK").is_none());
}
