//! Finding the Runvil install (step 2): the first of a folder given on the
//! command line (dragging a folder onto the file), the folder the program
//! itself runs from (the kept switcher), the folder Workshop's installer
//! recorded in the registry (read only), and
//! `%LOCALAPPDATA%\Runvil`, that holds a Gateway.

use std::path::{Path, PathBuf};

use crate::paths::inside;

/// The Gateway Workshop starts from its own folder.
pub const GATEWAY: &str = "runvil-gateway.exe";

/// Workshop's own Gateway, kept.
pub const BACKUP: &str = "runvil-gateway.exe.original";

/// Workshop, which starts its Gateway again by itself.
pub const WORKSHOP: &str = "runvil-workshop.exe";

/// The copy of this program kept in the Runvil folder, so the person can
/// switch to the new Gateway or back to Workshop's own at any time.
pub const SWITCHER: &str = "Switch-Runvil-Gateway.exe";

/// The switcher while it is written and checked.
pub const SWITCHER_NEW: &str = "Switch-Runvil-Gateway.exe.new";

/// The new Gateway while it is written and checked.
pub const NEW: &str = "runvil-gateway.exe.new";

/// The folder Workshop's installer uses unless the person chose another,
/// under the local app-data folder.
pub const DEFAULT_FOLDER: &str = "Runvil";

/// The Gateway's and Workshop's folder in the user's folder,
/// copied before a swap if the person says yes (question 4).
pub const DOT_RUNVIL: &str = ".runvil";

/// Where to look, as the program worked it out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    /// A folder given on the command line.
    pub given: Option<PathBuf>,
    /// The folder this program runs from (the kept switcher's own folder);
    /// it counts only when Workshop is in it.
    pub program_folder: Option<PathBuf>,
    /// The folder Workshop's installer recorded in the registry.
    pub registry: Option<PathBuf>,
    /// The user's local app-data folder.
    pub local_app_data: Option<PathBuf>,
    /// Folders only an administrator can change (Program Files).
    pub program_files: Vec<PathBuf>,
    /// The `.runvil` folder in the user's folder, only ever read (to copy
    /// it beside itself).
    pub dot_runvil: Option<PathBuf>,
}

impl Environment {
    /// The folders Runvil could be in, in the order they are tried.
    #[must_use]
    pub fn candidates(&self) -> Vec<PathBuf> {
        let default = self
            .local_app_data
            .as_ref()
            .map(|folder| folder.join(DEFAULT_FOLDER));
        [
            self.given.clone(),
            self.program_folder.clone(),
            self.registry.clone(),
            default,
        ]
        .into_iter()
        .flatten()
        .filter(|folder| !folder.as_os_str().is_empty())
        .collect()
    }

    /// Every folder the program could use: the [`candidates`] and the
    /// `.runvil` folder (its copy goes beside it). The test safeguard
    /// judges each.
    ///
    /// [`candidates`]: Self::candidates
    #[must_use]
    pub fn places(&self) -> Vec<PathBuf> {
        let mut places = self.candidates();
        places.extend(
            self.dot_runvil
                .clone()
                .filter(|folder| !folder.as_os_str().is_empty()),
        );
        places
    }
}

/// Where Runvil is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// In this folder.
    At(PathBuf),
    /// Nowhere it looked.
    NotFound,
    /// The folder given is not a Runvil install.
    NotRunvil(PathBuf),
    /// In this folder, which only an administrator can change.
    NeedsAdmin(PathBuf),
}

/// The first candidate that is a Runvil install: a folder holding
/// `runvil-workshop.exe`, so a build folder or any other folder with a
/// stray `runvil-gateway.exe` is never taken for one. A folder given on
/// the command line that is not one stops the search.
#[must_use]
pub fn find(environment: &Environment) -> Found {
    if let Some(given) = environment
        .given
        .as_ref()
        .filter(|given| !given.as_os_str().is_empty())
        && !is_runvil(given)
    {
        return Found::NotRunvil(given.clone());
    }
    let Some(folder) = environment
        .candidates()
        .into_iter()
        .find(|folder| is_runvil(folder))
    else {
        return Found::NotFound;
    };
    if environment
        .program_files
        .iter()
        .any(|protected| inside(&folder, protected))
    {
        Found::NeedsAdmin(folder)
    } else {
        Found::At(folder)
    }
}

/// Whether `folder` is a Runvil install: Workshop is in it.
fn is_runvil(folder: &Path) -> bool {
    folder.join(WORKSHOP).is_file()
}
