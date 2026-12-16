//! Switching back: Workshop's own
//! Gateway, kept as `runvil-gateway.exe.original`, becomes
//! `runvil-gateway.exe` again.
//!
//! The same rules as the swap: right before the first rename the folder is
//! read again and checked for running programs once more; the new Gateway
//! is first set aside under a dated name, then the backup is renamed back,
//! each with a move that never replaces a file; a failed move undoes the
//! ones before it. Only a file carrying the new Gateway's mark is ever
//! removed, so Workshop's own is never deleted. Stopped half-way, every file
//! is still under one of its names, and running the installer again offers
//! to finish (no Gateway with the backup kept: put it back).

use std::fs;
use std::path::Path;

use super::{InPlace, Move, State, Stopped, apply, aside, check_again};
use crate::find::{BACKUP, GATEWAY};
use crate::payload::{Payload, carries_mark};

/// Puts Workshop's own Gateway back in `folder`, removing the new one in
/// place, if any. `state` is the folder as read before the questions;
/// `stamp` names the new Gateway while it is set aside.
///
/// # Errors
///
/// [`Stopped`]: no backup, Workshop's own already in place, the folder
/// changed, a program is running, or a step failed.
pub fn switch_back(
    folder: &Path,
    payload: &Payload,
    state: State,
    stamp: &str,
) -> Result<(), Stopped> {
    if !state.backup {
        return Err(Stopped::Failed(format!(
            "Workshop's own Gateway was not kept in {}, so there is nothing to put back. \
             Reinstall Runvil to get it back. Nothing was changed.",
            folder.display()
        )));
    }
    if state.gateway == InPlace::Workshops {
        return Err(Stopped::Failed(format!(
            "the Gateway in {} is Workshop's own already. Nothing was changed.",
            folder.display()
        )));
    }
    check_again(folder, payload, state)?;
    let gateway = folder.join(GATEWAY);
    let backup = folder.join(BACKUP);
    let mut moves = Vec::new();
    let mut set_aside = None;
    if matches!(state.gateway, InPlace::Ours { .. }) {
        let earlier = aside(&gateway, stamp).map_err(|error| {
            Stopped::Failed(format!(
                "{} cannot be kept under another name ({error}). Nothing was changed.",
                gateway.display()
            ))
        })?;
        moves.push(Move::new(&gateway, &earlier));
        set_aside = Some(earlier);
    }
    moves.push(Move::new(&backup, &gateway));
    apply(&moves).map_err(|failure| Stopped::Failed(failure.sentence()))?;
    // Only a file carrying the new Gateway's mark is ever removed.
    if let Some(earlier) = set_aside
        && fs::read(&earlier).is_ok_and(|bytes| carries_mark(&bytes))
    {
        let _ = fs::remove_file(&earlier);
    }
    Ok(())
}
