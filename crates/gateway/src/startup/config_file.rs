//! Which settings file the Gateway uses (C-12.1): the first of `--config
//! <PATH>`; the `RUNVIL_GATEWAY_CONFIG` environment variable when it names
//! an existing file; `gateway.toml` beside the executable; `gateway.toml` in
//! the working folder; `<home>/.runvil/gateway.toml`. When none exists, the
//! first-run file is written at the last of these.
//!
//! A file named with `--config` is used even when it is missing, so the
//! start stops with the reason rather than quietly reading another file
//! (OVERNIGHT-DECISIONS.md 81). A relative `--config` or variable is read
//! from the working folder first, and then judged like any other path.
//!
//! No place on another computer, a device, a drive letter with no device
//! now (S-2.18) or another app's private folder (S-2.19) is looked at while
//! choosing. A `--config` or variable naming such a place is used unlooked
//! at, so [`read_settings`] stops the start with S-2.18's or S-2.19's
//! reason ([`settings::settings_file_place`]); a variable on a letter with
//! no device now names no file. A `gateway.toml` beside the program or in
//! the working folder in such a place is passed over, and the log names
//! each place passed over ([`passed_over_lines`]), never anything in it.
//! [`read_settings`] reads the file and writes the first-run files.

use crate::settings;
use crate::settings::profiles::Selection;
use crate::startup::StartError;
use crate::startup::places::Places;
use crate::startup::registry;
use crate::startup::registry::Registry;
use gateway_platform::{PathPolicy, Secrets, atomic_create_new};
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
/// The settings file's name everywhere but `--config` and the variable.
pub(crate) const FILE_NAME: &str = "gateway.toml";

/// The variable that may name the settings file (C-12.1).
pub(crate) const VARIABLE: &str = "RUNVIL_GATEWAY_CONFIG";

/// How the settings file was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// `--config <PATH>`.
    CommandLine,
    /// The `RUNVIL_GATEWAY_CONFIG` variable.
    Variable,
    /// `gateway.toml` beside the executable.
    BesideProgram,
    /// `gateway.toml` in the working folder.
    WorkingFolder,
    /// `<home>/.runvil/gateway.toml`, existing or to be written on first run.
    StateFolder,
}

/// The settings file chosen, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chosen {
    /// The file.
    pub(crate) path: PathBuf,
    /// How it was found.
    pub(crate) how: How,
    /// The places passed over before it without a look (S-2.18, S-2.19).
    pub(crate) passed_over: Vec<PathBuf>,
}

/// The log line for each place in `places`, passed over without a look
/// while choosing the settings file.
pub(crate) fn passed_over_lines(places: &[PathBuf]) -> Vec<String> {
    places
        .iter()
        .map(|place| {
            format!(
                "did not look for a settings file at {}: a place on another computer, a device, a drive with no device now or another app's private folder is never looked at",
                place.display()
            )
        })
        .collect()
}

/// Whether the settings file `path` is refused from its text: another
/// computer or a device (S-2.18), or another app's private folder (S-2.19).
fn refused_by_text(path: &Path) -> bool {
    PathPolicy::is_network_path(&path.to_string_lossy()) || PathPolicy::is_private(path)
}

/// Where to look, as the environment gives it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Candidates {
    /// `--config`'s value.
    pub(crate) command_line: Option<PathBuf>,
    /// `RUNVIL_GATEWAY_CONFIG`'s value (empty counts as not set).
    pub(crate) variable: Option<OsString>,
    /// The folder holding the executable.
    pub(crate) program_dir: Option<PathBuf>,
    /// The working folder.
    pub(crate) working_dir: Option<PathBuf>,
    /// `<home>/.runvil/gateway.toml`.
    pub(crate) default: PathBuf,
}

impl Candidates {
    /// Where to look, given `--config`'s value, the environment read
    /// through `var`, and the default file `default`.
    pub(crate) fn from_env(
        command_line: Option<PathBuf>,
        var: impl Fn(&str) -> Option<OsString>,
        default: PathBuf,
    ) -> Self {
        Self {
            command_line,
            variable: var(VARIABLE),
            program_dir: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf)),
            working_dir: std::env::current_dir().ok(),
            default,
        }
    }

    /// Chooses the file as the module says; `is_file` says whether a path
    /// names an existing file.
    pub(crate) fn choose(&self, is_file: impl Fn(&Path) -> bool) -> Chosen {
        let (found, passed_over) = self.look(is_file);
        let (path, how) = found.unwrap_or_else(|| (self.default.clone(), How::StateFolder));
        Chosen {
            path,
            how,
            passed_over,
        }
    }

    /// The file chosen before the default one: `--config`'s, or the first
    /// existing file of the others; `None` when only the default is left.
    pub(crate) fn found(&self, is_file: impl Fn(&Path) -> bool) -> Option<Chosen> {
        let (found, passed_over) = self.look(is_file);
        found.map(|(path, how)| Chosen {
            path,
            how,
            passed_over,
        })
    }

    /// The file chosen before the default one, if any, and the places
    /// passed over without a look.
    fn look(&self, is_file: impl Fn(&Path) -> bool) -> (Option<(PathBuf, How)>, Vec<PathBuf>) {
        let resolved = |path: PathBuf| match &self.working_dir {
            Some(folder) if path.is_relative() => folder.join(path),
            _ => path,
        };
        if let Some(path) = &self.command_line {
            return (Some((resolved(path.clone()), How::CommandLine)), Vec::new());
        }
        let variable = self
            .variable
            .as_ref()
            .filter(|value| !value.is_empty())
            .map(|value| resolved(PathBuf::from(value)));
        if let Some(path) = variable.as_ref().filter(|path| refused_by_text(path)) {
            return (Some((path.clone(), How::Variable)), Vec::new());
        }
        let mut passed_over = Vec::new();
        for (path, how) in [
            (variable, How::Variable),
            (
                self.program_dir.as_ref().map(|dir| dir.join(FILE_NAME)),
                How::BesideProgram,
            ),
            (
                self.working_dir.as_ref().map(|dir| dir.join(FILE_NAME)),
                How::WorkingFolder,
            ),
        ] {
            let Some(path) = path else { continue };
            if PathPolicy::untouchable(&path) || PathPolicy::is_private(&path) {
                passed_over.push(path);
            } else if is_file(&path) {
                return (Some((path, how)), passed_over);
            }
        }
        (None, passed_over)
    }
}
/// Reads the settings file (writing the first-run files when it is the
/// default one and missing, C-12.1), with the problems of the `.env` file
/// beside it (S-2.3; `main` loaded its variables already) and the keys
/// saved from the Settings page (S-2.13; a warning for each that must be
/// entered again, S-2.14), uses the Gateway's own key when the file has
/// none (S-2.15), hides every key from the log (S-3.15), logs each key
/// accepted with no effect (S-2.5), and gives
/// the places with the folders the settings place (S-2.16), which test
/// builds check first (R-41). The first-run file holds the speech models
/// unless the installer declined them, read from `registry` only then
/// (C-3.11).
pub(crate) fn read_settings(
    places: &Places,
    secrets: &Secrets,
    registry: &dyn Registry,
    pid: u32,
) -> Result<(settings::Settings, Places), StartError> {
    let path = &places.settings_file;
    let is_default = *path == places.state_dir.join(FILE_NAME);
    for line in passed_over_lines(&places.passed_over) {
        tracing::warn!("{line}");
    }
    tracing::info!("using the settings file {}", path.display());
    // S-2.18 and S-2.19, before the `.env` and the saved keys beside it are read.
    settings::settings_file_place(path)?;
    let store = settings::store::Store::new(places.secrets_file(), places.key_file());
    // An apply cut short by a stop is finished or undone before the file
    // is read (S-2.9, S-1.1 step 4).
    settings::apply::at_start(path, &store);
    let dot_env = settings::dot_env::read(&settings::dot_env::beside(path));
    // The saved keys (S-2.13), hidden from the log as soon as read (S-3.15);
    // those that must be entered again are named (S-2.14).
    // Keys staged without their staged settings file (a stop between the
    // two writes, S-2.7) are stale.
    if let Err(why) = settings::stage::files::drop_stale(path, &store) {
        tracing::warn!("{why}");
    }
    let saved = store.read();
    saved.hide(secrets);
    for warning in saved.warnings() {
        tracing::warn!("{warning}");
    }
    let (mut settings, created) = settings::load_or_create(
        path,
        &Places::first_run_temp(path, pid),
        is_default,
        &dot_env.problems,
        &|| first_run_speech(registry),
        &mut || settings::own_key(&store, &saved),
    )?;
    settings.fill_saved(saved);
    secrets.hide(settings.api_key.as_str());
    for key in settings.provider_keys() {
        secrets.hide(key);
    }
    for note in &settings.notes {
        tracing::info!("{note}");
    }
    if created {
        tracing::info!("wrote the first-run settings file {}", path.display());
        first_run_state(places, pid);
    }
    let settings_folder = path.parent().unwrap_or_else(|| Path::new(""));
    let places = places
        .clone()
        .with_folders(&settings.folders.placed(&places.home, settings_folder))
        .with_template_files(settings.template_files(&places.home));
    #[cfg(debug_assertions)]
    crate::startup::safeguard::System::current()
        .and_then(|system| crate::startup::safeguard::check(&places.all(), &system))
        .map_err(|refusal| StartError::Safeguard(refusal.to_string()))?;
    overlaps(&places, path)?;
    Ok((settings, places))
}

/// S-2.20: the program's own folders and the Hugging Face cache must not
/// overlap, a problem of the settings file `path` (S-2.4).
fn overlaps(places: &Places, path: &Path) -> Result<(), settings::SettingsError> {
    let problems = places.overlaps(&|name| std::env::var_os(name));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(settings::SettingsError::Invalid {
            path: path.to_path_buf(),
            problems: problems.into(),
        })
    }
}

/// The places with the folders the settings file places (S-2.16), for a
/// run that does not serve (the install command, S-1.6): the file is read
/// but never written, so a missing default file means the default folders
/// and no first-run file. Test builds check the places (R-41). The reason
/// when the file cannot be read or is refused.
pub(crate) fn places_without_serving(places: &Places) -> Result<Places, String> {
    let path = &places.settings_file;
    let is_default = *path == places.state_dir.join(FILE_NAME);
    for line in passed_over_lines(&places.passed_over) {
        tracing::warn!("{line}");
    }
    // S-2.18 and S-2.19, before the file is looked for.
    settings::settings_file_place(path).map_err(|error| error.to_string())?;
    let with_folders = if is_default && !path.exists() {
        places.clone()
    } else {
        let dot_env = settings::dot_env::read(&settings::dot_env::beside(path));
        let temp = Places::first_run_temp(path, std::process::id());
        // Nothing is written: a file with no key gets one that is never
        // saved, as this run does not serve.
        let (settings, _) = settings::load_or_create(
            path,
            &temp,
            false,
            &dot_env.problems,
            &|| settings::Speech::Included,
            &mut settings::unsaved_key,
        )
        .map_err(|error| error.to_string())?;
        let settings_folder = path.parent().unwrap_or_else(|| Path::new(""));
        places
            .clone()
            .with_folders(&settings.folders.placed(&places.home, settings_folder))
    };
    #[cfg(debug_assertions)]
    crate::startup::safeguard::System::current()
        .and_then(|system| crate::startup::safeguard::check(&with_folders.all(), &system))
        .map_err(|refusal| refusal.to_string())?;
    overlaps(&with_folders, path).map_err(|error| error.to_string())?;
    Ok(with_folders)
}

/// Chooses the profile (C-12.2, S-1.2; S-1.1 step 4): `flag`
/// (`--profile`), then `RUNVIL_PROFILE`, then the saved selection beside
/// the settings file, read only when neither is given. Logs which, and any
/// warning; a flag or variable naming no defined profile is the start's
/// failure.
pub(crate) fn choose_profile(
    settings: &settings::Settings,
    places: &Places,
    flag: Option<&str>,
) -> Result<Option<String>, String> {
    use settings::profiles::{self, VARIABLE};
    let state_file = places.state_file();
    let variable = std::env::var(VARIABLE).ok().filter(|name| !name.is_empty());
    let typed = flag
        .map(|_| "--profile")
        .or_else(|| variable.as_ref().map(|_| VARIABLE));
    let saved = if typed.is_some() {
        profiles::Saved::Absent
    } else {
        profiles::read_saved(&state_file)
    };
    let choice = profiles::choose(
        &settings.profiles,
        flag,
        variable.as_deref(),
        saved,
        &state_file,
    )?;
    if let Some(warning) = &choice.warning {
        tracing::warn!("{warning}");
    }
    match (&choice.profile, typed) {
        (Some(name), Some(from)) => tracing::info!("profile \"{name}\" (from {from})"),
        (Some(name), None) => tracing::info!("profile \"{name}\" (from {})", state_file.display()),
        (None, _) => tracing::info!("no profile: no model loads at start"),
    }
    Ok(choice.profile)
}

/// The profile chosen at start ([`choose_profile`]) as the routes keep it
/// (C-7.1 to C-7.3), and the local models it loads at start (S-1.2).
pub(crate) fn selection(
    settings: &settings::Settings,
    places: &Places,
    flag: Option<&str>,
) -> Result<(Arc<Selection>, Vec<String>), StartError> {
    let running = choose_profile(settings, places, flag).map_err(StartError::Profile)?;
    let start_up_models = settings.start_up_models(running.as_deref());
    let state_file = places.state_file();
    let selection = Selection::new(&settings.profiles, running, state_file);
    Ok((Arc::new(selection), start_up_models))
}

/// What the settings routes read (S-2.3, S-2.6): the settings file, and
/// the settings in effect as `settings` and `places` give them at start-up,
/// with the scan folders in use `scan_dirs` (as the library has them);
/// keys an apply saves join `secrets` (S-3.15).
pub(crate) fn view(
    settings: &settings::Settings,
    places: &Places,
    scan_dirs: &[crate::library::disk::scan::ScanDir],
    secrets: &Secrets,
) -> settings::view::View {
    let var = |name: &str| std::env::var(name).ok();
    let report_places = settings::view::report::Places {
        home: places.home.clone(),
        state_dir: places.state_dir.clone(),
        cache_dir: places
            .llama_dir
            .parent()
            .unwrap_or(&places.state_dir)
            .to_path_buf(),
        hf_cache: places.hf_cache.clone(),
        scan_dirs: scan_dirs.to_vec(),
    };
    let report = settings::view::Report::at_start(
        &report_places.start(settings, (&var, &|name| std::env::var_os(name))),
    );
    // The places before any settings, for S-2.20's check of a staged edit.
    let mut bare = places.clone();
    bare.hf_cache =
        crate::startup::places::default_hf_cache(&places.home, &|name| std::env::var_os(name));
    let view = settings::view::View::new(&places.settings_file)
        .with_report(report, report_places)
        .with_staging(settings::view::Staging {
            store: settings::store::Store::new(places.secrets_file(), places.key_file()),
            state_file: places.state_file(),
            places: bare,
            live: std::sync::Arc::new(settings::live::Live::new(settings.clone())),
            secrets: secrets.clone(),
            change_log: std::sync::Arc::new(settings::change_log::ChangeLog::new(
                places.config_log(),
            )),
        });
    // A hand edit while the Gateway was stopped (E-1.19).
    view.notice_hand_edits();
    view
}

/// The installer's speech choice for the first-run file (C-3.11), logged.
fn first_run_speech(registry: &dyn Registry) -> settings::Speech {
    let speech = registry::installer_speech(registry);
    if speech == settings::Speech::Declined {
        tracing::info!(
            "the installer declined speech ({} = 0): the first-run file has no speech models",
            registry::INSTALL_STT
        );
    }
    speech
}

/// Writes the first-run profile selection, `default`, beside the first-run
/// settings file (C-12.1, C-12.2), never replacing one that is there. A
/// failure is only logged: an absent file means "no profile".
fn first_run_state(places: &Places, pid: u32) {
    let path = places.state_file();
    let text = settings::first_run_state_text();
    match atomic_create_new(&path, &Places::first_run_temp(&path, pid), text.as_bytes()) {
        Ok(true) => tracing::info!("wrote the first-run profile selection {}", path.display()),
        Ok(false) => {}
        Err(error) => tracing::warn!("cannot write {}: {error}", path.display()),
    }
}

#[cfg(test)]
#[path = "config_file-tests.rs"]
mod tests;
