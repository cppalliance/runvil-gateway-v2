//! The races and limits of idle unload's saving (S-10.18, S-10.20, R-7),
//! beside `idle-tests.rs`'s basics.

use super::super::fake_slots::Fake;
use super::super::fake_slots::Reply;
use super::super::fake_slots::lists;
use super::super::saves::Fingerprint;
use super::tests::files;
use super::tests::loads_of;
use super::tests::on;
use super::tests::ready;
use super::tests::ready_as;
use super::tests::state;
use crate::llama::loads::Loads;
use crate::llama::models::Launched;
use crate::llama::models::Models;
use crate::llama::models::Starter;
use crate::llama::models::State;
use crate::llama::scratch::Scratch;
use crate::settings::Loading;
use crate::settings::LocalModel;
use std::fs;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
/// A model server stand-in that an unload has to stop.
fn ping_server(name: &str) -> Arc<crate::llama::server::Server> {
    let child = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    Arc::new(crate::llama::server::Server::for_tests(name, child))
}

/// Waits for `name` to be seen `unloaded`, notes whether a save was kept
/// at that moment, then runs `then`. On the test's own thread, it runs
/// whenever the unload waits for the model server to stop.
fn when_unloaded(
    loads: &Arc<Loads>,
    models: &Models,
    name: &'static str,
    then: impl FnOnce(&Loads) + 'static,
) -> tokio::task::JoinHandle<bool> {
    let (loads, models) = (Arc::clone(loads), models.clone());
    let mut changes = models.changes();
    tokio::task::spawn_local(async move {
        loop {
            changes.borrow_and_update();
            if state(&models, name) == Some(State::Unloaded) {
                let kept = loads.kept_save();
                then(&loads);
                return kept;
            }
            changes.changed().await.unwrap();
        }
    })
}

#[tokio::test]
async fn r7_s10_18_a_slow_disk_read_skips_the_save_and_never_holds_up_the_next_model() {
    let scratch = Scratch::new("idle-slow-disk");
    let (loads, models) = loads_of(&scratch, &["a", "b"]);
    loads.set_loading(on());
    let slots = scratch.join("slots");
    let fake = lists(slots.clone(), (200, r#"[{"id":0}]"#), |_| {
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    ready(&models, &scratch, "a", (fake.port, Starter::Request));
    ready(&models, &scratch, "b", (fake.port, Starter::Request));
    // Reading what the save needs of the disk never returns for `a`.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let tried = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let noted = Arc::clone(&tried);
    let slow: super::Prepare = Arc::new(move |name, facts| {
        if name == "a" {
            noted.store(true, std::sync::atomic::Ordering::SeqCst);
            held.lock().unwrap().recv().ok();
        }
        super::prepare(name, facts)
    });
    let unloaded = loads
        .idle_check_with(&slow, Duration::from_millis(200))
        .await;
    assert!(
        tried.load(std::sync::atomic::Ordering::SeqCst),
        "a was read"
    );
    assert_eq!(unloaded, ["a", "b"], "a is unloaded without a save");
    assert_eq!(files(&slots).len(), 1, "only b's conversations were saved");
    assert!(loads.kept_save());
    drop(release);
}

#[test]
fn s10_20_the_save_is_kept_before_the_model_is_seen_unloaded_and_a_later_apply_deletes_it() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        let scratch = Scratch::new("idle-keep-order");
        let (loads, models) = loads_of(&scratch, &["a"]);
        loads.set_loading(on());
        let fake = lists(scratch.join("slots"), (200, r#"[{"id":0}]"#), |_| {
            Reply::Answer(200, r#"{"n_saved":3}"#)
        });
        let server = ping_server("a");
        ready_as(
            &models,
            &scratch,
            "a",
            (fake.port, Starter::Request),
            Some(&server),
        );
        // The moment it is seen unloaded, keeping is turned off by an apply
        // (the server is still being stopped).
        let seen = when_unloaded(&loads, &models, "a", |loads| {
            loads.set_loading(Loading {
                idle_unload_save_slots: false,
                ..on()
            });
        });
        assert_eq!(loads.idle_check().await, ["a"]);
        assert!(
            seen.await.unwrap(),
            "a reload right after the unload finds the save"
        );
        assert!(!loads.kept_save(), "the apply deleted it");
        assert!(files(&scratch.join("slots")).is_empty());
    });
}

#[tokio::test]
async fn s10_20_a_delete_during_the_save_wins_over_the_save() {
    let scratch = Scratch::new("idle-delete-wins");
    let (loads, models) = loads_of(&scratch, &["a"]);
    loads.set_loading(on());
    let slots = scratch.join("slots");
    let (changing, folder) = (Arc::clone(&loads), slots.clone());
    let fake = Fake::new(move |seen| {
        if seen.method == "GET" {
            return Reply::Answer(200, r#"[{"id":0}]"#);
        }
        super::super::fake_slots::write_named(&folder, seen, 10);
        // An unload route call (or a load) while the save is being made.
        changing.loader.saves.delete();
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    ready(&models, &scratch, "a", (fake.port, Starter::Request));
    assert_eq!(
        loads.idle_check().await,
        ["a"],
        "still unloaded for idleness"
    );
    assert!(!loads.kept_save(), "the delete wins");
    assert!(files(&slots).is_empty());
}

#[tokio::test]
async fn s10_19_s11_18_a_model_with_a_chat_template_file_is_restored_at_its_next_load() {
    use crate::llama::options::Inputs;

    use crate::settings::Written;
    let scratch = Scratch::new("idle-template-restore");
    let (loads, models) = loads_of(&scratch, &["a"]);
    loads.set_loading(on());
    let (slots, templates) = (scratch.join("slots"), scratch.join("templates"));
    fs::create_dir_all(&templates).unwrap();
    let model = LocalModel {
        name: "a".to_owned(),
        chat_template: Some(Written::Text("{{ messages }}".to_owned())),
        ..LocalModel::default()
    };
    let inputs = Inputs {
        slots: Some(slots.clone()),
        templates,
        ..Inputs::default()
    };
    let options = inputs.options(&model.args_spec());
    assert!(
        gateway_llama::test_support::has_template_override(&options),
        "a chat template file is used"
    );
    // Two starts of the model give its model server the same template path.
    let (first, _file) = gateway_llama::test_support::put_template_for_test("a", &options);
    let (second, _other) = gateway_llama::test_support::put_template_for_test(
        "a",
        &inputs.options(&model.args_spec()),
    );
    assert_eq!(first, second);
    assert!(first.iter().any(|arg| arg == "--chat-template-file"));
    let fake = lists(slots.clone(), (200, r#"[{"id":0}]"#), |_| {
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    ready(&models, &scratch, "a", (fake.port, Starter::Request));
    let file = scratch.join("a.gguf");
    let program = scratch.join("llama-server");
    models.launched_as(
        "a",
        Launched::new(&model, inputs.clone(), options, (&file, &program)),
    );
    models.age("a", Duration::from_secs(100));
    assert_eq!(loads.idle_check().await, ["a"]);
    assert!(loads.kept_save());
    // The next load works its options out afresh and finds the save.
    let again = inputs.options(&model.args_spec());
    let now = Fingerprint::of("a", &file, &program, again.args());
    let server = Fake::new(|_| Reply::Answer(200, "{}"));
    loads
        .loader
        .saves
        .restore(&now, (server.port, "k"), Duration::from_secs(5), false)
        .await;
    assert_eq!(server.paths(), ["/slots/0?action=restore"]);
    assert!(files(&slots).is_empty());
}

#[tokio::test]
async fn s10_14_s10_18_the_helper_is_unloaded_for_idleness_like_any_model_and_saves_as_one_does() {
    let scratch = Scratch::new("idle-helper");
    let (loads, models) = loads_of(&scratch, &["a", "emb"]);
    loads.set_loading(Loading {
        idle_unload_requested_only: true,
        ..on()
    });
    let slots = scratch.join("slots");
    let fake = lists(slots.clone(), (200, r#"[{"id":0}]"#), |_| {
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    ready(&models, &scratch, "emb", (fake.port, Starter::Request));
    models.mark_helper("emb", -1);
    ready(&models, &scratch, "a", (fake.port, Starter::Route));
    // The helper's own load was begun by a request, so S-10.16 does not
    // spare it; the model the owner loaded is spared.
    assert_eq!(loads.idle_check().await, ["emb"]);
    assert_eq!(state(&models, "emb"), Some(State::Unloaded));
    assert_eq!(state(&models, "a"), Some(State::Ready));
    // S-10.18 applies to it as to every model: its conversations were
    // asked for at `GET /slots` and saved.
    assert!(loads.kept_save());
    assert_eq!(files(&slots).len(), 1);
}
