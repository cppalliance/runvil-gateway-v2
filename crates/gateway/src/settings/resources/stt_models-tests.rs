//! E-1.13: `[[stt_model]]` entries (live transcription, S-23.3) added,
//! replaced, changed in part and removed on the settings as
//! `GET /admin/config` shows them, through the shared engine (E-1.6).

use super::STT_MODEL;
use crate::settings::resources::named::Pending;
use crate::settings::resources::named::add;
use crate::settings::resources::named::listing;
use crate::settings::resources::named::one;
use crate::settings::resources::named::patch;
use crate::settings::resources::named::remove;
use crate::settings::resources::named::replace;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// The settings with two speech models, a local model, an online model
/// and two profiles, as `GET /admin/config` shows them.
fn config() -> Map<String, Value> {
    object(json!({
        "config-version": 0,
        "local_model": [{"name": "chat", "source": "acme/Chat-GGUF:Q4_K_M"}],
        "model": [{"name": "claude/sonnet", "context": 1, "endpoints": ["claude"]}],
        "stt_model": [
            {"name": "ears", "role": "interim", "source": "https://h.example/ears.bin"},
            {"name": "ears-final", "role": "final", "source": "https://h.example/final.bin"}
        ],
        "profile": [
            {"name": "default", "models": ["chat", "ears", "ears-final"]},
            {"name": "quick", "models": ["ears"]},
            {"name": "quiet", "models": ["chat"]}
        ]
    }))
}

fn status(error: &crate::http::error::ApiError) -> (u16, &'static str) {
    (error.status().as_u16(), error.code())
}

#[test]
fn e1_13_post_adds_an_entry_and_refuses_a_name_any_model_entry_has() {
    let mut doc = config();
    let sent = object(json!({"name": "ears-2", "role": "interim", "source": "D:/e.bin"}));
    assert_eq!(add(&STT_MODEL, &mut doc, sent.clone()).unwrap(), 2);
    assert_eq!(doc["stt_model"][2], Value::Object(sent));
    for used in ["ears", "chat", "claude/sonnet"] {
        let mut doc = config();
        let sent = object(json!({"name": used, "role": "final", "source": "D:/e.bin"}));
        let error = add(&STT_MODEL, &mut doc, sent).unwrap_err();
        assert_eq!(status(&error), (409, "stt_model_exists"), "{used}");
        let object = error.object();
        assert_eq!(object["type"], "invalid_request_error");
        assert_eq!(object["errors"][0]["pointer"], "/name");
        assert_eq!(doc, config(), "nothing changed");
    }
}

#[test]
fn e1_13_put_and_patch_change_one_entry_and_others_are_not_found() {
    let mut doc = config();
    let sent = object(json!({"role": "final", "source": "D:/f.bin"}));
    assert_eq!(
        replace(&STT_MODEL, &mut doc, "ears-final", sent).unwrap(),
        1
    );
    assert_eq!(
        doc["stt_model"][1],
        json!({"role": "final", "source": "D:/f.bin", "name": "ears-final"})
    );
    let changes = json!({"sha256": "ab".repeat(32)});
    assert_eq!(patch(&STT_MODEL, &mut doc, "ears", &changes).unwrap(), 0);
    assert_eq!(doc["stt_model"][0]["sha256"], "ab".repeat(32));
    // Exact names only; another kind of model entry is not one.
    for name in ["EARS", "chat", "claude/sonnet"] {
        let sent = object(json!({"role": "final", "source": "D:/f.bin"}));
        let put = replace(&STT_MODEL, &mut config(), name, sent).unwrap_err();
        let patched = patch(&STT_MODEL, &mut config(), name, &json!({"role": "final"}));
        for error in [put, patched.unwrap_err()] {
            assert_eq!(status(&error), (404, "stt_model_not_found"), "{name}");
            assert_eq!(error.object()["type"], "invalid_request_error");
        }
    }
}

#[test]
fn e1_13_removing_an_entry_removes_it_from_every_profile() {
    let mut doc = config();
    assert_eq!(remove(&STT_MODEL, &mut doc, "ears").unwrap(), "ears");
    let also = STT_MODEL.also_removes.expect("profiles are cleaned");
    assert_eq!(also(&mut doc, "ears"), ["default", "quick"]);
    assert_eq!(
        doc["profile"],
        json!([
            {"name": "default", "models": ["chat", "ears-final"]},
            {"name": "quick", "models": []},
            {"name": "quiet", "models": ["chat"]}
        ])
    );
    assert_eq!(doc["stt_model"], json!([config()["stt_model"][1]]));
}

#[test]
fn e1_13_e1_6_reads_list_each_entry_with_how_it_differs_from_what_runs() {
    let running = config();
    let mut current = config();
    remove(&STT_MODEL, &mut current, "ears-final").unwrap();
    let sent = object(json!({"name": "ears-2", "role": "final", "source": "D:/e.bin"}));
    add(&STT_MODEL, &mut current, sent).unwrap();
    let seen: Vec<(Value, Option<Pending>)> = listing(&STT_MODEL, &current, &running, &[])
        .iter()
        .map(|item| (item.entry["name"].clone(), item.pending))
        .collect();
    assert_eq!(
        seen,
        [
            (json!("ears"), None),
            (json!("ears-2"), Some(Pending::Added)),
            (json!("ears-final"), Some(Pending::Removed))
        ]
    );
    let (item, runs) = one(&STT_MODEL, &current, &running, &[], "ears-final").unwrap();
    assert_eq!(item.pending, Some(Pending::Removed));
    assert_eq!(runs.unwrap()["name"], "ears-final");
    assert!(one(&STT_MODEL, &current, &running, &[], "chat").is_none());
}
