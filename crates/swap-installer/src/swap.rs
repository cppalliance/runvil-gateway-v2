//! Putting the new Gateway in (steps 5 and 6).
//!
//! The new Gateway is first written as `runvil-gateway.exe.new` and checked
//! against its checksum; a `.new` left by an
//! earlier run is reused when it matches, and written again when it does
//! not. Right before the first rename the folder is read again and checked
//! for running programs once more. Every rename is a move that never
//! replaces a file ([`move_file`]), undo included, and a failed one undoes
//! the ones made before it. A backup is never deleted or overwritten: where
//! step 5 would replace an older one, the older one is kept as
//! `runvil-gateway.exe.original.<yyyy-mm-dd-hhmmss>` (the safest reading of
//! "never deletes anything else", sprint 16, for the owner to confirm). Only
//! an earlier new Gateway, recognised by its mark, is ever removed.
//!
//! A run that stops half-way (a crash, a power cut) leaves every file under
//! one of its names, and running the installer again finishes the swap.
//! Switching back ([`switch_back`]) follows the same rules.

mod back;
mod moves;

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

pub use back::switch_back;
pub use moves::{Failure, Move, apply, in_plain_words, move_file};

use crate::find::{BACKUP, GATEWAY, NEW};
use crate::payload::{Payload, carries_mark, sha256};
use crate::running::{self, Use};

/// What `runvil-gateway.exe` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InPlace {
    /// There is none.
    Nothing,
    /// Workshop's own (no mark).
    Workshops,
    /// A new Gateway; `same_build` when it is this very one.
    Ours {
        /// Whether it is byte for byte the one inside the installer.
        same_build: bool,
    },
}

/// The Runvil folder as found: two reads are equal only when the Gateway
/// and the backup hold the same bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    /// What `runvil-gateway.exe` is.
    pub gateway: InPlace,
    /// Whether `runvil-gateway.exe.original` is there.
    pub backup: bool,
    /// The SHA-256 of `runvil-gateway.exe`, when it is there.
    pub gateway_sha256: Option<[u8; 32]>,
    /// The SHA-256 of `runvil-gateway.exe.original`, when it is there.
    pub backup_sha256: Option<[u8; 32]>,
}

/// Reads what is in `folder`, telling a new Gateway by its mark, never by
/// running it.
///
/// # Errors
///
/// When the Gateway or the backup is there but cannot be read.
pub fn read_state(folder: &Path, payload: &Payload) -> io::Result<State> {
    let gateway_bytes = read_if_there(&folder.join(GATEWAY))?;
    let gateway = match &gateway_bytes {
        Some(bytes) if carries_mark(bytes) => InPlace::Ours {
            same_build: sha256(bytes) == payload.sha256(),
        },
        Some(_) => InPlace::Workshops,
        None => InPlace::Nothing,
    };
    let backup_sha256 = read_if_there(&folder.join(BACKUP))?.map(|bytes| sha256(&bytes));
    Ok(State {
        gateway,
        backup: backup_sha256.is_some(),
        gateway_sha256: gateway_bytes.map(|bytes| sha256(&bytes)),
        backup_sha256,
    })
}

/// The bytes of `path`, or `None` when it is not there.
fn read_if_there(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Why [`put_in`] stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    /// The folder's files changed since `state` was read; nothing was
    /// changed.
    Changed,
    /// The Gateway or Workshop is not free to change (running, or cannot be
    /// checked); nothing was changed.
    Busy(Use),
    /// What failed, and whether everything was put back, as a sentence.
    Failed(String),
}

/// The date and time for an older backup's name, `yyyy-mm-dd-hhmmss`.
#[must_use]
pub fn stamp(now: time::OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// A free name for keeping `path` aside: `<name>.<stamp>`, or
/// `<name>.<stamp>-2` and so on when that is taken.
pub(crate) fn aside(path: &Path, stamp: &str) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    (1..100)
        .map(|count| {
            let suffix = if count == 1 {
                String::new()
            } else {
                format!("-{count}")
            };
            path.with_file_name(format!("{name}.{stamp}{suffix}"))
        })
        .find(|candidate| fs::symlink_metadata(candidate).is_err())
        .ok_or_else(|| io::Error::new(ErrorKind::AlreadyExists, "every dated name is taken"))
}

/// Puts `payload` in as `folder`'s Gateway, keeping Workshop's own as the
/// backup (step 5): the first time it becomes the backup; after a Runvil
/// update it becomes the backup and the older backup is kept under a dated
/// name, which is returned; an earlier new Gateway is set aside, then
/// removed, and the backup left alone. `state` is the folder as read
/// before the questions.
///
/// # Errors
///
/// [`Stopped`]: the folder changed, a program is running, or a step failed.
pub fn put_in(
    folder: &Path,
    payload: &Payload,
    state: State,
    stamp: &str,
) -> Result<Option<PathBuf>, Stopped> {
    let gateway = folder.join(GATEWAY);
    let backup = folder.join(BACKUP);
    let new = folder.join(NEW);
    let wrote = prepare_new(&new, payload).map_err(Stopped::Failed)?;
    // A copy this run wrote is removed when it stops; one left by an
    // earlier run and reused stays for the next.
    let give_up = |stopped: Stopped| {
        if wrote {
            let _ = fs::remove_file(&new);
        }
        stopped
    };
    check_again(folder, payload, state).map_err(give_up)?;
    let mut moves = Vec::new();
    let mut kept_older = None;
    let mut set_aside = None;
    let kept = |path: &Path| {
        aside(path, stamp).map_err(|error| {
            format!(
                "{} cannot be kept under another name ({error}). Nothing was changed.",
                path.display()
            )
        })
    };
    match state.gateway {
        InPlace::Workshops => {
            if state.backup {
                let older = kept(&backup).map_err(|problem| give_up(Stopped::Failed(problem)))?;
                moves.push(Move::new(&backup, &older));
                kept_older = Some(older);
            }
            moves.push(Move::new(&gateway, &backup));
        }
        InPlace::Ours { .. } => {
            let earlier = kept(&gateway).map_err(|problem| give_up(Stopped::Failed(problem)))?;
            moves.push(Move::new(&gateway, &earlier));
            set_aside = Some(earlier);
        }
        InPlace::Nothing => {}
    }
    moves.push(Move::new(&new, &gateway));
    if let Err(failure) = apply(&moves) {
        return Err(give_up(Stopped::Failed(failure.sentence())));
    }
    // Only a file carrying the new Gateway's mark is ever removed.
    if let Some(earlier) = set_aside
        && fs::read(&earlier).is_ok_and(|bytes| carries_mark(&bytes))
    {
        let _ = fs::remove_file(&earlier);
    }
    Ok(kept_older)
}

/// As late as possible before the first rename: the folder is as `state`
/// read it, and nothing runs from it.
fn check_again(folder: &Path, payload: &Payload, state: State) -> Result<(), Stopped> {
    match read_state(folder, payload) {
        Ok(now) if now == state => {}
        Ok(_) => return Err(Stopped::Changed),
        Err(error) => {
            return Err(Stopped::Failed(format!(
                "the Gateway in {} cannot be read ({error}). Nothing was changed.",
                folder.display()
            )));
        }
    }
    match running::check_folder(folder) {
        Use::Free => Ok(()),
        found => Err(Stopped::Busy(found)),
    }
}

/// Makes `new` hold the checked new Gateway: a matching file left by an
/// earlier run is reused (`Ok(false)`); any other file there, also left by
/// an earlier run, is written again (`Ok(true)`). Something else by that
/// name (a folder, say) stops it.
fn prepare_new(new: &Path, payload: &Payload) -> Result<bool, String> {
    match fs::symlink_metadata(new) {
        Ok(found) if found.is_file() => {
            if fs::read(new).is_ok_and(|bytes| sha256(&bytes) == payload.sha256()) {
                return Ok(false);
            }
            fs::remove_file(new).map_err(|error| {
                format!(
                    "{} is left from an earlier run and cannot be removed ({error}). Nothing \
                     was changed.",
                    new.display()
                )
            })?;
        }
        Ok(_) => {
            return Err(format!(
                "{} is in the way: it is not a file. Nothing was changed.",
                new.display()
            ));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(format!(
                "{} cannot be checked ({error}). Nothing was changed.",
                new.display()
            ));
        }
    }
    write_checked(new, payload).map(|()| true)
}

/// Writes the new Gateway as `new`, which must not be there yet, and checks
/// the copy against its checksum; on a failure removes what it wrote.
fn write_checked(new: &Path, payload: &Payload) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(new)
        .map_err(|error| {
            format!(
                "{} cannot be written ({error}). Nothing was changed.",
                new.display()
            )
        })?;
    let written = file
        .write_all(payload.bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let checked = written
        .and_then(|()| fs::read(new))
        .map(|bytes| sha256(&bytes) == payload.sha256());
    let problem = match checked {
        Ok(true) => return Ok(()),
        Ok(false) => "the copy does not match its checksum".to_owned(),
        Err(error) => error.to_string(),
    };
    let _ = fs::remove_file(new);
    Err(format!(
        "{} could not be written ({problem}). Nothing was changed.",
        new.display()
    ))
}
