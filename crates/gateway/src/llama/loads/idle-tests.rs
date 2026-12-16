use super::super::fake_slots::Fake;
use super::super::fake_slots::Reply;
use super::super::fake_slots::lists;
use super::super::saves::Fingerprint;
use super::super::saves::Kept;
use super::super::saves::Slot;
use super::idle_time;
use super::starter;
use super::wait_for;
use crate::library::Library;
use crate::llama::loads::Loads;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Launched;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Starter;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::options::Inputs;
use crate::llama::options::LoadOptions;
use crate::llama::scratch::Scratch;
use crate::llama::template_check::Thinking;
use crate::settings::Loading;
use crate::settings::LocalModel;
use gateway_library::test_support::GgufBuilder as Builder;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tracing::subscriber::DefaultGuard;
/// What the log got on this thread while the guard lives.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logging() -> (Logs, DefaultGuard) {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    (logs, tracing::subscriber::set_default(subscriber))
}

fn text(logs: &Logs) -> String {
    String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned()
}

/// Idle unload on after 60 seconds, saving conversations.
pub(super) fn on() -> Loading {
    Loading {
        load_on_request: true,
        idle_unload_seconds: 60,
        ..Loading::default()
    }
}

/// A scratch folder, loads over the models `names` (each a
/// `[[local_model]]` with a GGUF file) and their states.
pub(super) fn loads_of(scratch: &Scratch, names: &[&str]) -> (Arc<Loads>, Models) {
    let models = Models::new(names.iter().map(|name| (*name).to_owned()), 0);
    let entries = names
        .iter()
        .map(|name| {
            let file = scratch.join(format!("{name}.gguf"));
            fs::write(&file, b"GGUF").unwrap();
            LocalModel {
                name: (*name).to_owned(),
                source: file.display().to_string(),
                ..LocalModel::default()
            }
        })
        .collect();
    let library = Arc::new(Library::new(scratch.join("models"), entries, models.clone()).unwrap());
    (Arc::new(Loads::for_tests(models.clone(), library)), models)
}

/// `name` ready, idle for 100 seconds, begun by `starter`, its model
/// server on `port`, started with a save folder `slots` and a file whose
/// header gives a small estimate.
pub(super) fn ready(
    models: &Models,
    scratch: &Scratch,
    name: &str,
    (port, starter): (u16, Starter),
) {
    ready_as(models, scratch, name, (port, starter), None);
}

/// [`ready`] with a model server of its own, which an unload has to stop.
pub(super) fn ready_as(
    models: &Models,
    scratch: &Scratch,
    name: &str,
    (port, starter): (u16, Starter),
    server: Option<&Arc<crate::llama::server::Server>>,
) {
    assert_eq!(
        models.begin_for(name, State::Loading, None, starter),
        Some(true)
    );
    if let Some(server) = server {
        models.started(name, server);
    }
    assert!(models.ready(
        name,
        Listing {
            context: Some(4096),
            thinking: Thinking::Never,
            own_limit: None,
            fields: Fields::default(),
            file: FileFacts::default(),
        },
        Upstream {
            port,
            key: "k".to_owned(),
            template: None,
            words: crate::llama::words::Cell::default(),
        },
    ));
    let file = scratch.join(format!("{name}.gguf"));
    let header = Builder::new()
        .string("general.architecture", "llama")
        .u32("llama.block_count", 2)
        .u32("llama.embedding_length", 64)
        .u32("llama.attention.head_count", 4)
        .u32("llama.attention.head_count_kv", 2)
        .bytes();
    fs::write(&file, header).unwrap();
    let slots = scratch.join("slots");
    fs::create_dir_all(&slots).unwrap();
    let model = LocalModel::default();
    let inputs = Inputs {
        slots: Some(slots),
        ..Inputs::default()
    };
    let options = inputs.options(&model.args_spec());
    models.launched_as(
        name,
        Launched::new(
            &model,
            inputs,
            options,
            (&file, &scratch.join("llama-server")),
        ),
    );
    models.age(name, Duration::from_secs(100));
}

pub(super) fn files(folder: &Path) -> Vec<String> {
    let Ok(found) = fs::read_dir(folder) else {
        return Vec::new();
    };
    found
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

pub(super) fn state(models: &Models, name: &str) -> Option<State> {
    models.state(name).map(|(state, _)| state)
}

#[test]
fn s10_15_the_idle_time_that_applies_is_0_unless_requests_load_models_and_nothing_is_pinned() {
    assert_eq!(idle_time(&on(), false), 60);
    assert_eq!(idle_time(&on(), true), 0, "pin_in_memory");
    let off = Loading {
        load_on_request: false,
        ..on()
    };
    assert_eq!(idle_time(&off, false), 0, "load_on_request off");
    assert_eq!(idle_time(&Loading::default(), false), 0, "the defaults");
}

#[test]
fn s10_14_the_check_comes_every_15_seconds_every_half_idle_time_if_shorter_every_second_when_off() {
    assert_eq!(wait_for(0), Duration::from_secs(1));
    assert_eq!(wait_for(60), Duration::from_secs(15));
    assert_eq!(wait_for(3600), Duration::from_secs(15));
    assert_eq!(wait_for(20), Duration::from_secs(10));
    assert_eq!(wait_for(1), Duration::from_millis(500));
}

#[tokio::test]
async fn s10_14_an_idle_model_is_unloaded_and_the_log_says_so() {
    let scratch = Scratch::new("idle-unload");
    let (loads, models) = loads_of(&scratch, &["a", "b"]);
    loads.set_loading(Loading {
        idle_unload_save_slots: false,
        ..on()
    });
    ready(&models, &scratch, "a", (1, Starter::Request));
    ready(&models, &scratch, "b", (1, Starter::Request));
    models.age("b", Duration::ZERO);
    let (logs, _guard) = logging();
    assert_eq!(loads.idle_check().await, ["a"]);
    assert_eq!(state(&models, "a"), Some(State::Unloaded));
    assert_eq!(state(&models, "b"), Some(State::Ready), "used a moment ago");
    let log = text(&logs);
    assert!(log.contains("\"a\""), "{log}");
    assert!(log.contains("unloaded after 100 s idle"), "{log}");
}

#[tokio::test]
async fn s10_15_s10_17_nothing_is_unloaded_for_idleness_while_the_idle_time_that_applies_is_0() {
    let scratch = Scratch::new("idle-off");
    let (loads, models) = loads_of(&scratch, &["a"]);
    ready(&models, &scratch, "a", (1, Starter::Request));
    for loading in [
        Loading::default(),
        Loading {
            load_on_request: false,
            ..on()
        },
        Loading {
            idle_unload_seconds: 0,
            ..on()
        },
    ] {
        loads.set_loading(loading);
        assert!(loads.idle_check().await.is_empty(), "{loading:?}");
    }
    // Pinned: the idle time that applies is 0 whatever the key says.
    loads.set_loading(on());
    *loads.loader.hold.lock().unwrap() = crate::settings::Hold {
        pin_in_memory: true,
        ..crate::settings::Hold::default()
    };
    assert!(loads.idle_check().await.is_empty());
    assert_eq!(state(&models, "a"), Some(State::Ready));
}

#[tokio::test]
async fn s10_16_requested_only_spares_the_models_the_owner_loaded() {
    let scratch = Scratch::new("idle-requested-only");
    let (loads, models) = loads_of(&scratch, &["owner", "asked", "started"]);
    loads.set_loading(Loading {
        idle_unload_requested_only: true,
        idle_unload_save_slots: false,
        ..on()
    });
    ready(&models, &scratch, "owner", (1, Starter::Route));
    ready(&models, &scratch, "asked", (1, Starter::Request));
    ready(&models, &scratch, "started", (1, Starter::StartUp));
    assert_eq!(loads.idle_check().await, ["asked"]);
    assert_eq!(state(&models, "owner"), Some(State::Ready));
    assert_eq!(state(&models, "started"), Some(State::Ready));
}

#[tokio::test]
async fn s10_14_a_model_answering_a_request_is_not_unloaded() {
    let scratch = Scratch::new("idle-busy");
    let (loads, models) = loads_of(&scratch, &["a"]);
    loads.set_loading(Loading {
        idle_unload_save_slots: false,
        ..on()
    });
    ready(&models, &scratch, "a", (1, Starter::Request));
    let answering = models.request("a");
    models.age("a", Duration::from_secs(100));
    assert!(loads.idle_check().await.is_empty());
    drop(answering);
    models.age("a", Duration::from_secs(100));
    assert_eq!(loads.idle_check().await, ["a"]);
}

#[tokio::test]
async fn s10_18_a_model_is_saved_then_unloaded_and_the_save_is_kept() {
    let scratch = Scratch::new("idle-saves");
    let (loads, models) = loads_of(&scratch, &["a"]);
    loads.set_loading(on());
    let slots = scratch.join("slots");
    let fake = lists(slots.clone(), (200, r#"[{"id":0},{"id":1}]"#), |_| {
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    ready(&models, &scratch, "a", (fake.port, Starter::Request));
    assert_eq!(loads.idle_check().await, ["a"]);
    assert_eq!(state(&models, "a"), Some(State::Unloaded));
    assert_eq!(files(&slots).len(), 2, "kept for the next load");
    assert!(loads.kept_save());
    assert_eq!(
        fake.paths(),
        ["/slots", "/slots/0?action=save", "/slots/1?action=save"]
    );
}

#[tokio::test]
async fn s10_18_nothing_is_saved_when_saving_is_off_or_the_rules_say_no() {
    // Off in the settings.
    let scratch = Scratch::new("idle-no-save");
    let (loads, models) = loads_of(&scratch, &["a"]);
    let fake = lists(scratch.join("slots"), (200, "[]"), |_| {
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    loads.set_loading(Loading {
        idle_unload_save_slots: false,
        ..on()
    });
    ready(&models, &scratch, "a", (fake.port, Starter::Request));
    assert_eq!(loads.idle_check().await, ["a"]);
    assert!(fake.seen().is_empty());
    assert!(!loads.kept_save());
    // A model server started without a save folder.
    let (loads, models) = loads_of(&scratch, &["b"]);
    loads.set_loading(on());
    ready(&models, &scratch, "b", (fake.port, Starter::Request));
    let model = LocalModel::default();
    let file = scratch.join("b.gguf");
    models.launched_as(
        "b",
        Launched::new(
            &model,
            Inputs::default(),
            LoadOptions::default(),
            (&file, &scratch.join("llama-server")),
        ),
    );
    assert_eq!(loads.idle_check().await, ["b"], "unloaded as usual");
    assert!(fake.seen().is_empty());
    assert!(!loads.kept_save());
}

#[tokio::test]
async fn s10_18_a_request_arriving_during_the_save_stops_it_and_deletes_it() {
    let scratch = Scratch::new("idle-used-meanwhile");
    let (loads, models) = loads_of(&scratch, &["a"]);
    loads.set_loading(on());
    let slots = scratch.join("slots");
    let held = Arc::new(Mutex::new(None));
    let (during, took) = (models.clone(), Arc::clone(&held));
    let folder = slots.clone();
    let fake = Fake::new(move |seen| {
        if seen.method == "GET" {
            return Reply::Answer(200, r#"[{"id":0},{"id":1}]"#);
        }
        super::super::fake_slots::write_named(&folder, seen, 10);
        // A request arrives while the first slot is being saved.
        *took.lock().unwrap() = Some(during.request("a"));
        Reply::Answer(200, r#"{"n_saved":3}"#)
    });
    ready(&models, &scratch, "a", (fake.port, Starter::Request));
    assert!(loads.idle_check().await.is_empty());
    assert_eq!(state(&models, "a"), Some(State::Ready), "it stays loaded");
    assert!(files(&slots).is_empty(), "the save is deleted");
    assert!(!loads.kept_save());
    assert_eq!(fake.paths().len(), 2, "the second slot was not saved");
    drop(held);
}

#[tokio::test]
async fn s10_18_a_model_that_stops_applying_meanwhile_stays_and_loses_the_save() {
    for (change, unloaded, starter) in [
        // Saving turned off meanwhile: unloaded, the save deleted.
        (
            Loading {
                idle_unload_save_slots: false,
                ..on()
            },
            true,
            Starter::Request,
        ),
        // Idle unload no longer applies: stays, the save deleted.
        (Loading::default(), false, Starter::Request),
        // The owner's models are spared now: stays, the save deleted.
        (
            Loading {
                idle_unload_requested_only: true,
                ..on()
            },
            false,
            Starter::Route,
        ),
    ] {
        let scratch = Scratch::new("idle-changed-meanwhile");
        let (loads, models) = loads_of(&scratch, &["a"]);
        loads.set_loading(on());
        let slots = scratch.join("slots");
        let (changing, folder) = (Arc::clone(&loads), slots.clone());
        let fake = Fake::new(move |seen| {
            if seen.method == "GET" {
                return Reply::Answer(200, r#"[{"id":0}]"#);
            }
            super::super::fake_slots::write_named(&folder, seen, 10);
            changing.set_loading(change);
            Reply::Answer(200, r#"{"n_saved":3}"#)
        });
        ready(&models, &scratch, "a", (fake.port, starter));
        let done = loads.idle_check().await;
        assert_eq!(done.len(), usize::from(unloaded), "{change:?}");
        assert_eq!(
            state(&models, "a"),
            Some(if unloaded {
                State::Unloaded
            } else {
                State::Ready
            })
        );
        assert!(files(&slots).is_empty(), "the save is deleted");
        assert!(!loads.kept_save());
    }
}

/// A kept save of `name` in `folder`.
fn keep(loads: &Loads, folder: &Path, scratch: &Scratch) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let file = folder.join("resume-00000000-slot0.bin");
    fs::write(&file, b"x").unwrap();
    let stamp = Fingerprint::of("a", &scratch.join("a.gguf"), &scratch.join("p"), &[]);
    loads.keep_save(Kept {
        fingerprint: stamp,
        folder: folder.to_path_buf(),
        slots: vec![Slot {
            id: 0,
            file: "resume-00000000-slot0.bin".to_owned(),
        }],
    });
    file
}

#[tokio::test]
async fn s10_20_every_unload_through_the_unload_routes_deletes_the_kept_save() {
    let scratch = Scratch::new("idle-unload-route");
    let (loads, _models) = loads_of(&scratch, &["a", "b"]);
    let file = keep(&loads, &scratch.join("slots"), &scratch);
    // A model the save does not belong to, and not even running.
    loads.unload("b", false).await.unwrap();
    assert!(!file.exists());
    assert!(!loads.kept_save());
    // A name that is not found unloads nothing and deletes nothing.
    let file = keep(&loads, &scratch.join("slots"), &scratch);
    assert!(loads.unload("missing", false).await.is_err());
    assert!(file.exists());
}

#[test]
fn s10_20_an_apply_deletes_the_kept_save_when_keeping_or_idle_unload_is_off_afterwards() {
    let scratch = Scratch::new("idle-apply");
    let (loads, _models) = loads_of(&scratch, &["a"]);
    loads.set_loading(on());
    let folder = scratch.join("slots");
    let file = keep(&loads, &folder, &scratch);
    // Another key changes, and the three stay: kept.
    loads.set_loading(Loading {
        max_loaded_models: 3,
        ..on()
    });
    assert!(file.exists());
    // One of the three changes but all are still on: kept.
    loads.set_loading(Loading {
        idle_unload_seconds: 120,
        ..on()
    });
    assert!(file.exists());
    for off in [
        Loading {
            idle_unload_save_slots: false,
            ..on()
        },
        Loading {
            idle_unload_seconds: 0,
            ..on()
        },
        Loading {
            load_on_request: false,
            ..on()
        },
    ] {
        loads.set_loading(on());
        let file = keep(&loads, &folder, &scratch);
        loads.set_loading(off);
        assert!(!file.exists(), "{off:?}");
        assert!(!loads.kept_save());
    }
    // Off already, and an apply that changes none of the three: nothing to
    // delete, and a save kept (impossible while off) is not touched.
    let file = keep(&loads, &folder, &scratch);
    loads.set_loading(Loading {
        max_loaded_models: 2,
        load_on_request: false,
        ..on()
    });
    assert!(file.exists());
}

#[test]
fn s19_38_clearing_the_working_files_drops_the_kept_save() {
    let scratch = Scratch::new("idle-clear");
    let (loads, _models) = loads_of(&scratch, &["a"]);
    let file = keep(&loads, &scratch.join("slots"), &scratch);
    loads.drop_kept_save();
    assert!(!file.exists());
    assert!(!loads.kept_save());
}

#[test]
fn s10_16_a_load_route_call_has_a_number_and_a_requests_load_has_none() {
    assert_eq!(starter(Some(3)), Starter::Route);
    assert_eq!(starter(None), Starter::Request);
}
