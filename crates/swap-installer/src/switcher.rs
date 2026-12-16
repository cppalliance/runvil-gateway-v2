//! The kept switcher: whenever the new Gateway
//! is put in, the program keeps a copy of its own file, which carries the
//! new Gateway, in the Runvil folder as `Switch-Runvil-Gateway.exe`, so the
//! person can switch to the new Gateway or back to Workshop's own at any
//! time, without reinstalling or keeping the downloaded file.
//!
//! Same care as the Gateway: the copy is written as
//! `Switch-Runvil-Gateway.exe.new`, checked (its footer and payload are
//! valid and carry the same Gateway), then moved into place with a move
//! that never replaces a file. An existing switcher is replaced only when it
//! is a recognised installer file of another build; one that is this same
//! build, or the program itself, is left alone; any other file of that name
//! is never touched.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::Path;

use crate::find::{SWITCHER, SWITCHER_NEW};
use crate::paths::inside;
use crate::payload::{self, Payload};
use crate::swap::{Move, apply, aside};

/// How keeping the switcher went; the swap counts as done whatever it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Switcher {
    /// It is in the Runvil folder (written now, or already this build).
    Kept,
    /// A file of that name that is not an installer of this program was
    /// there, and was left alone.
    LeftAlone,
    /// It could not be kept; why, in plain words.
    Failed(String),
}

/// Keeps a copy of `installer` (this program's own file, holding
/// `payload`) as `folder`'s switcher. `stamp` names a replaced older
/// switcher while it is set aside.
#[must_use]
pub fn keep(folder: &Path, installer: &Path, payload: &Payload, stamp: &str) -> Switcher {
    let target = folder.join(SWITCHER);
    let own = match fs::read(installer) {
        Ok(own) => own,
        Err(error) => return Switcher::Failed(format!("this file cannot be read ({error})")),
    };
    if !payload::parse(&own).is_ok_and(|read| read.sha256() == payload.sha256()) {
        return Switcher::Failed("this file does not check out".to_owned());
    }
    let replacing = match fs::symlink_metadata(&target) {
        Ok(found) if found.is_file() => {
            if inside(installer, &target) && inside(&target, installer) {
                return Switcher::Kept;
            }
            match fs::read(&target) {
                Ok(existing) if existing == own => return Switcher::Kept,
                Ok(existing) if payload::parse(&existing).is_ok() => true,
                Ok(_) => return Switcher::LeftAlone,
                Err(error) => {
                    return Switcher::Failed(format!(
                        "{} cannot be read ({error})",
                        target.display()
                    ));
                }
            }
        }
        Ok(_) => return Switcher::LeftAlone,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => {
            return Switcher::Failed(format!("{} cannot be checked ({error})", target.display()));
        }
    };
    let new = folder.join(SWITCHER_NEW);
    if let Err(problem) = write_new(&new, &own, payload) {
        return Switcher::Failed(problem);
    }
    let mut moves = Vec::new();
    let mut older = None;
    if replacing {
        match aside(&target, stamp) {
            Ok(path) => {
                moves.push(Move::new(&target, &path));
                older = Some(path);
            }
            Err(error) => {
                let _ = fs::remove_file(&new);
                return Switcher::Failed(format!(
                    "{} cannot be kept under another name ({error})",
                    target.display()
                ));
            }
        }
    }
    moves.push(Move::new(&new, &target));
    if let Err(failure) = apply(&moves) {
        let _ = fs::remove_file(&new);
        return Switcher::Failed(failure.sentence());
    }
    // Only a recognised installer file is ever removed.
    if let Some(older) = older
        && fs::read(&older).is_ok_and(|bytes| payload::parse(&bytes).is_ok())
    {
        let _ = fs::remove_file(older);
    }
    Switcher::Kept
}

/// Writes `own` as `new` (a leftover file of that name from an earlier run
/// is written again) and checks the copy; on a failure removes what it
/// wrote.
fn write_new(new: &Path, own: &[u8], payload: &Payload) -> Result<(), String> {
    match fs::symlink_metadata(new) {
        Ok(found) if found.is_file() => fs::remove_file(new).map_err(|error| {
            format!(
                "{} is left from an earlier run and cannot be removed ({error})",
                new.display()
            )
        })?,
        Ok(_) => return Err(format!("{} is in the way: it is not a file", new.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{} cannot be checked ({error})", new.display())),
    }
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(new)
        .and_then(|mut file| file.write_all(own).and_then(|()| file.sync_all()));
    let checked = written.and_then(|()| fs::read(new)).map(|copy| {
        copy == own && payload::parse(&copy).is_ok_and(|read| read.sha256() == payload.sha256())
    });
    let problem = match checked {
        Ok(true) => return Ok(()),
        Ok(false) => "the copy does not match this file".to_owned(),
        Err(error) => error.to_string(),
    };
    let _ = fs::remove_file(new);
    Err(format!(
        "{} could not be written ({problem})",
        new.display()
    ))
}

/// Whether `folder` holds a switcher this program recognises.
#[must_use]
pub fn is_kept(folder: &Path) -> bool {
    fs::read(folder.join(SWITCHER)).is_ok_and(|bytes| payload::parse(&bytes).is_ok())
}

/// The sentence added to "Done" after a swap, from how keeping went.
#[must_use]
pub fn after_swap(folder: &Path, kept: &Switcher) -> String {
    match kept {
        Switcher::Kept => format!(
            "To switch back or forth at any time, open {SWITCHER} in {}.",
            folder.display()
        ),
        Switcher::LeftAlone => format!(
            "A file named {SWITCHER} was already there in {} and is not one of this program's, \
             so it was left alone and the switcher was not kept. To switch back, run this file \
             again.",
            folder.display()
        ),
        Switcher::Failed(why) => format!(
            "The switcher {SWITCHER} could not be kept in {}: {why}. The swap is done. To switch \
             back, run this file again.",
            folder.display()
        ),
    }
}

/// The sentence added to "Done" after switching back, when the kept
/// switcher is there: it holds this build (`payload`), or another, which
/// is then said.
#[must_use]
pub fn after_back(folder: &Path, payload: &Payload) -> Option<String> {
    let kept = payload::parse(&fs::read(folder.join(SWITCHER)).ok()?).ok()?;
    let line = if kept.sha256() == payload.sha256() {
        format!(
            "To use the new Gateway again, open {SWITCHER} in {}.",
            folder.display()
        )
    } else {
        let made = kept.made();
        format!(
            "To put a new Gateway in again, open {SWITCHER} in {} (it holds the build made on              {} {} {}).",
            folder.display(),
            made.day(),
            made.month(),
            made.year()
        )
    };
    Some(line)
}
