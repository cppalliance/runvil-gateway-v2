//! The questions and their message boxes (16.31): the buttons each offers,
//! the answers `--yes` gives, "Retry" while the Gateway or Workshop runs,
//! and the plain words for a failed undo or a drive without file links.
//! Tests never open a window: they answer with stand-ins.

use std::fs;
#[cfg(windows)]
use std::io;

use swap_installer::Outcome;
use swap_installer::ask::{self, Answer, Buttons, Topic};
use swap_installer::find::{BACKUP, GATEWAY, WORKSHOP};
use swap_installer::swap::{self, Failure};

use crate::running::StandIn;
use crate::support::{Stage, WORKSHOPS, ours, workshop_install};

const TOPICS: [Topic; 7] = [
    Topic::PutIn,
    Topic::SwitchBack,
    Topic::UpdateOrSwitchBack,
    Topic::PutInOrPutBack,
    Topic::StillRunning,
    Topic::NoBackup,
    Topic::CopyRunvil,
];

#[test]
fn each_question_offers_its_buttons() {
    assert_eq!(Topic::PutIn.buttons(), Buttons::YesNo);
    assert_eq!(Topic::SwitchBack.buttons(), Buttons::YesNo);
    assert_eq!(Topic::NoBackup.buttons(), Buttons::YesNo);
    assert_eq!(Topic::UpdateOrSwitchBack.buttons(), Buttons::YesNoCancel);
    assert_eq!(Topic::PutInOrPutBack.buttons(), Buttons::YesNoCancel);
    assert_eq!(Topic::CopyRunvil.buttons(), Buttons::YesNoCancel);
    assert_eq!(Topic::StillRunning.buttons(), Buttons::RetryCancel);
    assert_eq!(Buttons::YesNo.declined(), Answer::No);
    assert_eq!(Buttons::YesNoCancel.declined(), Answer::Cancel);
    assert_eq!(Buttons::RetryCancel.declined(), Answer::Cancel);
    assert!(!Buttons::YesNo.offers(Answer::Retry));
    assert!(!Buttons::RetryCancel.offers(Answer::Yes));
}

#[test]
fn yes_puts_the_new_gateway_in_and_never_switches_back_or_waits() {
    for topic in TOPICS {
        let answer = ask::put_in_answer(topic);
        assert!(topic.buttons().offers(answer), "{topic:?}");
        let expected = match topic {
            // The copy of .runvil needs its own yes.
            Topic::SwitchBack | Topic::CopyRunvil => Answer::No,
            Topic::StillRunning => Answer::Cancel,
            _ => Answer::Yes,
        };
        assert_eq!(answer, expected, "{topic:?}");
    }
}

#[test]
fn the_stand_in_answers_are_read_as_words() {
    assert_eq!(ask::parse_answer("yes"), Some(Answer::Yes));
    assert_eq!(ask::parse_answer(" No "), Some(Answer::No));
    assert_eq!(ask::parse_answer("cancel"), Some(Answer::Cancel));
    assert_eq!(ask::parse_answer("retry"), Some(Answer::Retry));
    assert_eq!(ask::parse_answer("maybe"), None);
}

#[cfg(windows)]
#[test]
fn the_boxes_show_the_buttons_asked_for_and_read_the_one_clicked() {
    use swap_installer::window::{self, Icon};
    // MB_YESNO 4, MB_YESNOCANCEL 3, MB_RETRYCANCEL 5, MB_OK 0; the icons
    // 0x20, 0x30 and 0x40; MB_SETFOREGROUND 0x10000. The default button,
    // the one Enter presses, is the one that changes nothing: No or Cancel,
    // the second (MB_DEFBUTTON2 0x100), or Cancel of three, the third
    // (MB_DEFBUTTON3 0x200).
    assert_eq!(
        window::style(Some(Buttons::YesNo), Icon::Question),
        0x4 | 0x20 | 0x100 | 0x1_0000
    );
    assert_eq!(
        window::style(Some(Buttons::YesNoCancel), Icon::Question),
        0x3 | 0x20 | 0x200 | 0x1_0000
    );
    assert_eq!(
        window::style(Some(Buttons::RetryCancel), Icon::Warning),
        0x5 | 0x30 | 0x100 | 0x1_0000
    );
    assert_eq!(window::style(None, Icon::Information), 0x40 | 0x1_0000);
    // IDYES 6, IDNO 7, IDRETRY 4, IDCANCEL 2; a box that failed gives 0.
    assert_eq!(window::answer(6), Answer::Yes);
    assert_eq!(window::answer(7), Answer::No);
    assert_eq!(window::answer(4), Answer::Retry);
    assert_eq!(window::answer(2), Answer::Cancel);
    assert_eq!(window::answer(0), Answer::Cancel);
}

#[test]
fn an_answer_the_box_does_not_offer_changes_nothing() {
    let stage = Stage::new("unoffered_answer");
    workshop_install(&stage);
    let before = stage.snapshot();
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::Retry]);
    assert!(
        matches!(outcome, Outcome::NotConfirmed { .. }),
        "{outcome:?}"
    );
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn retry_after_quitting_goes_on() {
    let stage = Stage::new("retry_goes_on");
    stage.put(GATEWAY, WORKSHOPS);
    let mut running = Some(StandIn::start(&stage.file(WORKSHOP)));
    let installer = stage.installer(&ours("build 1"));
    let mut asked = Vec::new();
    let outcome = swap_installer::run(&installer, &stage.environment(), &mut |question| {
        asked.push(question.clone());
        match question.topic {
            Topic::StillRunning => {
                // The person quits Workshop, then clicks Retry; a stopped
                // program can hold its file for a moment, so Retry again.
                drop(running.take());
                if asked.len() < 50 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    Answer::Retry
                } else {
                    Answer::Cancel
                }
            }
            _ => Answer::Yes,
        }
    });
    assert!(matches!(outcome, Outcome::Done { .. }), "{outcome:?}");
    assert_eq!(asked[0].topic, Topic::PutIn);
    assert_eq!(asked[1].topic, Topic::StillRunning);
    assert!(asked[1].text.contains("choose Quit"), "{asked:?}");
    assert!(asked[1].text.contains("click Retry"), "{asked:?}");
    assert!(!asked[1].text.contains("Task Manager"));
    assert_eq!(stage.read(GATEWAY), ours("build 1"));
    assert_eq!(stage.read(BACKUP), WORKSHOPS);
}

#[test]
fn cancel_while_it_runs_changes_nothing_and_says_to_run_again() {
    let stage = Stage::new("cancel_running");
    stage.put(GATEWAY, WORKSHOPS);
    let running = StandIn::start(&stage.file(WORKSHOP));
    let before = stage.snapshot();
    let (outcome, asked) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Cancel]);
    assert_eq!(outcome, Outcome::StillRunning);
    assert_eq!(asked.len(), 2);
    assert!(
        outcome.message().contains("run this file again"),
        "{}",
        outcome.message()
    );
    assert!(outcome.message().contains("nothing was changed"));
    assert_eq!(stage.snapshot(), before);
    drop(running);
}

#[test]
fn the_question_names_the_build_and_the_date_it_was_made() {
    let stage = Stage::new("question_date");
    workshop_install(&stage);
    let (_, asked) = stage.run(&ours("build 1"), false);
    assert!(
        asked[0].contains(&format!(
            "

Put the new Runvil Gateway {} (built 27 November 2026) into",
            env!("CARGO_PKG_VERSION")
        )),
        "{asked:?}"
    );
}

#[test]
fn an_undo_that_fails_says_to_run_this_file_again() {
    let failure = Failure {
        step: "a could not be renamed to b (denied)".to_owned(),
        not_put_back: vec!["c (still named d: denied)".to_owned()],
    };
    let sentence = failure.sentence();
    assert!(sentence.contains("Run this file again"), "{sentence}");
    assert!(sentence.contains("reinstall Runvil"), "{sentence}");
}

#[cfg(windows)]
#[test]
fn a_drive_without_file_links_is_said_in_plain_words() {
    // ERROR_INVALID_FUNCTION and ERROR_NOT_SUPPORTED, what Windows says
    // when a drive (FAT32, exFAT, some network drives) cannot make links.
    for code in [1, 50] {
        let error = io::Error::from_raw_os_error(code);
        let said = swap::in_plain_words(&error);
        assert!(said.contains("cannot make file links"), "{code}: {said}");
        assert!(!said.contains("os error"), "{code}: {said}");
    }
    let other = io::Error::from_raw_os_error(5);
    assert!(swap::in_plain_words(&other).contains("os error 5"));
}

#[test]
fn a_failed_rename_names_the_files_in_plain_words() {
    let stage = Stage::new("rename_words");
    stage.put("a", b"first");
    let moves = [swap::Move::new(&stage.file("missing"), &stage.file("b"))];
    let failure = swap::apply(&moves).unwrap_err();
    assert!(failure.sentence().contains("Everything was put back"));
    assert!(fs::metadata(stage.file("a")).is_ok());
}
