//! The swap installer program. Double-clicked, it
//! asks in Windows message boxes and shows how it ended in one; it opens no
//! console window. With `--yes` it puts
//! the new Gateway in without asking (never switching back, never copying
//! `.runvil`) and writes how it ended to its output.
//!
//! Release builds find the local app-data and user folders from Windows
//! itself and read the one registry value Workshop's installer writes. Test
//! builds (debug assertions on) never open a window, never read the
//! registry: their boxes are a stand-in that prints each box and takes its
//! answers from [`TEST_ANSWERS`]; the registry's stand-in is
//! [`TEST_REGISTRY`]; the folders come from `LOCALAPPDATA` and
//! `USERPROFILE`, which the test safeguard then judges.

#![windows_subsystem = "windows"]

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use swap_installer::ask::{self, Answer, Question};
use swap_installer::find::DOT_RUNVIL;
use swap_installer::{Environment, Outcome, Report, cli};

// The registry is read only in release builds; naming the library here
// keeps Cargo from calling it unused in test builds.
#[cfg(all(windows, debug_assertions))]
use windows_registry as _;
// Message boxes are shown by the library, in release builds only.
#[cfg(windows)]
use windows_sys as _;

/// Test builds only: the folder the registry stand-in says Runvil is in.
#[cfg(debug_assertions)]
const TEST_REGISTRY: &str = "RUNVIL_SWAP_TEST_REGISTRY";

/// Test builds only: the stand-in boxes' answers, in order, as words
/// (`yes,no,cancel,retry`); once they run out, each box is answered with
/// the button that changes nothing.
#[cfg(debug_assertions)]
const TEST_ANSWERS: &str = "RUNVIL_SWAP_TEST_ANSWERS";

/// Program entry point.
fn main() -> ExitCode {
    let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut screen = Screen {
        yes: raw.iter().any(|arg| arg == "--yes"),
        script: script(),
    };
    let args = match cli::parse(raw) {
        Ok(args) => args,
        Err(problem) => {
            screen.tell(&format!("{problem}\n{}", cli::USAGE), false);
            return ExitCode::from(2);
        }
    };
    let environment = Environment {
        given: args.folder,
        program_folder: std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf)),
        registry: registry_folder(),
        local_app_data: local_app_data(),
        program_files: program_files(),
        dot_runvil: home().map(|home| home.join(DOT_RUNVIL)),
    };
    let installer = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            screen.tell(
                &format!("This file cannot find itself ({error}). Nothing was changed."),
                false,
            );
            return ExitCode::FAILURE;
        }
    };
    let report = swap_installer::run_reporting(&installer, &environment, &mut |question| {
        screen.ask(question)
    });
    screen.finish(&report);
    if report.succeeded() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Where questions and messages go.
struct Screen {
    /// `--yes`: no questions, messages to the output.
    yes: bool,
    /// The stand-in boxes' answers (test builds).
    script: VecDeque<Answer>,
}

impl Screen {
    /// Asks `question`.
    fn ask(&mut self, question: &Question) -> Answer {
        if self.yes {
            ask::put_in_answer(question.topic)
        } else {
            shown_ask(question, &mut self.script)
        }
    }

    /// Tells `text`; `good` for "done".
    fn tell(&self, text: &str, good: bool) {
        if self.yes {
            println!("{text}");
        } else {
            shown_tell(text, good);
        }
    }

    /// Tells how the run ended. After a no there is nothing more to say in
    /// a box; the test safeguard's refusal is always printed as it is.
    fn finish(&self, report: &Report) {
        match &report.outcome {
            Outcome::Refused { reason } => println!("{reason}"),
            Outcome::NotConfirmed { .. } if !self.yes => {}
            _ => self.tell(&report.message(), report.succeeded()),
        }
    }
}

/// A question in a message box.
#[cfg(all(windows, not(debug_assertions)))]
fn shown_ask(question: &Question, _script: &mut VecDeque<Answer>) -> Answer {
    swap_installer::window::ask(question)
}

/// A message in a message box.
#[cfg(all(windows, not(debug_assertions)))]
fn shown_tell(text: &str, good: bool) {
    swap_installer::window::tell(text, good);
}

/// The stand-in box (test builds, and builds for other systems): prints the
/// question with its buttons, answers from `script`, then with the button
/// that changes nothing.
#[cfg(not(all(windows, not(debug_assertions))))]
fn shown_ask(question: &Question, script: &mut VecDeque<Answer>) -> Answer {
    println!("[{}] {}", question.buttons().names(), question.text);
    script
        .pop_front()
        .unwrap_or_else(|| question.buttons().declined())
}

/// The stand-in box for a message: prints it.
#[cfg(not(all(windows, not(debug_assertions))))]
fn shown_tell(text: &str, _good: bool) {
    println!("[OK] {text}");
}

/// The stand-in boxes' answers, from [`TEST_ANSWERS`].
#[cfg(debug_assertions)]
fn script() -> VecDeque<Answer> {
    std::env::var(TEST_ANSWERS)
        .unwrap_or_default()
        .split(',')
        .filter_map(ask::parse_answer)
        .collect()
}

/// Release builds have no scripted answers.
#[cfg(not(debug_assertions))]
fn script() -> VecDeque<Answer> {
    VecDeque::new()
}

/// A variable's value as a folder; an empty one counts as none.
fn folder_from(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Folders only an administrator can change, as Windows names them.
fn program_files() -> Vec<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .into_iter()
        .filter_map(folder_from)
        .collect()
}

#[cfg(debug_assertions)]
fn local_app_data() -> Option<PathBuf> {
    folder_from("LOCALAPPDATA")
}

#[cfg(not(debug_assertions))]
fn local_app_data() -> Option<PathBuf> {
    dirs::data_local_dir()
}

#[cfg(debug_assertions)]
fn home() -> Option<PathBuf> {
    folder_from("USERPROFILE")
}

#[cfg(not(debug_assertions))]
fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

#[cfg(debug_assertions)]
fn registry_folder() -> Option<PathBuf> {
    folder_from(TEST_REGISTRY)
}

/// The unnamed value of `HKCU\Software\Runvil\Runvil`, where Workshop's
/// installer records its folder; read only, never written.
#[cfg(all(windows, not(debug_assertions)))]
fn registry_folder() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER
        .options()
        .read()
        .open(r"Software\Runvil\Runvil")
        .ok()?;
    key.get_string("")
        .ok()
        .filter(|text| !text.is_empty())
        .map(PathBuf::from)
}

#[cfg(all(not(windows), not(debug_assertions)))]
fn registry_folder() -> Option<PathBuf> {
    None
}
