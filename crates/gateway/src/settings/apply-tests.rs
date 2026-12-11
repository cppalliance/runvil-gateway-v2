use super::APPLYING;
use super::Applied;
use super::Flow;
use super::Point;
use super::Refusal;
use super::go;
use super::test_home::BASE;
use super::test_home::Home;
use super::test_home::TOKEN;
use super::test_home::base;
use crate::progress::Summary;
use crate::settings::live::Edits;
use crate::settings::store::HF_TOKEN;
use serde_json::json;
use std::fs;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
use tracing_subscriber::fmt::MakeWriter as _;
/// The message of a 422 refusal.
fn rejected(refused: Result<Applied, Refusal>) -> String {
    match refused {
        Err(Refusal::Rejected(refused)) => refused.message,
        other => panic!("not rejected: {other:?}"),
    }
}

/// The reason of a 500 `config_write_error`.
fn not_written(refused: Result<Applied, Refusal>) -> String {
    match refused {
        Err(Refusal::NotWritten(why)) => why,
        other => panic!("not a write error: {other:?}"),
    }
}

#[test]
fn s2_9_nothing_staged_answers_applied_false() {
    let home = Home::new("nothing", BASE);
    let before = home.files();
    assert_eq!(
        home.apply(),
        Ok(Applied {
            applied: false,
            reloaded: false,
            restart_required: false
        })
    );
    assert_eq!(home.files(), before);
    assert_eq!(home.progress.snapshot(), Summary::default());
    drop(home.scratch);
}

#[test]
fn s2_9_e1_22_an_apply_writes_the_staged_file_and_deletes_the_staged_files() {
    let home = Home::new("writes", BASE);
    home.stage(&base(2));
    let staged = fs::read_to_string(home.next()).unwrap();
    assert_eq!(
        home.apply(),
        Ok(Applied {
            applied: true,
            reloaded: false,
            restart_required: true
        })
    );
    // The owner's comments and layout stay; only the value changed.
    assert_eq!(home.text(), staged);
    assert_eq!(
        home.text(),
        BASE.replace("max_loaded_models = 1 #", "max_loaded_models = 2 #")
    );
    let after = home.files();
    assert_eq!(
        (after.next, after.next_store, after.previous),
        (None, None, false)
    );
    // Applied again, nothing is staged.
    assert!(!home.apply().unwrap().applied);
    drop(home.scratch);
}

#[test]
fn s2_13_s3_15_an_applied_key_is_saved_not_written_and_hidden_from_the_log() {
    let mut home = Home::new("key", BASE);
    let sink = crate::log::Sink::before_logging();
    assert!(sink.start(&home.places).is_empty());
    home.secrets = sink.secrets();
    let mut config = base(1);
    config["hf"] = json!({"token": TOKEN});
    home.stage(&config);
    let applied = home.apply().unwrap();
    assert!(applied.applied && applied.restart_required);
    assert_eq!(home.text(), BASE);
    assert_eq!(home.store.read().value(HF_TOKEN), Some(TOKEN));
    for path in [home.store.file().to_path_buf(), home.settings_file.clone()] {
        assert!(!fs::read_to_string(&path).unwrap().contains(TOKEN));
    }
    sink.make_writer()
        .write_all(format!("the token is {TOKEN}\n").as_bytes())
        .unwrap();
    drop(sink);
    let logged = fs::read_to_string(&home.places.log_file).unwrap();
    assert_eq!(logged, "the token is <redacted>\n");
    // Staged again left out, it is removed by the next apply.
    home.stage(&base(1));
    home.apply().unwrap();
    assert_eq!(home.store.read().value(HF_TOKEN), None);
    drop(home.scratch);
}

#[test]
fn s2_9_e1_3_a_settings_file_edited_since_staging_is_refused_until_staged_again() {
    let home = Home::new("hand", BASE);
    home.stage(&base(2));
    // Any hand edit since staging, even a comment, is the owner's own.
    let hand = format!("{BASE}# Added by hand.\n");
    fs::write(&home.settings_file, &hand).unwrap();
    let before = home.files();
    match home.apply() {
        Err(Refusal::Changed(message)) => assert_eq!(
            message,
            "gateway.toml was changed by hand after these changes were staged: stage them again or revert them."
        ),
        other => panic!("not refused: {other:?}"),
    }
    assert_eq!(home.files(), before);
    assert_eq!(home.progress.snapshot(), Summary::default());
    // Staged again, the edit is made from the file as it is now.
    home.stage(&base(2));
    assert!(home.apply().unwrap().applied);
    assert_eq!(
        home.text(),
        hand.replace("max_loaded_models = 1 #", "max_loaded_models = 2 #")
    );
    // A staged edit with no record is incomplete: revert and stage again.
    home.stage(&base(3));
    fs::remove_file(crate::settings::stage::files::base_file(
        &home.settings_file,
    ))
    .unwrap();
    assert_eq!(
        home.apply(),
        Err(Refusal::Pending(
            crate::settings::stage::files::INCOMPLETE.to_owned()
        ))
    );
    drop(home.scratch);
}

/// [`BASE`] with the Hugging Face token written by hand as a reference.
fn with_token_reference() -> String {
    format!("{BASE}\n[hf]\ntoken = \"${{APPLY_TEST_TOKEN}}\"\n")
}

#[test]
fn s2_9_an_edit_that_no_longer_passes_is_422_and_stays_staged() {
    // The reference is the owner's own, written by hand (decision 398).
    let home = Home::new("no-longer", &with_token_reference());
    let mut config = base(2);
    config["hf"] = json!({"token": "${APPLY_TEST_TOKEN}"});
    home.stage_with(&config, &[("APPLY_TEST_TOKEN", "hf_from_the_variable")]);
    let before = home.files();
    // At apply the variable is no longer set.
    let message = rejected(home.apply());
    assert!(message.contains("APPLY_TEST_TOKEN"), "{message}");
    assert_eq!(home.files(), before);
    drop(home.scratch);
}

#[test]
fn e1_5_an_apply_refusal_lists_its_problems_with_empty_pointers() {
    let home = Home::new("e1_5_apply", &with_token_reference());
    let mut config = base(2);
    config["hf"] = json!({"token": "${APPLY_TEST_TOKEN}"});
    home.stage_with(&config, &[("APPLY_TEST_TOKEN", "hf_from_the_variable")]);
    // The apply sends no body: every pointer is "" (decision 391).
    let Err(Refusal::Rejected(refused)) = home.apply() else {
        panic!("not rejected");
    };
    assert_eq!(refused.errors.len(), 1, "{refused:?}");
    assert_eq!(refused.errors[0].pointer, "");
    assert!(refused.errors[0].message.contains("APPLY_TEST_TOKEN"));
    assert!(refused.message.ends_with(&refused.errors[0].message));
    drop(home.scratch);
}

#[test]
fn s2_9_s2_33_a_file_over_1_mib_or_with_stars_as_a_key_is_never_written() {
    let home = Home::new("too-big", BASE);
    let padding = format!("# {}\n", "x".repeat(1024 * 1024));
    home.place_next(&format!("{BASE}{padding}"));
    let message = rejected(home.apply());
    assert!(message.contains("larger than 1 MiB"), "{message}");
    assert_eq!(home.text(), BASE);
    home.place_next(&format!("{BASE}\n[hf]\ntoken = \"***\"\n"));
    let message = rejected(home.apply());
    assert!(
        message.contains("hf.token: \"***\" stands for a key"),
        "{message}"
    );
    assert_eq!(home.text(), BASE);
    drop(home.scratch);
}

#[test]
fn s2_13_a_damaged_key_file_or_an_unreadable_store_refuses_the_keys() {
    let home = Home::new("damaged", BASE);
    let mut config = base(2);
    config["hf"] = json!({"token": TOKEN});
    home.stage(&config);
    let key_file = home.places.key_file();
    let key = fs::read(&key_file).unwrap();
    fs::write(&key_file, "not a key").unwrap();
    let before = home.files();
    let why = not_written(home.apply());
    assert!(
        why.ends_with("secret.key is damaged (it should hold 64 hex characters)"),
        "{why}"
    );
    assert_eq!(home.files(), before);
    fs::write(&key_file, key).unwrap();
    fs::write(home.store.file(), "not = [toml").unwrap();
    let why = not_written(home.apply());
    assert!(why.contains("it is kept as it is"), "{why}");
    assert_eq!(
        fs::read_to_string(home.store.file()).unwrap(),
        "not = [toml"
    );
    assert_eq!(home.text(), BASE);
    assert!(home.next().exists() && home.store.next_file().exists());
    drop(home.scratch);
}

#[test]
fn s2_9_an_unreadable_staged_file_is_pending_config_error_and_nothing_is_deleted() {
    let home = Home::new("unreadable-staged", BASE);
    let mut config = base(2);
    config["hf"] = json!({"token": TOKEN});
    home.stage(&config);
    fs::write(home.store.next_file(), "not = [toml").unwrap();
    let before = home.files();
    assert!(matches!(home.apply(), Err(Refusal::Pending(_))));
    assert_eq!(home.files(), before);
    // A staged settings file that is not UTF-8 text.
    home.stage(&config);
    fs::write(home.next(), [0xff, 0xfe, b'\n']).unwrap();
    let before = home.files();
    assert!(matches!(home.apply(), Err(Refusal::Pending(_))));
    assert_eq!(home.files(), before);
    drop(home.scratch);
}

#[test]
fn s2_9_a_previous_left_by_an_earlier_apply_is_dealt_with_before_writing() {
    let home = Home::new("left-previous", BASE);
    home.store.save(HF_TOKEN, "hf_old_saved_token").unwrap();
    let old = home.store.raw();
    let mut config = base(2);
    config["hf"] = json!({"token": TOKEN});
    home.stage(&config);
    // As a failed step b whose store could not be put back leaves it.
    let staged_store = fs::read_to_string(home.store.next_file()).unwrap();
    fs::write(
        home.store.previous_file(),
        fs::read(home.store.file()).unwrap(),
    )
    .unwrap();
    fs::write(home.store.file(), staged_store.split_once('\n').unwrap().1).unwrap();
    let fail = |at: Point| {
        if at == Point::Settings {
            Flow::Fail
        } else {
            Flow::Go
        }
    };
    assert!(matches!(
        home.apply_with(&fail),
        Err(Refusal::NotWritten(_))
    ));
    // The old keys are back, never lost.
    assert_eq!(home.store.raw(), old);
    assert_eq!(home.text(), BASE);
    assert!(home.next().exists() && home.store.next_file().exists());
    assert!(!home.store.previous_file().exists());
    // When it cannot be dealt with, the apply is refused and it is kept.
    fs::write(home.store.previous_file(), "kept").unwrap();
    fs::write(home.store.next_file(), "not = [toml").unwrap();
    let why = not_written(home.apply());
    assert!(why.contains(".previous"), "{why}");
    assert_eq!(
        fs::read_to_string(home.store.previous_file()).unwrap(),
        "kept"
    );
    drop(home.scratch);
}

#[test]
fn s2_9_writing_stops_a_few_seconds_before_the_request_gives_up() {
    let asked = Instant::now();
    let deadline = crate::settings::routes::write_deadline(asked);
    assert!(deadline + Duration::from_secs(3) <= asked + crate::settings::routes::APPLY_WAIT);
}

#[test]
fn s2_9_a_cancelled_or_late_apply_writes_nothing() {
    let home = Home::new("cancelled", BASE);
    home.stage(&base(2));
    let before = home.files();
    assert_eq!(home.apply_as(&go, &|| true, None), Err(Refusal::Cancelled));
    assert_eq!(home.files(), before);
    let past = Instant::now().checked_sub(Duration::from_millis(1));
    assert_eq!(home.apply_as(&go, &|| false, past), Err(Refusal::Late));
    assert_eq!(home.files(), before);
    drop(home.scratch);
}

#[test]
fn s10_23_c7_4_the_progress_says_applying_settings_while_it_runs() {
    let home = Home::new("progress", BASE);
    home.stage(&base(2));
    let seen = std::sync::Mutex::new(Vec::new());
    let watch = |_: Point| {
        seen.lock().unwrap().push(home.progress.snapshot());
        Flow::Go
    };
    home.apply_with(&watch).unwrap();
    let busy = Summary {
        busy: true,
        text: APPLYING.to_owned(),
    };
    let seen = seen.into_inner().unwrap();
    assert!(!seen.is_empty() && seen.iter().all(|summary| *summary == busy));
    assert_eq!(home.progress.snapshot(), Summary::default());
    // A load that started during the apply keeps its text after it.
    home.stage(&base(3));
    let load = Summary {
        busy: true,
        text: "Starting m".to_owned(),
    };
    let started = std::sync::Mutex::new(None);
    let start_load = |_: Point| {
        *started.lock().unwrap() = Some(home.progress.begin("Starting m"));
        Flow::Go
    };
    home.apply_with(&start_load).unwrap();
    assert_eq!(home.progress.snapshot(), load);
    drop(home.scratch);
}

#[tokio::test]
async fn s2_9_an_edit_staged_during_an_apply_becomes_the_next_edit() {
    let home = Arc::new(Home::new("during", BASE));
    home.stage(&base(2));
    let first = fs::read_to_string(home.next()).unwrap();
    let edits = Edits::default();
    let (reached, reached_here) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let applying = {
        let (edits, home) = (edits.clone(), Arc::clone(&home));
        tokio::spawn(async move {
            edits
                .run(Duration::from_secs(30), move || {
                    let hold = |at: Point| {
                        if at == Point::Settings {
                            reached.send(()).unwrap();
                            released.recv().unwrap();
                        }
                        Flow::Go
                    };
                    home.apply_with(&hold)
                })
                .await
        })
    };
    tokio::task::spawn_blocking(move || reached_here.recv().unwrap())
        .await
        .unwrap();
    let staging = {
        let (edits, home) = (edits.clone(), Arc::clone(&home));
        tokio::spawn(async move {
            edits
                .run(Duration::from_secs(30), move || home.stage(&base(3)))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!staging.is_finished(), "staging waits for the apply");
    release.send(()).unwrap();
    assert!(applying.await.unwrap().unwrap().unwrap().applied);
    staging.await.unwrap().unwrap();
    // The first edit is applied whole; the second is staged after it.
    assert_eq!(home.text(), first);
    let next = fs::read_to_string(home.next()).unwrap();
    assert!(next.contains("max_loaded_models = 3 #"), "{next}");
}

#[test]
fn e1_22_removed_entries_take_their_comments_and_new_ones_go_last() {
    let models = "\n# The first model.\n[[local_model]]\nname = \"a\"\nsource = \"C:/models/a.gguf\"\n\n# The second model.\n[[local_model]]\nname = \"b\"\nsource = \"C:/models/b.gguf\"\n";
    let home = Home::new("entries", &format!("{BASE}{models}"));
    let mut config = base(1);
    config["local"]["max_queue"] = json!(8);
    config["local_model"] = json!([
        {"name": "b", "source": "C:/models/b.gguf"},
        {"name": "c", "source": "C:/models/c.gguf"}
    ]);
    home.stage(&config);
    assert!(home.apply().unwrap().applied);
    let text = home.text();
    // The removed entry took its comment; the kept one keeps its own.
    assert!(
        !text.contains("The first model") && !text.contains("a.gguf"),
        "{text}"
    );
    assert!(
        text.contains("# The second model.\n[[local_model]]\nname = \"b\""),
        "{text}"
    );
    // A new key goes at the end of its section, a new entry after the
    // last of its kind.
    assert!(
        text.contains("max_loaded_models = 1 # one at a time\nmax_queue = 8\n"),
        "{text}"
    );
    assert!(
        text.find("name = \"b\"") < text.find("name = \"c\""),
        "{text}"
    );
    assert!(
        text.trim_end().ends_with("source = \"C:/models/c.gguf\""),
        "{text}"
    );
    drop(home.scratch);
}

#[test]
fn s2_9_s2_13_s16_1_connections_and_their_saved_keys_are_in_the_applied_settings() {
    let home = Home::new("online", BASE);
    let mut config = base(1);
    config["endpoint"] = json!([{"id": "openai", "base_url": "https://api.openai.com/v1",
                                 "api_key": "sk-applied-key-0001"}]);
    config["model"] = json!([{"name": "openai/m", "endpoints": ["openai"], "context": 4096}]);
    home.stage(&config);
    let settings = home.applied_settings().unwrap();
    let online = &settings.online;
    assert_eq!(
        online.endpoints[0].api_key.as_deref(),
        Some("sk-applied-key-0001")
    );
    assert_eq!(online.models[0].name, "openai/m");
    assert!(!home.text().contains("sk-applied-key-0001"));
    drop(home.scratch);
}

#[test]
fn s2_9_s2_13_s23_8_the_search_and_its_saved_key_are_in_the_applied_settings() {
    let home = Home::new("web-search", BASE);
    let mut config = base(1);
    config["tools"] = json!({"web_search": {"provider": "brave", "default_count": 7, "max_count": 7,
                                            "api_key": "BSA-applied-key-0001"}});
    home.stage(&config);
    let settings = home.applied_settings().unwrap();
    let search = settings.web_search.as_ref().unwrap();
    assert_eq!(search.max_count, 7);
    // Saved encrypted by the apply, and read again (S-2.13).
    assert_eq!(search.api_key.as_deref(), Some("BSA-applied-key-0001"));
    assert!(!home.text().contains("BSA-applied-key-0001"));
    drop(home.scratch);
}

#[test]
fn s2_9_a_changed_stt_or_speech_model_answers_restart_required() {
    let model = json!({"name": "ears", "role": "interim", "source": "https://h/ears.bin"});
    for (test, section, value) in [
        ("stt", "stt", json!({"window_seconds": 9})),
        ("stt-model", "stt_model", json!([model])),
    ] {
        let home = Home::new(test, BASE);
        let mut config = base(1);
        config[section] = value;
        home.stage(&config);
        let applied = home.apply().unwrap();
        assert!(applied.applied && applied.restart_required, "{section}");
        drop(home.scratch);
    }
}
