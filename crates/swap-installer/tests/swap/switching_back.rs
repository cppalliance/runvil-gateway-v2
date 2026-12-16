//! Switching back: run again, the
//! file offers to put Workshop's own Gateway back. Only a file carrying the
//! new Gateway's mark is ever removed, no rename replaces a file, a failure
//! puts everything back, and a run stopped half-way is finished by running
//! again.

use std::fs;

use swap_installer::Outcome;
use swap_installer::ask::{Answer, Topic};
use swap_installer::find::{BACKUP, GATEWAY, SWITCHER, WORKSHOP};
use swap_installer::swap::{self, Stopped};

use crate::running::StandIn;
use crate::support::{Stage, WORKSHOPS, WORKSHOPS_UPDATED, append, ours, workshop_install};

/// A stand-in install after a first swap of `build`.
fn swapped(test: &str, build: &str) -> Stage {
    let stage = Stage::new(test);
    workshop_install(&stage);
    let (outcome, _) = stage.run(&ours(build), true);
    assert!(matches!(outcome, Outcome::Done { .. }), "{outcome:?}");
    stage
}

#[test]
fn run_again_it_switches_back_to_workshops_gateway() {
    let stage = swapped("switch_back", "build 1");
    let (outcome, asked) = stage.run_with(&ours("build 1"), &[Answer::Yes]);
    assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
    assert!(outcome.succeeded());
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].topic, Topic::SwitchBack);
    assert!(
        asked[0]
            .text
            .contains(&stage.install().display().to_string()),
        "{asked:?}"
    );
    let message = outcome.message();
    assert!(
        message.starts_with("Done. Workshop's own Gateway is back"),
        "{message}"
    );
    assert!(
        message.contains("Your .runvil folder is as the new Gateway left it"),
        "{message}"
    );
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
    assert_eq!(stage.names(), [SWITCHER, GATEWAY, WORKSHOP]);
}

#[test]
fn keeping_the_new_gateway_changes_nothing() {
    let stage = swapped("keep_new", "build 1");
    let before = stage.snapshot();
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::No]);
    assert_eq!(
        outcome,
        Outcome::AlreadyInPlace {
            folder: stage.install(),
            backup: true
        }
    );
    assert!(outcome.message().ends_with("Nothing was changed."));
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn without_a_backup_there_is_nothing_to_put_back() {
    let stage = Stage::new("switch_back_no_backup");
    stage.put(GATEWAY, &ours("build 1"));
    let before = stage.snapshot();
    let (outcome, asked) = stage.run_with(&ours("build 1"), &[Answer::Yes]);
    assert_eq!(
        outcome,
        Outcome::AlreadyInPlace {
            folder: stage.install(),
            backup: false
        }
    );
    assert!(asked.is_empty(), "{asked:?}");
    let message = outcome.message();
    assert!(message.contains("nothing to put back"), "{message}");
    assert!(message.contains("einstall Runvil"), "{message}");
    assert!(message.ends_with("Nothing was changed."), "{message}");
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn with_another_build_in_place_no_switches_back() {
    let stage = swapped("other_build_back", "build 1");
    let (outcome, asked) = stage.run_with(&ours("build 2"), &[Answer::No]);
    assert_eq!(asked[0].topic, Topic::UpdateOrSwitchBack);
    assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
    assert_eq!(stage.names(), [SWITCHER, GATEWAY, WORKSHOP]);
}

#[test]
fn with_another_build_in_place_yes_updates_to_this_build() {
    let stage = swapped("other_build_update", "build 1");
    let (outcome, asked) = stage.run_with(&ours("build 2"), &[Answer::Yes]);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].text.contains("update it"), "{asked:?}");
    assert!(matches!(outcome, Outcome::Done { .. }), "{outcome:?}");
    assert_eq!(stage.read(GATEWAY), ours("build 2"));
    assert_eq!(stage.read(BACKUP), WORKSHOPS);
}

#[test]
fn with_another_build_in_place_cancel_changes_nothing() {
    let stage = swapped("other_build_cancel", "build 1");
    let before = stage.snapshot();
    let (outcome, _) = stage.run_with(&ours("build 2"), &[Answer::Cancel]);
    assert!(
        matches!(outcome, Outcome::NotConfirmed { .. }),
        "{outcome:?}"
    );
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn a_kept_original_and_no_gateway_can_go_either_way() {
    // An earlier run stopped half-way, either swapping in or switching back.
    let stage = Stage::new("either_way");
    stage.put(BACKUP, WORKSHOPS);
    let before = stage.snapshot();
    let (outcome, asked) = stage.run_with(&ours("build 1"), &[Answer::Cancel]);
    assert_eq!(asked[0].topic, Topic::PutInOrPutBack);
    assert!(
        matches!(outcome, Outcome::NotConfirmed { .. }),
        "{outcome:?}"
    );
    assert_eq!(stage.snapshot(), before);

    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::No]);
    assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
    assert_eq!(stage.names(), [GATEWAY, WORKSHOP]);
}

#[test]
fn a_switch_back_stopped_after_setting_the_new_gateway_aside_is_finished() {
    // A crash after the first rename: the new Gateway is under a dated
    // name, there is no runvil-gateway.exe, the backup is still there.
    let stage = swapped("crash_switch_back", "build 1");
    let aside = format!("{GATEWAY}.2026-11-27-031500");
    fs::rename(stage.file(GATEWAY), stage.file(&aside)).unwrap();
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::No]);
    assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
    assert!(!stage.file(BACKUP).exists());
}

#[test]
fn switching_back_never_removes_workshops_own_gateway() {
    // Called directly with Workshop's own in place (Runvil updated itself):
    // it refuses, and nothing changes.
    let stage = Stage::new("back_refuses_workshops");
    stage.put(GATEWAY, WORKSHOPS_UPDATED);
    stage.put(BACKUP, WORKSHOPS);
    let before = stage.snapshot();
    let payload = swap_installer::payload::parse(&append(b"x", &ours("build 1"))).unwrap();
    let found = swap::read_state(&stage.install(), &payload).unwrap();
    let stopped =
        swap::switch_back(&stage.install(), &payload, found, "2026-11-27-031500").unwrap_err();
    assert!(matches!(stopped, Stopped::Failed(_)), "{stopped:?}");
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn switching_back_without_a_backup_changes_nothing() {
    let stage = Stage::new("back_no_backup_direct");
    stage.put(GATEWAY, &ours("build 1"));
    let before = stage.snapshot();
    let payload = swap_installer::payload::parse(&append(b"x", &ours("build 1"))).unwrap();
    let found = swap::read_state(&stage.install(), &payload).unwrap();
    let stopped =
        swap::switch_back(&stage.install(), &payload, found, "2026-11-27-031500").unwrap_err();
    let Stopped::Failed(detail) = stopped else {
        panic!("{stopped:?}");
    };
    assert!(detail.contains("nothing to put back"), "{detail}");
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn files_changed_while_it_waited_stop_the_switch_back() {
    let stage = swapped("back_changed", "build 1");
    let installer = stage.installer(&ours("build 1"));
    let outcome = swap_installer::run(&installer, &stage.environment(), &mut |_| {
        stage.put(BACKUP, WORKSHOPS_UPDATED);
        Answer::Yes
    });
    assert_eq!(
        outcome,
        Outcome::ChangedMeanwhile {
            folder: stage.install()
        }
    );
    assert_eq!(stage.read(GATEWAY), ours("build 1"));
    assert_eq!(stage.read(BACKUP), WORKSHOPS_UPDATED);
}

#[cfg(windows)]
#[test]
fn a_failed_switch_back_loses_nothing_and_a_rerun_finishes() {
    use std::os::windows::fs::OpenOptionsExt as _;
    // Another program holds the backup open, letting it be read and written
    // but not removed or renamed: the switch back fails part-way.
    let stage = swapped("back_fails", "build 1");
    let before = stage.snapshot();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(stage.file(BACKUP))
        .unwrap();
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::Yes]);
    drop(held);
    let Outcome::SwitchBackFailed { detail } = &outcome else {
        panic!("{outcome:?}");
    };
    assert!(
        detail.contains("Everything was put back") || detail.contains("Run this file again"),
        "{detail}"
    );
    assert!(
        outcome
            .message()
            .starts_with("Workshop's own Gateway could not be put back")
    );
    // Every file is still there under some name.
    let after = stage.snapshot();
    for (path, bytes) in &before {
        assert!(
            after.values().any(|kept| kept == bytes),
            "{} was lost",
            path.display()
        );
    }
    // Run again, it finishes.
    if stage.read(GATEWAY) != WORKSHOPS {
        let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::Yes]);
        assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
    }
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
}

#[test]
fn a_running_gateway_stops_the_switch_back_until_retry() {
    // The stand-in program carries the mark (it is this test program, which
    // holds the installer's code): a new Gateway of another build, running.
    let stage = Stage::new("back_running");
    stage.put(BACKUP, WORKSHOPS);
    let mut running = Some(StandIn::start(&stage.file(GATEWAY)));
    let installer = stage.installer(&ours("build 1"));
    let mut asked = Vec::new();
    let outcome = swap_installer::run(&installer, &stage.environment(), &mut |question| {
        asked.push(question.topic);
        match question.topic {
            Topic::UpdateOrSwitchBack => Answer::No,
            Topic::StillRunning if asked.len() < 50 => {
                drop(running.take());
                std::thread::sleep(std::time::Duration::from_millis(100));
                Answer::Retry
            }
            _ => Answer::Cancel,
        }
    });
    assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
    assert_eq!(asked[0], Topic::UpdateOrSwitchBack);
    assert_eq!(asked[1], Topic::StillRunning);
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
    assert_eq!(stage.names(), [GATEWAY, WORKSHOP]);
}
