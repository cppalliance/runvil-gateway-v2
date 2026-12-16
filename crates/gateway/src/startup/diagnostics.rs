//! The `diagnostics` report: where the Gateway keeps its
//! files, whether each is there, whether a Gateway runs now, and the
//! version, as JSON for people, printed before anything else happens.
//!
//! It is read-only: it never serves, rotates or writes a log, reads the
//! settings file's contents or the `.env` file, or makes anything. It only
//! asks whether files exist and, when `gateway.json` is there, whether the
//! Gateway it names answers `/health`, so it never prints a key. A
//! Gateway runs when its `gateway.json` is live, as a second launch judges
//! it: the instance lock is not taken, since that could make a
//! Gateway starting at the same moment wait. With no home folder (the old
//! bug runvil-gateway#2) every place under it is `null`, and the settings
//! file is the one `--config`, `RUNVIL_GATEWAY_CONFIG` or a `gateway.toml`
//! beside the program or in the working folder names, else `null`.

use crate::startup::config_file::Candidates;
use crate::startup::places::Places;
use gateway_platform::{KEPT_LOGS, PathPolicy, live_elsewhere};
use serde::Serialize;
use std::ffi::OsString;
use std::fmt;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
/// The report, its fields in the spec's order.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub(in crate::startup) struct Report {
    /// `<home>/.runvil`, or `None` with no home folder.
    state_dir: Option<String>,
    /// The settings file C-12.1 would use.
    config: Spot,
    /// `gateway.log` and its rotated copies.
    logs: Logs,
    /// `gateway.json`.
    connection_file: Spot,
    /// Whether a Gateway runs now.
    running: bool,
    /// The version, as `--version` prints it without the program's name.
    version: &'static str,
}

/// A file's place, and whether it is there.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct Spot {
    /// Where, or `None` when it cannot be worked out.
    path: Option<String>,
    /// Whether it is there; `false` when it cannot be looked at.
    exists: bool,
}

/// The log files.
#[derive(Debug, Serialize, PartialEq, Eq)]
struct Logs {
    /// `gateway.log`.
    current: Spot,
    /// `gateway.log.1` to `gateway.log.5`.
    retained: Vec<Spot>,
}

/// What the report is made from.
pub(in crate::startup) struct Facts<'a> {
    /// The places, the settings file chosen; `None` with no home folder.
    pub(in crate::startup) places: Option<&'a Places>,
    /// With no home folder, the settings file found without it.
    pub(in crate::startup) config_without_home: Option<PathBuf>,
    /// Whether a path exists.
    pub(in crate::startup) exists: &'a dyn Fn(&Path) -> bool,
    /// Whether a Gateway runs, given its `gateway.json`.
    pub(in crate::startup) running: &'a dyn Fn(&Path) -> bool,
}

impl fmt::Debug for Facts<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Facts")
            .field("places", &self.places)
            .field("config_without_home", &self.config_without_home)
            .finish_non_exhaustive()
    }
}

/// The report `facts` give.
pub(in crate::startup) fn report(facts: &Facts<'_>) -> Report {
    let spot = |path: Option<&Path>| Spot {
        path: path.map(|path| path.display().to_string()),
        exists: path.is_some_and(|path| (facts.exists)(path)),
    };
    let places = facts.places;
    let config = places.map_or(facts.config_without_home.as_deref(), |places| {
        Some(places.settings_file.as_path())
    });
    let rotated: Vec<Option<PathBuf>> = (1..=KEPT_LOGS)
        .map(|n| places.map(|places| places.rotated_log(n)))
        .collect();
    Report {
        state_dir: places.map(|places| places.state_dir.display().to_string()),
        config: spot(config),
        logs: Logs {
            current: spot(places.map(|places| places.log_file.as_path())),
            retained: rotated.iter().map(|path| spot(path.as_deref())).collect(),
        },
        connection_file: spot(places.map(|places| places.discovery_file.as_path())),
        running: places.is_some_and(|places| (facts.running)(&places.discovery_file)),
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// With no home folder, the settings file C-12.1 would use: the one
/// `--config` names, else the first existing one of the others; `None`
/// when only the first-run place, under the home folder, is left.
pub(crate) fn config_without_home(
    command_line: Option<PathBuf>,
    var: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    Candidates::from_env(command_line, var, PathBuf::new())
        .found(Path::is_file)
        .map(|chosen| chosen.path)
}

/// Prints the report for `places` (or, with no home folder, for the
/// settings file `config_without_home`) on standard output. A failure to
/// print is ignored: there is nowhere else to say it, and the report is
/// read-only (S-1.27 has no errors).
pub(crate) fn print(places: Option<&Places>, config_without_home: Option<PathBuf>) {
    let own_pid = std::process::id();
    let facts = Facts {
        places,
        config_without_home,
        exists: &there,
        running: &|file| live_elsewhere(file, own_pid).is_some(),
    };
    let text = serde_json::to_string_pretty(&report(&facts)).unwrap_or_default();
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

/// Whether `path` is there. A path on another computer, a device or a
/// drive letter with no device now is never looked at: not there.
fn there(path: &Path) -> bool {
    !PathPolicy::untouchable(path) && path.try_exists().unwrap_or(false)
}

#[cfg(test)]
#[path = "diagnostics-tests.rs"]
mod tests;
