//! Profiles and the saved selection (C-7.1 to C-7.3, C-12.2, S-1.2,
//! S-10.26).
//!
//! A profile is the set of models loaded at start-up. At start the profile
//! comes from `--profile`, then `RUNVIL_PROFILE`, then the saved selection
//! in `<config stem>.state.toml` beside the settings file ([`choose`]); the
//! flag and the variable never write the file. Either naming no defined
//! profile stops the start; a saved selection naming one, or a file that cannot be
//! read, gives a warning and no profile. An absent file means no profile.
//!
//! While serving, [`Selection`] answers the profile routes: the defined
//! names in the file's order, the running profile, and the switch, which
//! saves the selection (written whole to a temporary file, then renamed
//! over the old one, [`gateway_platform::atomic_replace_private`], S-2.33) or deletes the file for "no profile", and
//! loads or unloads nothing (S-10.26).

use gateway_platform::{PlatformError, atomic_replace_private};
use serde::Deserialize;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
/// The variable that chooses the profile for one run (C-12.2).
pub(crate) const VARIABLE: &str = "RUNVIL_PROFILE";

/// One `[[profile]]` as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Profile {
    /// Its name.
    pub(crate) name: String,
    /// The models it loads at start, in order.
    #[serde(default)]
    pub(crate) models: Vec<String>,
}

/// What the saved selection file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Saved {
    /// There is no file: no profile.
    Absent,
    /// `active_profile = "<name>"`.
    Named(String),
    /// A file that cannot be used, and why.
    Unreadable(String),
}

/// The saved selection in the file `path` (C-12.2).
pub(crate) fn read_saved(path: &Path) -> Saved {
    match fs::read_to_string(path) {
        Ok(text) => parse_saved(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Saved::Absent,
        Err(error) => Saved::Unreadable(format!("it cannot be read: {error}")),
    }
}

/// The saved selection in a file holding `text`: its one key,
/// `active_profile`; other keys are ignored.
pub(crate) fn parse_saved(text: &str) -> Saved {
    match toml::from_str::<toml::Table>(text) {
        Ok(table) => match table.get("active_profile") {
            Some(toml::Value::String(name)) => Saved::Named(name.clone()),
            Some(_) => Saved::Unreadable("its active_profile is not text".to_owned()),
            None => Saved::Unreadable("it has no active_profile".to_owned()),
        },
        Err(error) => Saved::Unreadable(format!("it is not TOML: {}", error.message().trim())),
    }
}

/// The profile chosen at start, and a warning for the log.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// The running profile's name, or `None` for no profile.
    pub(crate) profile: Option<String>,
    /// Why a saved selection was not used, when it was not.
    pub(crate) warning: Option<String>,
}

/// `text` with each control character written as `\uXXXX`, so a message
/// holding it stays on one line (C-11.1).
fn one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            // Writing to a `String` cannot fail.
            let _ = write!(line, "\\u{:04X}", u32::from(c));
        } else {
            line.push(c);
        }
    }
    line
}

/// `profiles`' names, or `none`.
fn listed<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    if names.is_empty() {
        "none".to_owned()
    } else {
        names
            .into_iter()
            .map(one_line)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Chooses the profile at start (C-12.2, S-1.2): `flag` (`--profile`, as
/// typed), then `variable` (`RUNVIL_PROFILE`, empty counts as not set),
/// then `saved`, read from `state_file`. A flag or variable naming no
/// profile in `defined` is the start's failure, with S-1.2's message.
pub(crate) fn choose(
    defined: &[Profile],
    flag: Option<&str>,
    variable: Option<&str>,
    saved: Saved,
    state_file: &Path,
) -> Result<Choice, String> {
    let is_defined = |name: &str| defined.iter().any(|profile| profile.name == name);
    let names = || listed(defined.iter().map(|profile| profile.name.as_str()));
    let typed = flag.map(|name| (name, "--profile")).or_else(|| {
        variable
            .filter(|name| !name.is_empty())
            .map(|name| (name, VARIABLE))
    });
    if let Some((name, from)) = typed {
        return if is_defined(name) {
            Ok(Choice {
                profile: Some(name.to_owned()),
                warning: None,
            })
        } else {
            Err(format!(
                "profile {} (from {from}) is not defined; defined profiles: {}",
                toml_string(name),
                names()
            ))
        };
    }
    let none = |warning: String| Choice {
        profile: None,
        warning: Some(warning),
    };
    Ok(match saved {
        Saved::Absent => Choice {
            profile: None,
            warning: None,
        },
        Saved::Named(name) if is_defined(&name) => Choice {
            profile: Some(name),
            warning: None,
        },
        Saved::Named(name) => none(format!(
            "the saved profile selection {} names the profile {}, which is not defined (defined profiles: {}); starting with no profile",
            state_file.display(),
            toml_string(&name),
            names()
        )),
        Saved::Unreadable(why) => none(format!(
            "cannot use the saved profile selection {}: {}; starting with no profile",
            state_file.display(),
            one_line(&why)
        )),
    })
}

/// Why a profile name is malformed, if it is: the name rules of S-2.5
/// (OVERNIGHT-DECISIONS.md 91).
fn name_fault(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("the name is empty")
    } else if name.trim() != name {
        Some("the name has spaces around it")
    } else if name == "." || name == ".." {
        Some("the name cannot be . or ..")
    } else if name.contains(['/', '\\']) {
        Some("the name cannot hold / or \\")
    } else {
        None
    }
}

/// `text` as a TOML basic string, quotes included.
pub(crate) fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            c if c.is_control() => {
                // Writing to a `String` cannot fail.
                let _ = write!(quoted, "\\u{:04X}", u32::from(c));
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// A switch's outcome (C-7.3).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Switched {
    /// The selection now saved, or `None` for no profile.
    pub(crate) profile: Option<String>,
    /// Whether it differs from the running profile.
    pub(crate) restart_required: bool,
}

/// Why a switch was refused (C-7.3); each changes nothing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SwitchError {
    /// The name breaks the name rules (400 `switch_failed`).
    Malformed(String),
    /// No profile has that name (404 `profile_not_found`).
    Undefined(String),
    /// The selection could not be saved; the reason has the file's path.
    Write(String),
}

/// The profiles while serving: the defined names, the running profile and
/// the saved selection.
#[derive(Debug)]
pub(crate) struct Selection {
    /// The defined names, replaced at apply (S-2.9, C-7.3).
    names: std::sync::RwLock<Vec<String>>,
    running: Option<String>,
    /// The running profile's `models`, as they were at start (S-2.9).
    running_models: Option<Vec<String>>,
    state_file: PathBuf,
    /// Held while the file is written, so switches are saved one at a time.
    writing: Mutex<()>,
}

impl Selection {
    /// The profiles `defined`, with `running` chosen at start, saved in
    /// `state_file` (written safely, S-2.33).
    pub(crate) fn new(defined: &[Profile], running: Option<String>, state_file: PathBuf) -> Self {
        let running_models = defined
            .iter()
            .find(|profile| Some(&profile.name) == running.as_ref())
            .map(|profile| profile.models.clone());
        Self {
            names: std::sync::RwLock::new(
                defined.iter().map(|profile| profile.name.clone()).collect(),
            ),
            running,
            running_models,
            state_file,
            writing: Mutex::new(()),
        }
    }

    /// Every defined profile's name, in the settings file's order (C-7.1).
    pub(crate) fn names(&self) -> Vec<String> {
        self.names
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The profiles an apply defined (S-2.9): any of them can be switched
    /// to (C-7.3); the running profile stays as it is until the next start.
    pub(crate) fn set_defined(&self, defined: &[Profile]) {
        *self.names.write().unwrap_or_else(PoisonError::into_inner) =
            defined.iter().map(|profile| profile.name.clone()).collect();
    }

    /// The running profile's name, or `None` (C-7.2).
    pub(crate) fn running(&self) -> Option<&str> {
        self.running.as_deref()
    }

    /// The running profile's `models` list as it was at start, or `None`
    /// with no profile (`model_allowlist`, S-10.24).
    pub(crate) fn allowlist(&self) -> Option<&[String]> {
        self.running_models.as_deref()
    }

    /// Saves `wanted` as the selection, or deletes the file for `None`
    /// (C-7.3, C-12.2). Loads and unloads nothing (S-10.26).
    pub(crate) fn switch(&self, wanted: Option<&str>) -> Result<Switched, SwitchError> {
        if let Some(name) = wanted {
            if let Some(fault) = name_fault(name) {
                return Err(SwitchError::Malformed(format!(
                    "invalid profile name {}: {fault}",
                    toml_string(name)
                )));
            }
            let names = self.names();
            if !names.iter().any(|defined| defined == name) {
                return Err(SwitchError::Undefined(format!(
                    "profile {} is not defined; defined profiles: {}",
                    toml_string(name),
                    listed(names.iter().map(String::as_str))
                )));
            }
        }
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        self.save(wanted).map_err(|error| {
            SwitchError::Write(format!(
                "cannot save the profile selection {}: {error}",
                self.state_file.display()
            ))
        })?;
        Ok(Switched {
            profile: wanted.map(str::to_owned),
            restart_required: wanted != self.running(),
        })
    }

    /// Writes the file for `name` whole, then renames it into place
    /// (S-2.33); for `None`, deletes it.
    fn save(&self, name: Option<&str>) -> io::Result<()> {
        let Some(name) = name else {
            return match fs::remove_file(&self.state_file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        };
        let text = format!("active_profile = {}\n", toml_string(name));
        atomic_replace_private(&self.state_file, text.as_bytes()).map_err(PlatformError::into_io)
    }
}

#[cfg(test)]
#[path = "profiles-tests.rs"]
mod tests;
