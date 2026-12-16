//! How a run ended, as the person sees it: the [`Outcome`], the line saying
//! which Gateway is in the Runvil folder now, and the
//! sentence naming the kept switcher.

use std::path::Path;

use crate::find::BACKUP;
use crate::messages::{self, Outcome};
use crate::payload::Payload;
use crate::swap::{self, InPlace, State};

/// A run's outcome with what is said around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How it ended.
    pub outcome: Outcome,
    /// "In use now:..." as the folder is after the run; none when no
    /// Runvil folder was found or its Gateway cannot be read.
    pub in_use: Option<String>,
    /// Where the kept switcher is, after a swap or a switch back.
    pub note: Option<String>,
}

impl Report {
    /// Whether it ended as asked.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.outcome.succeeded()
    }

    /// The text of the result box: the "In use now" line first.
    #[must_use]
    pub fn message(&self) -> String {
        let mut text = self.outcome.message();
        if let Some(note) = &self.note {
            text = format!("{text}\n\n{note}");
        }
        match &self.in_use {
            Some(line) => format!("{line}\n\n{text}"),
            None => text,
        }
    }
}

/// Which Gateway is in `state`'s folder, for the line every box starts with.
#[must_use]
pub fn in_use_line(state: State, build: &str) -> String {
    let which = match state.gateway {
        InPlace::Ours { same_build: true } => format!("the new Runvil Gateway {build}"),
        InPlace::Ours { same_build: false } => "another build of the new Runvil Gateway".to_owned(),
        InPlace::Workshops => "Workshop's own Gateway".to_owned(),
        InPlace::Nothing if state.backup => {
            format!("no Gateway (Workshop's own is kept as {BACKUP})")
        }
        InPlace::Nothing => "no Gateway".to_owned(),
    };
    format!("In use now: {which}.")
}

/// [`in_use_line`] for what `folder` holds now, as the run left it.
#[must_use]
pub fn in_use_now(folder: &Path, payload: &Payload) -> Option<String> {
    let state = swap::read_state(folder, payload).ok()?;
    Some(in_use_line(state, &messages::build_name(payload.made())))
}
