//! pip and npm are never run here: a stand-in answers, and the look on
//! `PATH` finds empty files in the test's own folder without running them.

use super::Ask;
use super::Asked;
use super::Program;
use super::both;
use super::find;
use super::folder;
use crate::scratch::Scratch;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
#[test]
fn s19_48_pip_and_npm_asked_with_a_stand_in() {
    let questions = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&questions);
    let pip_answer = if cfg!(windows) {
        r"C:\Users\me\AppData\Local\pip\cache"
    } else {
        "/home/me/.cache/pip"
    };
    let npm_answer = if cfg!(windows) {
        r"C:\npm-cache"
    } else {
        "/home/me/npm-cache"
    };
    let ask: Ask = Arc::new(move |program: Program| {
        heard.lock().unwrap().push((program.name(), program.args()));
        match program {
            Program::Pip => Some(format!("{pip_answer}\r\n")),
            Program::Npm => Some(format!("  {npm_answer}  \nnpm warn something\n")),
        }
    });
    assert_eq!(
        both(&ask),
        Asked {
            pip: Some(PathBuf::from(pip_answer)),
            npm: Some(PathBuf::from(npm_answer)),
        }
    );
    let mut asked = questions.lock().unwrap().clone();
    asked.sort_unstable();
    assert_eq!(
        asked,
        [
            ("npm", &["config", "get", "cache"][..]),
            ("pip", &["cache", "dir"][..]),
        ]
    );
    // No answer, or one that is not an absolute folder: nothing.
    let silent: Ask = Arc::new(|program| match program {
        Program::Pip => None,
        Program::Npm => Some("ERROR: cache is disabled".to_owned()),
    });
    assert_eq!(both(&silent), Asked::default());
    for answer in ["", "\n", "relative\\cache", "ERROR: no"] {
        assert_eq!(folder(answer), None, "{answer:?}");
    }
}

#[test]
fn s19_48_programs_are_looked_for_only_in_local_absolute_path_folders() {
    let scratch = Scratch::new("s19_48_programs_on_path");
    let first = scratch.join("first");
    let second = scratch.join("second");
    let away = scratch.join("away");
    for folder in [&first, &second, &away] {
        std::fs::create_dir(folder).unwrap();
    }
    let name = |program: &str| {
        if cfg!(windows) {
            format!("{program}.exe")
        } else {
            program.to_owned()
        }
    };
    std::fs::write(second.join(name("pip")), b"").unwrap();
    std::fs::write(away.join(name("npm")), b"").unwrap();
    let path: OsString = std::env::join_paths([
        PathBuf::from("relative"),
        PathBuf::new(),
        away.clone(),
        first.clone(),
        second.clone(),
    ])
    .unwrap();
    // `away` stands for another computer's drive: never looked in.
    let local = |place: &Path| !place.starts_with(&away);
    assert_eq!(
        find(Program::Pip, Some(&path), &local),
        Some(second.join(name("pip")))
    );
    assert_eq!(find(Program::Npm, Some(&path), &local), None);
    assert_eq!(find(Program::Pip, None, &local), None);
}

/// A stand-in program `name` (a `.cmd` file) in `folder`, made of `lines`.
#[cfg(windows)]
fn stand_in(folder: &Path, name: &str, lines: &[&str]) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let program = folder.join(format!("{name}.cmd"));
    let mut text = String::from("@echo off\r\n");
    for line in lines {
        text.push_str(line);
        text.push_str("\r\n");
    }
    std::fs::write(&program, text).unwrap();
    program
}

/// Waits up to 5 s for `file` to be removable (no process holds it open).
#[cfg(windows)]
fn removable(file: &Path) -> bool {
    for _ in 0..50 {
        if std::fs::remove_file(file).is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

#[cfg(windows)]
const SLOW: &str = r#""%SystemRoot%\System32\PING.EXE" -n 30 127.0.0.1 >nul"#;

#[cfg(windows)]
#[test]
fn s19_48_a_program_past_its_5_s_is_stopped_with_everything_it_started() {
    let scratch = Scratch::new("s19_48_past_its_5_s");
    let held = scratch.join("bin").join("held.txt");
    // It starts a program that would outlive it, holding `held.txt` open,
    // then waits far longer than 5 s itself.
    let program = stand_in(
        &scratch.join("bin"),
        "npm",
        &[
            r#"start "" /b "%SystemRoot%\System32\PING.EXE" -n 60 127.0.0.1 > "%~dp0held.txt""#,
            SLOW,
        ],
    );
    let started = std::time::Instant::now();
    assert_eq!(super::run(&program, Program::Npm, scratch.path()), None);
    let took = started.elapsed();
    assert!(took >= super::LIMIT, "{took:?}");
    assert!(
        took < super::LIMIT + std::time::Duration::from_secs(4),
        "{took:?}"
    );
    assert!(removable(&held), "a program it started is still running");
}

#[cfg(windows)]
#[test]
fn s19_48_a_program_that_fails_or_answers_too_much() {
    let scratch = Scratch::new("s19_48_fails_or_too_much");
    let bin = scratch.join("bin");
    let failing = stand_in(&bin, "pip", &[r"echo C:\pip-cache", "exit /b 3"]);
    assert_eq!(super::run(&failing, Program::Pip, scratch.path()), None);
    let line = "0123456789".repeat(7);
    let chatty = stand_in(
        &bin,
        "npm",
        &[&format!("for /l %%i in (1,1,2000) do echo {line}")],
    );
    let answer = super::run(&chatty, Program::Npm, scratch.path()).unwrap();
    assert!(answer.len() <= 64 * 1024, "{}", answer.len());
    assert!(answer.starts_with(&line));
    // Standard error is not part of the answer.
    let noisy = stand_in(&bin, "pip", &["echo warning 1>&2", r"echo C:\pip-cache"]);
    assert_eq!(
        super::run(&noisy, Program::Pip, scratch.path()).as_deref(),
        Some(r"C:\pip-cache")
    );
}

#[cfg(windows)]
#[test]
fn s19_48_programs_run_in_the_folder_given_never_the_working_folder() {
    let scratch = Scratch::new("s19_48_run_in_the_folder_given");
    let work = scratch.join("work");
    std::fs::create_dir(&work).unwrap();
    let program = stand_in(&scratch.join("bin"), "pip", &["echo %CD%"]);
    let answer = super::run(&program, Program::Pip, &work).unwrap();
    assert_eq!(
        std::fs::canonicalize(answer.trim()).unwrap(),
        std::fs::canonicalize(&work).unwrap()
    );
}

#[cfg(windows)]
#[test]
fn s19_48_the_system_asker_with_a_stand_in_on_path() {
    use gateway_platform::test_support::FakeDrives as Fake;
    let scratch = Scratch::new("s19_48_the_system_asker");
    let bin = scratch.join("bin");
    stand_in(&bin, "pip", &[r"echo C:\pip-cache"]);
    let ask = super::system(
        Some(bin.clone().into_os_string()),
        Fake::here().into_drives(),
        scratch.path().to_path_buf(),
    );
    assert_eq!(ask(Program::Pip).as_deref(), Some(r"C:\pip-cache"));
    assert_eq!(ask(Program::Npm), None, "no npm on PATH");
    // Test builds run only a program inside the temporary folder.
    let temp = std::env::temp_dir();
    assert!(super::may_run(&bin.join("pip.cmd"), &temp));
    assert!(!super::may_run(
        Path::new(r"C:\Program Files\Python\Scripts\pip.exe"),
        &temp
    ));
    assert!(!super::may_run(
        &temp.join(".unsloth").join("pip.exe"),
        &temp
    ));
}
