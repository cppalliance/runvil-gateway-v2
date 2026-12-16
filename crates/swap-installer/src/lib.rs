//! The Windows swap installer: puts the new Runvil
//! Gateway, carried at the end of the program's own file ([`payload`]), in
//! place of Workshop's own `runvil-gateway.exe` in an existing Runvil
//! install, keeping Workshop's as `runvil-gateway.exe.original`; run again,
//! it offers to switch back.
//!
//! [`run`] goes through the plan's steps in order: the file checks itself,
//! finds Runvil ([`find`]), looks at what is in place ([`swap`]), asks
//! ([`ask`]; Windows message boxes in release builds, `window`), makes
//! sure nothing runs from that folder ([`running`]; "Retry" while something
//! does), offers to copy the `.runvil` folder ([`runvil_copy`]), then puts
//! the new Gateway in, or Workshop's own back, putting everything back on a
//! failure. It never stops or starts a program, never writes the registry,
//! never deletes or overwrites a backup (an older one is kept under a dated
//! name), and only ever reads the `.runvil` folder.
//!
//! Test builds (debug assertions on) first check every folder it could use
//! with the test safeguard ([`safeguard`]): each must be inside the
//! temporary folder, and never the real `%LOCALAPPDATA%\Runvil` or the real
//! `.runvil`.

use std::path::{Path, PathBuf};

#[cfg(all(test, not(debug_assertions)))]
compile_error!("test builds need debug assertions on, so the test safeguard is compiled in");

pub mod ask;
pub mod cli;
pub mod find;
pub mod messages;
mod paths;
pub mod payload;
pub mod report;
pub mod running;
pub mod runvil_copy;
#[cfg(debug_assertions)]
pub mod safeguard;
pub mod swap;
pub mod switcher;
#[cfg(windows)]
pub mod window;

pub use find::Environment;
pub use messages::Outcome;
pub use report::Report;

use ask::{Answer, Question, Topic};
use find::Found;
use payload::Payload;
use running::Use;
use swap::{InPlace, State, Stopped};

/// Puts the Gateway inside `installer` (the program's own file) into the
/// Runvil install `environment` leads to, or, when it is there already,
/// offers to put Workshop's own back. `ask` gets each question and answers
/// with one of its buttons; an answer it does not offer counts as the one
/// that changes nothing.
pub fn run(
    installer: &Path,
    environment: &Environment,
    ask: &mut dyn FnMut(&Question) -> Answer,
) -> Outcome {
    run_reporting(installer, environment, ask).outcome
}

/// [`run`], with what the person is told around the outcome: every question
/// begins with the "In use now" line, and so does the result (as the folder
/// is after the run), which also names the kept switcher.
pub fn run_reporting(
    installer: &Path,
    environment: &Environment,
    ask: &mut dyn FnMut(&Question) -> Answer,
) -> Report {
    let bare = |outcome| Report {
        outcome,
        in_use: None,
        note: None,
    };
    #[cfg(debug_assertions)]
    if let Err(reason) = safeguard::check(&environment.places(), &safeguard::System::current()) {
        return bare(Outcome::Refused { reason });
    }
    let Ok(payload) = payload::read(installer) else {
        return bare(Outcome::Damaged);
    };
    let folder = match find::find(environment) {
        Found::At(folder) => folder,
        Found::NotFound => return bare(Outcome::NotFound),
        Found::NeedsAdmin(folder) => return bare(Outcome::NeedsAdmin { folder }),
        Found::NotRunvil(folder) => return bare(Outcome::NotRunvilFolder { folder }),
    };
    let state = match swap::read_state(&folder, &payload) {
        Ok(state) => state,
        Err(error) => {
            return bare(Outcome::Failed {
                detail: format!(
                    "the Gateway in {} cannot be read ({error}). Nothing was changed.",
                    folder.display()
                ),
            });
        }
    };
    let build = messages::build_name(payload.made());
    let line = report::in_use_line(state, &build);
    let mut with_line = |question: &Question| {
        let text = format!(
            "{line}

{}",
            question.text
        );
        ask(&Question::new(question.topic, text))
    };
    let job = Job {
        folder: &folder,
        installer,
        payload: &payload,
        environment,
        build: &build,
    };
    let mut note = None;
    let outcome = go(&job, state, &mut with_line, &mut note);
    Report {
        outcome,
        in_use: report::in_use_now(&folder, &payload),
        note,
    }
}

/// What one run works on.
struct Job<'a> {
    /// The Runvil folder.
    folder: &'a Path,
    /// The program's own file.
    installer: &'a Path,
    /// The Gateway inside it.
    payload: &'a Payload,
    /// Where to look and what to copy.
    environment: &'a Environment,
    /// [`messages::build_name`] of the payload.
    build: &'a str,
}

/// The questions and the change, from the folder as read; `note` gets the
/// sentence naming the kept switcher.
fn go(
    job: &Job<'_>,
    state: State,
    ask: &mut dyn FnMut(&Question) -> Answer,
    note: &mut Option<String>,
) -> Outcome {
    let folder = job.folder;
    let choice = match choose(folder, job.build, state, ask) {
        Ok(choice) => choice,
        Err(outcome) => return outcome,
    };
    if let Some(stop) = wait_until_free(folder, ask) {
        return stop;
    }
    let stamp = swap::stamp(time::OffsetDateTime::now_utc());
    match choice {
        Choice::PutIn => put_in(job, state, &stamp, ask, note),
        Choice::SwitchBack => match swap::switch_back(folder, job.payload, state, &stamp) {
            Ok(()) => {
                *note = switcher::after_back(folder, job.payload);
                Outcome::SwitchedBack {
                    runvil_copy: job
                        .environment
                        .dot_runvil
                        .as_deref()
                        .and_then(runvil_copy::newest),
                }
            }
            Err(stopped) => stopped_outcome(folder, stopped, |detail| Outcome::SwitchBackFailed {
                detail,
            }),
        },
    }
}

/// What the person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    /// Put this new Gateway in.
    PutIn,
    /// Put Workshop's own Gateway back.
    SwitchBack,
}

/// Asks `question` and takes the answer, counting one its box does not
/// offer as the one that changes nothing.
fn answer(ask: &mut dyn FnMut(&Question) -> Answer, question: &Question) -> Answer {
    let given = ask(question);
    if question.buttons().offers(given) {
        given
    } else {
        question.buttons().declined()
    }
}

/// The first question, from what is in place (step 3, and "When run
/// again"); an outcome when the run ends here.
fn choose(
    folder: &Path,
    build: &str,
    state: State,
    ask: &mut dyn FnMut(&Question) -> Answer,
) -> Result<Choice, Outcome> {
    let not_confirmed = |question: Question| Outcome::NotConfirmed {
        question: question.text,
    };
    match (state.gateway, state.backup) {
        (InPlace::Ours { same_build: true }, backup) => {
            let in_place = Outcome::AlreadyInPlace {
                folder: folder.to_path_buf(),
                backup,
            };
            if !backup {
                return Err(in_place);
            }
            let question = Question::new(
                Topic::SwitchBack,
                messages::switch_back_question(folder, build),
            );
            match answer(ask, &question) {
                Answer::Yes => Ok(Choice::SwitchBack),
                _ => Err(in_place),
            }
        }
        (InPlace::Ours { same_build: false } | InPlace::Nothing, true) => {
            let question = if state.gateway == InPlace::Nothing {
                Question::new(
                    Topic::PutInOrPutBack,
                    messages::put_in_or_put_back_question(folder, build),
                )
            } else {
                Question::new(
                    Topic::UpdateOrSwitchBack,
                    messages::update_or_switch_back_question(folder, build),
                )
            };
            match answer(ask, &question) {
                Answer::Yes => Ok(Choice::PutIn),
                Answer::No => Ok(Choice::SwitchBack),
                _ => Err(not_confirmed(question)),
            }
        }
        _ => {
            let question = Question::new(Topic::PutIn, messages::put_in_question(folder, build));
            match answer(ask, &question) {
                Answer::Yes => Ok(Choice::PutIn),
                _ => Err(not_confirmed(question)),
            }
        }
    }
}

/// Step 4: waits until neither the Gateway nor Workshop runs from
/// `folder`, asking "Retry" each time one does; never stops a program. An
/// outcome when the run ends here.
fn wait_until_free(folder: &Path, ask: &mut dyn FnMut(&Question) -> Answer) -> Option<Outcome> {
    loop {
        match running::check_folder(folder) {
            Use::Free => return None,
            Use::Running => {
                let question =
                    Question::new(Topic::StillRunning, messages::still_running_question());
                if answer(ask, &question) != Answer::Retry {
                    return Some(Outcome::StillRunning);
                }
            }
            Use::CannotCheck { file, error } => return Some(Outcome::CannotCheck { file, error }),
        }
    }
}

/// Steps 5 and 6, after the "nothing running" check: the warning when
/// Workshop's own was not kept, the offer to copy `.runvil`, the swap, and
/// keeping the switcher (whose result goes in `note`).
fn put_in(
    job: &Job<'_>,
    state: State,
    stamp: &str,
    ask: &mut dyn FnMut(&Question) -> Answer,
    note: &mut Option<String>,
) -> Outcome {
    let folder = job.folder;
    if matches!(state.gateway, InPlace::Ours { .. }) && !state.backup {
        let warning = Question::new(Topic::NoBackup, messages::no_backup_warning(folder));
        if answer(ask, &warning) != Answer::Yes {
            return Outcome::NotConfirmed {
                question: warning.text,
            };
        }
    }
    let runvil_copy = match offer_copy(job.environment, stamp, ask) {
        Ok(copy) => copy,
        Err(outcome) => return outcome,
    };
    match swap::put_in(folder, job.payload, state, stamp) {
        Ok(kept_older) => {
            let kept = switcher::keep(folder, job.installer, job.payload, stamp);
            *note = Some(switcher::after_swap(folder, &kept));
            Outcome::Done {
                kept_older,
                runvil_copy,
            }
        }
        Err(stopped) => stopped_outcome(folder, stopped, |detail| Outcome::Failed { detail }),
    }
}

/// Offers to copy the `.runvil` folder, when there is one (question 4);
/// the copy, or an outcome when the run ends here.
fn offer_copy(
    environment: &Environment,
    stamp: &str,
    ask: &mut dyn FnMut(&Question) -> Answer,
) -> Result<Option<PathBuf>, Outcome> {
    let Some(dot_runvil) = environment
        .dot_runvil
        .as_deref()
        .filter(|folder| folder.is_dir())
    else {
        return Ok(None);
    };
    let question = Question::new(
        Topic::CopyRunvil,
        messages::copy_runvil_question(dot_runvil),
    );
    match answer(ask, &question) {
        Answer::Yes => runvil_copy::make(dot_runvil, stamp)
            .map(Some)
            .map_err(|detail| Outcome::RunvilCopyFailed { detail }),
        Answer::No => Ok(None),
        _ => Err(Outcome::NotConfirmed {
            question: question.text,
        }),
    }
}

/// The outcome when a swap or a switch back stopped; `failed` words a
/// failed step.
fn stopped_outcome(folder: &Path, stopped: Stopped, failed: fn(String) -> Outcome) -> Outcome {
    match stopped {
        Stopped::Changed => Outcome::ChangedMeanwhile {
            folder: folder.to_path_buf(),
        },
        Stopped::Busy(found) => busy(found).unwrap_or(Outcome::StillRunning),
        Stopped::Failed(detail) => failed(detail),
    }
}

/// The outcome when the Gateway or Workshop is not free to change.
fn busy(found: Use) -> Option<Outcome> {
    match found {
        Use::Free => None,
        Use::Running => Some(Outcome::StillRunning),
        Use::CannotCheck { file, error } => Some(Outcome::CannotCheck { file, error }),
    }
}
