//! E-1.23: while `RUST_LOG` is set it decides the log level, so a staged
//! change to `[server] log_level` is refused as S-2.7 refuses `[hf]
//! cache_dir` while a variable decides it; the value on disk sent back is
//! accepted.

use super::Refusal;
use super::tests::BASE;
use super::tests::Home;
use super::tests::base;
use serde_json::json;
const RUST_LOG: [(&str, &str); 1] = [("RUST_LOG", "debug")];

#[test]
fn e1_23_a_log_level_change_while_rust_log_is_set_is_refused() {
    let home = Home::new("log-level-env", BASE);
    let mut config = base(1);
    config["server"]["log_level"] = json!("trace");
    match home.stage_with(&config, &RUST_LOG) {
        Err(Refusal::SetByEnvironment(refused)) => {
            assert_eq!(
                refused.message,
                "The log level is set by the environment variable RUST_LOG."
            );
            assert_eq!(refused.errors.len(), 1);
            assert_eq!(refused.errors[0].pointer, "/config/server/log_level");
            assert!(refused.errors[0].hint.is_some());
        }
        other => panic!("not refused: {other:?}"),
    }
    assert!(!home.next().exists());
    // Without the variable the same change is staged.
    home.stage(&config).unwrap();
    drop(home.scratch);
}

#[test]
fn e1_23_the_log_level_on_disk_sent_back_is_accepted_while_rust_log_is_set() {
    let written = format!("{BASE}\n");
    let written = written.replace("[server]\n", "[server]\nlog_level = \"warn\"\n");
    let home = Home::new("log-level-kept", &written);
    let mut config = base(2);
    config["server"]["log_level"] = json!("warn");
    home.stage_with(&config, &RUST_LOG).unwrap();
    // Removing it is a change too.
    config["server"]
        .as_object_mut()
        .unwrap()
        .remove("log_level");
    assert!(matches!(
        home.stage_with(&config, &RUST_LOG),
        Err(Refusal::SetByEnvironment(_))
    ));
    drop(home.scratch);
}

#[test]
fn e1_23_c12_5_a_change_while_rust_log_is_not_text_is_refused_too() {
    let home = Home::new("log-level-not-text", BASE);
    let mut config = base(1);
    config["server"]["log_level"] = json!("trace");
    let body = serde_json::to_vec(&json!({"config": config})).unwrap();
    // Read as text it is missing; read as it is, it is there.
    let var = |_: &str| None;
    let var_os = |name: &str| (name == "RUST_LOG").then(crate::llama::scratch::not_text);
    let place = super::Place {
        settings_file: &home.settings_file,
        store: &home.store,
        places: &home.places,
        var: &var,
        var_os: &var_os,
        deadline: None,
    };
    assert!(matches!(
        super::stage(&place, &body),
        Err(Refusal::SetByEnvironment(_))
    ));
    assert!(!home.next().exists());
    drop(home.scratch);
}

#[test]
fn e1_23_an_unknown_log_level_is_a_problem_of_s2_4() {
    let home = Home::new("log-level-bad", BASE);
    let mut config = base(1);
    config["server"]["log_level"] = json!("loud");
    match home.stage(&config) {
        Err(Refusal::Rejected(refused)) => assert!(
            refused
                .message
                .contains("server.log_level must be error, warn, info, debug, or trace"),
            "{}",
            refused.message
        ),
        other => panic!("not rejected: {other:?}"),
    }
    drop(home.scratch);
}
