//! The `.runvil` copy offered before each swap (question 4, the owner's
//! yes): beside it as
//! `.runvil-backup-<stamp>`, without downloaded models (folders named
//! `models`, `*.gguf` and `*.part` files, as the `.cmd` file leaves out),
//! never overwriting anything; the `.runvil` folder itself is only read.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use swap_installer::Outcome;
use swap_installer::ask::{Answer, Topic};
use swap_installer::find::{BACKUP, GATEWAY};
use swap_installer::runvil_copy::{self, INCOMPLETE, PREFIX};

use crate::support::{Stage, WORKSHOPS, ours, workshop_install};

/// A `.runvil` folder with settings, logs, llama.cpp and models.
fn fill_dot_runvil(stage: &Stage) {
    let dot = stage.dot_runvil();
    for (name, text) in [
        ("gateway.toml", "config-version = 0\n"),
        ("logs/gateway.log", "a log line\n"),
        ("llama.cpp/b1/llama-server.exe", "a server"),
        ("models/org/model.gguf", "many GB"),
        ("models/readme.txt", "in models"),
        ("profiles/models/inner.txt", "a models folder deeper down"),
        ("stray.GGUF", "a model file outside models"),
        ("download.part", "a download under way"),
    ] {
        let path = dot.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

/// Every file under `folder` with its bytes, by path from `folder`.
fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let relative = path.strip_prefix(folder).unwrap().to_owned();
                found.insert(relative, fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// The names in the stand-in user folder.
fn home_names(stage: &Stage) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(stage.home())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_runvil_folder_is_copied_without_models_before_the_swap() {
    let stage = Stage::new("copy_made");
    workshop_install(&stage);
    fill_dot_runvil(&stage);
    let before = files(&stage.dot_runvil());
    let (outcome, asked) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Yes]);
    assert_eq!(asked[1].topic, Topic::CopyRunvil);
    assert!(
        asked[1]
            .text
            .contains(&stage.dot_runvil().display().to_string()),
        "{asked:?}"
    );
    assert!(asked[1].text.contains("without downloaded models"));
    let Outcome::Done {
        runvil_copy: Some(copy),
        ..
    } = &outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(copy.parent().unwrap(), stage.home());
    let name = copy.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(PREFIX), "{name}");
    assert_eq!(
        name.len(),
        PREFIX.len() + "2026-11-27-031500".len(),
        "{name}"
    );
    assert!(
        outcome.message().contains(&copy.display().to_string()),
        "{}",
        outcome.message()
    );
    let copied: Vec<String> = files(copy)
        .keys()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(
        copied,
        [
            "gateway.toml",
            "llama.cpp/b1/llama-server.exe",
            "logs/gateway.log"
        ]
    );
    assert_eq!(
        fs::read(copy.join("gateway.toml")).unwrap(),
        b"config-version = 0\n"
    );
    // The .runvil folder itself was only read.
    assert_eq!(files(&stage.dot_runvil()), before);
    assert_eq!(stage.read(GATEWAY), ours("build 1"));
    assert_eq!(stage.read(BACKUP), WORKSHOPS);
}

#[test]
fn yes_answers_never_copy_the_runvil_folder() {
    // --yes puts the new Gateway in; the copy needs its own yes.
    let stage = Stage::new("copy_not_with_yes");
    workshop_install(&stage);
    fill_dot_runvil(&stage);
    let (outcome, asked) = stage.run(&ours("build 1"), true);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        outcome,
        Outcome::Done {
            kept_older: None,
            runvil_copy: None
        }
    );
    assert_eq!(home_names(&stage), [".runvil"]);
}

/// Makes `link` a junction (or, failing that, a link) to the folder
/// `target`; false when this computer allows neither.
#[cfg(windows)]
fn make_folder_link(link: &Path, target: &Path) -> bool {
    let junction = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    junction || std::os::windows::fs::symlink_dir(target, link).is_ok()
}

#[cfg(windows)]
#[test]
fn a_link_inside_the_runvil_folder_is_not_followed() {
    let stage = Stage::new("copy_skips_links");
    fill_dot_runvil(&stage);
    let elsewhere = stage.root().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("not-runvil.txt"), "outside .runvil").unwrap();
    let link = stage.dot_runvil().join("linked");
    if !make_folder_link(&link, &elsewhere) {
        eprintln!("note: this computer allows neither a junction nor a link; test skipped");
        return;
    }
    assert!(link.join("not-runvil.txt").is_file());
    let copy = runvil_copy::make(&stage.dot_runvil(), "2026-11-27-031500").unwrap();
    assert!(fs::symlink_metadata(copy.join("linked")).is_err());
    let copied: Vec<String> = files(&copy)
        .keys()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(
        copied,
        [
            "gateway.toml",
            "llama.cpp/b1/llama-server.exe",
            "logs/gateway.log"
        ]
    );
    // The link and what it leads to are untouched.
    assert!(link.join("not-runvil.txt").is_file());
}

#[test]
fn no_to_the_copy_swaps_without_one() {
    let stage = Stage::new("copy_declined");
    workshop_install(&stage);
    fill_dot_runvil(&stage);
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::No]);
    assert_eq!(
        outcome,
        Outcome::Done {
            kept_older: None,
            runvil_copy: None
        }
    );
    assert_eq!(home_names(&stage), [".runvil"]);
    assert_eq!(stage.read(GATEWAY), ours("build 1"));
}

#[test]
fn cancel_on_the_copy_changes_nothing() {
    let stage = Stage::new("copy_cancelled");
    workshop_install(&stage);
    fill_dot_runvil(&stage);
    let before = stage.snapshot();
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Cancel]);
    assert!(
        matches!(outcome, Outcome::NotConfirmed { .. }),
        "{outcome:?}"
    );
    assert_eq!(stage.snapshot(), before);
}

#[test]
fn without_a_runvil_folder_no_copy_is_offered() {
    let stage = Stage::new("copy_no_folder");
    workshop_install(&stage);
    let (_, asked) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Yes]);
    assert_eq!(asked.len(), 1, "{asked:?}");
}

#[test]
fn switching_back_offers_no_copy() {
    let stage = Stage::new("copy_not_on_switch_back");
    workshop_install(&stage);
    stage.run(&ours("build 1"), true);
    fill_dot_runvil(&stage);
    let (outcome, asked) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Yes]);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(outcome, Outcome::SwitchedBack { runvil_copy: None });
}

#[test]
fn a_copy_never_overwrites_an_earlier_one() {
    let stage = Stage::new("copy_no_clobber");
    fill_dot_runvil(&stage);
    let stamp = "2026-11-27-031500";
    let taken = stage.home().join(format!("{PREFIX}{stamp}"));
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("gateway.toml"), "an earlier copy").unwrap();
    let left = stage.home().join(format!("{PREFIX}{stamp}-2{INCOMPLETE}"));
    fs::create_dir(&left).unwrap();
    let copy = runvil_copy::make(&stage.dot_runvil(), stamp).unwrap();
    assert_eq!(copy, stage.home().join(format!("{PREFIX}{stamp}-3")));
    assert_eq!(
        fs::read(taken.join("gateway.toml")).unwrap(),
        b"an earlier copy"
    );
    assert!(left.is_dir());
}

#[cfg(windows)]
#[test]
fn a_copy_that_fails_stops_before_the_swap_and_says_where_the_part_is() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let stage = Stage::new("copy_fails");
    workshop_install(&stage);
    fill_dot_runvil(&stage);
    // A file another program holds for itself cannot be read.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(stage.dot_runvil().join("logs/gateway.log"))
        .unwrap();
    let before_install = files(&stage.install());
    let (outcome, _) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Yes]);
    drop(held);
    let Outcome::RunvilCopyFailed { detail } = &outcome else {
        panic!("{outcome:?}");
    };
    let names = home_names(&stage);
    assert_eq!(names.len(), 2, "{names:?}");
    let partial = names
        .iter()
        .find(|name| name.ends_with(INCOMPLETE))
        .unwrap();
    assert!(detail.contains(partial.as_str()), "{detail}");
    assert!(
        outcome.message().contains("was not put in"),
        "{}",
        outcome.message()
    );
    assert_eq!(files(&stage.install()), before_install);
}

#[test]
fn switching_back_names_the_newest_copy() {
    let stage = Stage::new("copy_named_on_switch_back");
    workshop_install(&stage);
    fill_dot_runvil(&stage);
    let (first, _) = stage.run_with(&ours("build 1"), &[Answer::Yes, Answer::Yes]);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let (second, _) = stage.run_with(&ours("build 2"), &[Answer::Yes, Answer::Yes]);
    let (
        Outcome::Done {
            runvil_copy: Some(older),
            ..
        },
        Outcome::Done {
            runvil_copy: Some(newer),
            ..
        },
    ) = (&first, &second)
    else {
        panic!("{first:?} {second:?}");
    };
    assert_ne!(older, newer);
    let (outcome, _) = stage.run_with(&ours("build 2"), &[Answer::Yes]);
    assert_eq!(
        outcome,
        Outcome::SwitchedBack {
            runvil_copy: Some(newer.clone())
        }
    );
    assert!(
        outcome.message().contains(&newer.display().to_string()),
        "{}",
        outcome.message()
    );
    assert_eq!(stage.read(GATEWAY), WORKSHOPS);
}
