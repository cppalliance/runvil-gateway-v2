//! The model list's `context` and `thinking` from the entry or from the
//! model server (S-6.21, S-6.14, S-11.4), from outside. Split from
//! `models.rs`.

use gateway_fakes::llama::{self, Control};

use super::tests::{finish, launch, runs, setup, wait_for_list};

#[test]
fn s6_21_s6_14_s11_4_thinking_and_context_come_from_the_entry_or_the_model_server() {
    let control = Control {
        starts: vec![
            llama::Start {
                chat_template: llama::PLAIN_TEMPLATE.to_owned(),
                context: 8192,
                ..llama::Start::default()
            },
            llama::Start::default(),
        ],
        ..Control::default()
    };
    let setup = setup(
        "thinking_and_context",
        &control,
        &[
            ("plain", ""),
            ("told", "context = 2048\nthinking = \"always\"\n"),
        ],
        "",
    );
    let (gateway, found) = launch(&setup);
    let list = wait_for_list(&found, &["plain", "told"]);
    assert_eq!(list["data"][0]["context"], 8192);
    assert_eq!(list["data"][0]["thinking"], "never");
    assert_eq!(list["data"][1]["context"], 2048);
    assert_eq!(list["data"][1]["thinking"], "always");
    let runs = runs(&setup);
    assert!(!runs[0].args.argv.contains(&"-c".to_owned()));
    assert!(
        runs[1]
            .args
            .argv
            .windows(2)
            .any(|pair| pair == ["-c", "2048"])
    );
    finish(setup, gateway);
}
