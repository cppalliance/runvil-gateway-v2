//! Reading the settings through the Gateway (feature 26, part 26b):
//! `GET /admin/env` (S-2.3) lists the variables the settings use by name
//! only, and `GET /admin/config` (S-2.6) answers the settings file as it
//! is on disk (`config`) with every setting's entry (`entries`): the
//! value in effect, where it comes from (S-2.2), when a change takes effect
//! and whether it can be changed through the Gateway (S-2.11). Secrets are
//! shown only as `"***"`, a `status` and a `hint` (S-2.12, `secrets`);
//! the routes are in `view/routes.rs`.

pub(crate) mod entries;
pub(crate) mod report;

pub(crate) use self::report::Report;
use crate::settings::live::Edits;
use crate::settings::revision;
use crate::settings::revision::Start;
use crate::settings::store::Store;
use crate::startup::places::Places;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
/// The settings file as written at start-up, before its `${NAME}`
/// references were resolved. It may hold keys, so `Debug` never shows it.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Written(toml::Table);

impl Written {
    /// The file `table`, as written.
    pub(crate) fn new(table: toml::Table) -> Self {
        Self(table)
    }

    /// The table.
    pub(crate) fn table(&self) -> &toml::Table {
        &self.0
    }
}

impl fmt::Debug for Written {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Written(<the settings file as written>)")
    }
}

/// What the settings routes read: the settings file in use (C-12.1), and
/// what the settings in effect were at start-up.
#[derive(Debug)]
pub(crate) struct View {
    /// The settings file; `.env` is beside it (S-2.3).
    settings_file: PathBuf,
    /// The settings in effect (S-2.6), worked out at start-up and again at
    /// each apply (S-2.9).
    report: RwLock<Report>,
    /// What the report is worked out from besides the settings.
    rebuild: Option<self::report::Places>,
    /// What staging an edit needs (S-2.7); `None` only in tests of other
    /// routes.
    staging: Option<Staging>,
    /// Staging, reviewing, reverting and applying run one at a time
    /// (S-2.9).
    edits: Edits,
    /// Picked at start, so the revision moves at every start (E-1.1).
    start: Start,
}

/// What staging, reviewing, reverting and applying an edit read besides
/// the settings file (S-2.7 to S-2.10).
#[derive(Debug, Clone)]
pub(crate) struct Staging {
    /// The saved keys.
    pub(crate) store: Store,
    /// `gateway.state.toml`, the saved profile selection (C-12.2).
    pub(crate) state_file: PathBuf,
    /// The places as the environment gives them, before any settings (for
    /// S-2.20's overlaps).
    pub(crate) places: Places,
    /// The settings in effect, the file as written among them: what runs.
    pub(crate) live: Arc<crate::settings::live::Live>,
    /// The log's hidden values: keys applied join them (S-3.15).
    pub(crate) secrets: gateway_platform::Secrets,
    /// The change log (E-1.19).
    pub(crate) change_log: Arc<crate::settings::change_log::ChangeLog>,
}

impl View {
    /// The routes' view of `settings_file`, with no settings in effect
    /// known (for tests of other routes).
    pub(crate) fn new(settings_file: &Path) -> Self {
        Self {
            settings_file: settings_file.to_path_buf(),
            report: RwLock::new(Report::default()),
            rebuild: None,
            staging: None,
            edits: Edits::default(),
            start: Start::new(),
        }
    }

    /// This view, able to stage, review, revert and apply edits with
    /// `staging`.
    #[must_use]
    pub(crate) fn with_staging(mut self, staging: Staging) -> Self {
        self.staging = Some(staging);
        self
    }

    /// What staging needs, when set up.
    pub(crate) fn staging(&self) -> Option<&Staging> {
        self.staging.as_ref()
    }

    /// The lock of the settings edits.
    pub(crate) fn edits(&self) -> &Edits {
        &self.edits
    }

    /// This view, with `report` as the settings in effect, worked out
    /// with `places`.
    #[must_use]
    pub(crate) fn with_report(mut self, report: Report, places: self::report::Places) -> Self {
        self.report = RwLock::new(report);
        self.rebuild = Some(places);
        self
    }

    /// Works the report out again for the settings in effect `settings`
    /// after an apply (S-2.9), with the scan folders now in use
    /// `scan_dirs` (S-19.15): what waits for the next start keeps its
    /// entry as it was.
    pub(crate) fn applied(
        &self,
        settings: &crate::settings::Settings,
        scan_dirs: &[crate::library::disk::scan::ScanDir],
    ) {
        let Some(places) = &self.rebuild else {
            return;
        };
        let places = self::report::Places {
            scan_dirs: scan_dirs.to_vec(),
            ..places.clone()
        };
        let var = |name: &str| std::env::var(name).ok();
        let fresh =
            Report::at_start(&places.start(settings, (&var, &|name| std::env::var_os(name))));
        let mut report = self.report.write().unwrap_or_else(PoisonError::into_inner);
        *report = fresh.kept_from(&report);
    }

    /// The configuration's revision now (E-1.1); it reads the files, so
    /// it is called from blocking work.
    pub(crate) fn revision(&self) -> String {
        let store = self.staging.as_ref().map(|staging| &staging.store);
        revision::of(&self.start, &revision::files(&self.settings_file, store))
    }

    /// Logs a hand edit of the settings file when it differs from the
    /// change log's newest entry (E-1.19). Called at start and, holding the
    /// edit lock, by the configuration routes, so an apply's own write is
    /// never taken for one.
    pub(crate) fn notice_hand_edits(&self) {
        if let Some(staging) = &self.staging {
            staging
                .change_log
                .notice(&self.settings_file, &|| self.revision());
        }
    }

    /// Logs `action` by `by` with the rows `changes`, at the revision now
    /// (E-1.19); called holding the edit lock.
    pub(crate) fn log_change(
        &self,
        action: crate::settings::change_log::Action,
        by: &crate::settings::stage::review::By,
        changes: &[crate::settings::stage::review::Change],
    ) {
        if let Some(staging) = &self.staging {
            let entry = crate::settings::change_log::Entry {
                action,
                by: crate::settings::change_log::Author::of(by),
                revision: self.revision(),
                changes,
                key: None,
            };
            staging.change_log.add(&self.settings_file, &entry);
        }
    }

    /// Logs a named key made or revoked (`action`) by `by`, at the
    /// revision now (E-1.19).
    pub(crate) fn log_key(
        &self,
        action: crate::settings::change_log::Action,
        by: &crate::settings::stage::review::By,
        key: crate::settings::change_log::KeyFacts,
    ) {
        if let Some(staging) = &self.staging {
            let entry = crate::settings::change_log::Entry {
                action,
                by: crate::settings::change_log::Author::of(by),
                revision: self.revision(),
                changes: &[],
                key: Some(key),
            };
            staging.change_log.add_key(&entry);
        }
    }

    /// The settings file.
    pub(crate) fn settings_file(&self) -> &Path {
        &self.settings_file
    }

    /// The settings in effect.
    pub(crate) fn report(&self) -> Report {
        self.report
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

use crate::settings::store::HF_TOKEN;
use crate::settings::store::OWN_KEY;
use serde_json::Map;
use serde_json::Value;
use toml::Table;
use toml::Value as Toml;
/// The setting of the web search's key (S-23.8).
const SEARCH_KEY: &str = "tools.web_search.api_key";

/// The settings file at `settings_file` as JSON, with `saved` naming the
/// settings that have a key saved from the Settings page; or why it cannot
/// be read, for the log (never a value from the file).
pub(crate) fn read(settings_file: &Path, saved: &[String]) -> Result<Map<String, Value>, String> {
    let (_, table) = read_text(settings_file)?;
    let mut json = object(&table, &|text| text.to_owned());
    add_saved(&mut json, saved);
    Ok(json)
}

/// The settings file at `settings_file` as it is on disk now: its text and
/// its table; or why it cannot be read, for the log (never a value from
/// the file). One on another computer, a device or in another app's
/// private folder is never read, nor one over 1 MiB.
pub(crate) fn read_text(settings_file: &Path) -> Result<(String, Table), String> {
    crate::settings::settings_file_place(settings_file).map_err(|refused| refused.to_string())?;
    let text = gateway_platform::PathPolicy::read_capped(settings_file)
        .map_err(|error| format!("cannot read it: {error}"))?;
    let table: Table = text
        .parse()
        .map_err(|error: toml::de::Error| match error.span() {
            Some(span) => {
                let line = text
                    .get(..span.start)
                    .unwrap_or(&text)
                    .matches('\n')
                    .count()
                    + 1;
                format!("it is not valid TOML (line {line})")
            }
            None => "it is not valid TOML".to_owned(),
        })?;
    Ok((text, table))
}

/// How the values of `[[endpoint]] headers` and a model's `env` are
/// given (OVERNIGHT-DECISIONS.md 397).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Values {
    /// As keys are shown ([`shown`]): what every answer gives.
    Hidden,
    /// As written, for comparing two files (the review's rows hide them,
    /// a staged edit's `"***"` are worked out before).
    Written,
}

/// Whether `key` holds a table whose values are keys: `[[endpoint]]
/// headers` and a model's `env` (OVERNIGHT-DECISIONS.md 397), wherever
/// they are, as with `api_key` and `token`.
pub(crate) fn holds_keys(key: &str) -> bool {
    matches!(key, "headers" | "env")
}

/// `table` as a JSON object, its texts shown through `text`. Every value
/// of a key named `api_key` or `token`, and of a table named `headers`
/// or `env`, wherever it is, is shown as a secret ([`shown`]), so even a
/// file changed by hand into another shape never shows a key.
pub(crate) fn object(table: &Table, text: &dyn Fn(&str) -> String) -> Map<String, Value> {
    object_as(table, text, Values::Hidden)
}

/// [`object`], with the values of `headers` and `env` given as `values`
/// says.
pub(crate) fn object_as(
    table: &Table,
    text: &dyn Fn(&str) -> String,
    values: Values,
) -> Map<String, Value> {
    table
        .iter()
        .map(|(key, value)| {
            let shown = if matches!(key.as_str(), "api_key" | "token") {
                shown(value)
            } else if values == Values::Hidden && holds_keys(key) {
                hidden(value)
            } else {
                json_as(value, text, values)
            };
            (key.clone(), shown)
        })
        .collect()
}

/// A table of keys (`headers`, `env`) as shown: each value as a secret
/// ([`shown`]), its names as written; anything but a table as a secret.
pub(crate) fn hidden(value: &Toml) -> Value {
    match value {
        Toml::Table(table) => Value::Object(
            table
                .iter()
                .map(|(name, value)| (name.clone(), shown(value)))
                .collect(),
        ),
        other => shown(other),
    }
}

/// `value` as JSON, its texts shown through `text`. A number JSON cannot
/// hold (not finite) is given as text.
pub(crate) fn json(value: &Toml, text: &dyn Fn(&str) -> String) -> Value {
    json_as(value, text, Values::Hidden)
}

/// [`json`], with the values of `headers` and `env` given as `values`
/// says.
pub(crate) fn json_as(value: &Toml, text: &dyn Fn(&str) -> String, values: Values) -> Value {
    match value {
        Toml::String(written) => Value::String(text(written)),
        Toml::Integer(number) => Value::from(*number),
        Toml::Float(number) => serde_json::Number::from_f64(*number)
            .map_or_else(|| Value::String(number.to_string()), Value::Number),
        Toml::Boolean(switch) => Value::Bool(*switch),
        Toml::Datetime(when) => Value::String(when.to_string()),
        Toml::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| json_as(item, text, values))
                .collect(),
        ),
        Toml::Table(table) => Value::Object(object_as(table, text, values)),
    }
}

/// How an entry of an array of tables is named in a setting's name: its
/// `id`, else its `name`, else its place from 1 (as `GET /admin/env`
/// names them).
pub(crate) fn label(id: Option<&str>, name: Option<&str>, index: usize) -> String {
    id.or(name)
        .map_or_else(|| (index + 1).to_string(), str::to_owned)
}

/// Shows each key of `saved` as `"***"` where `json` has none.
fn add_saved(json: &mut Map<String, Value>, saved: &[String]) {
    let saved: Vec<(String, String)> = saved
        .iter()
        .map(|setting| (setting.clone(), STARS.to_owned()))
        .collect();
    add_saved_as(json, &saved);
}

/// Shows each saved key of `saved` (its setting, and the text shown for
/// it) where `json` has none: the Hugging Face token in `[hf]` (made
/// when missing), the web search's key in `[tools.web_search]` when that
/// section is there, and a connection's key in its `[[endpoint]]` entry
/// when it is there. The Gateway's own key is never shown.
pub(crate) fn add_saved_as(json: &mut Map<String, Value>, saved: &[(String, String)]) {
    for (setting, text) in saved {
        let stars = || Value::String(text.clone());
        if setting == OWN_KEY {
            continue;
        }
        if setting == HF_TOKEN {
            if let Some(hf) = json
                .entry("hf")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
            {
                hf.entry("token").or_insert_with(stars);
            }
        } else if setting == SEARCH_KEY {
            if let Some(search) = json
                .get_mut("tools")
                .and_then(Value::as_object_mut)
                .and_then(|tools| tools.get_mut("web_search"))
                .and_then(Value::as_object_mut)
            {
                search.entry("api_key").or_insert_with(stars);
            }
        } else if let Some(wanted) = setting
            .strip_prefix("endpoint.")
            .and_then(|rest| rest.strip_suffix(".api_key"))
            && let Some(Value::Array(entries)) = json.get_mut("endpoint")
        {
            for (index, entry) in entries.iter_mut().enumerate() {
                let Some(entry) = entry.as_object_mut() else {
                    continue;
                };
                let named = label(
                    entry.get("id").and_then(Value::as_str),
                    entry.get("name").and_then(Value::as_str),
                    index,
                );
                if named == wanted {
                    entry.entry("api_key").or_insert_with(stars);
                }
            }
        }
    }
}

use crate::settings::dot_env;
use schemars::JsonSchema;
use serde::Serialize;
/// One variable (S-2.3).
#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Variable {
    /// The variable's name.
    pub(crate) name: String,
    /// Whether it has a non-empty value now.
    pub(crate) set: bool,
    /// Its hint (S-2.12): the first 3 characters, `…` and the last 4 of a
    /// value longer than 10 characters, else `••••`; null when not set.
    pub(crate) hint: Option<String>,
    /// The settings that refer to it, for example `endpoint.openai.api_key`.
    pub(crate) used_by: Vec<String>,
}

/// The variables for the settings file `settings_file`, with `var` the
/// environment now; or, when `.env` cannot be read, the problems found
/// (naming the file and line, never a value).
pub(crate) fn list(
    settings_file: &Path,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<Variable>, Vec<String>> {
    let read = dot_env::read(&dot_env::beside(settings_file));
    if !read.problems.is_empty() {
        return Err(read.problems);
    }
    let mut found: Vec<Variable> = Vec::new();
    for (name, _) in &read.values {
        add(&mut found, name, None);
    }
    for (name, setting) in references_in(settings_file) {
        add(&mut found, &name, Some(setting));
    }
    for variable in &mut found {
        // The environment first (variables already set win, S-2.3), then
        // what `.env` holds now.
        let value = var(&variable.name).or_else(|| {
            read.values
                .iter()
                .find(|(name, _)| *name == variable.name)
                .map(|(_, value)| value.clone())
        });
        let value = value.filter(|value| !value.is_empty());
        variable.set = value.is_some();
        variable.hint = hint(value.as_deref());
    }
    Ok(found)
}

/// Adds `name` to `found` once, with `setting` among its `used_by`.
fn add(found: &mut Vec<Variable>, name: &str, setting: Option<String>) {
    let at = if let Some(at) = found.iter().position(|known| known.name == name) {
        at
    } else {
        found.push(Variable {
            name: name.to_owned(),
            set: false,
            hint: None,
            used_by: Vec::new(),
        });
        found.len() - 1
    };
    if let (Some(setting), Some(variable)) = (setting, found.get_mut(at))
        && !variable.used_by.contains(&setting)
    {
        variable.used_by.push(setting);
    }
}

/// Each `(variable, setting)` a `${...}` in the settings file names; none
/// when the file cannot be read (a network or device path, a drive with no
/// device now, or over 1 MiB, S-2.18) or is not TOML (its start-up check
/// names that).
pub(crate) fn references_in(settings_file: &Path) -> Vec<(String, String)> {
    let Ok(text) = gateway_platform::PathPolicy::read_capped(settings_file) else {
        return Vec::new();
    };
    let Ok(document) = text.parse::<Table>() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (key, value) in &document {
        walk(value, key, &mut found);
    }
    found
}

/// [`references_in`] for `value`, the setting `at`.
fn walk(value: &toml::Value, at: &str, found: &mut Vec<(String, String)>) {
    match value {
        toml::Value::String(text) => {
            for name in names(text) {
                found.push((name, at.to_owned()));
            }
        }
        toml::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                match item {
                    // An entry of an array of tables is named by its `id`
                    // or `name` (`endpoint.openai.api_key`).
                    toml::Value::Table(table) => {
                        let label = ["id", "name"]
                            .iter()
                            .find_map(|key| table.get(*key).and_then(toml::Value::as_str))
                            .map_or_else(|| (index + 1).to_string(), str::to_owned);
                        for (key, inner) in table {
                            walk(inner, &format!("{at}.{label}.{key}"), found);
                        }
                    }
                    item => walk(item, at, found),
                }
            }
        }
        toml::Value::Table(table) => {
            for (key, inner) in table {
                walk(inner, &format!("{at}.{key}"), found);
            }
        }
        _ => {}
    }
}

/// The variables `${NAME}` references in `text` name, in order, found by
/// the start-up resolver itself ([`crate::settings::expand::resolve`]):
/// `$$` is a literal dollar sign, an unclosed `${` names nothing, and an
/// empty `${}` is skipped.
fn names(text: &str) -> Vec<String> {
    let found = std::cell::RefCell::new(Vec::<String>::new());
    let record = |name: &str| {
        let mut found = found.borrow_mut();
        if !name.is_empty() && !found.iter().any(|known| known == name) {
            found.push(name.to_owned());
        }
        Some(String::new())
    };
    // Only the names are wanted: an unclosed `${` ends the text.
    let _ = crate::settings::dot_env::resolve(text, &record);
    found.into_inner()
}

use std::ffi::OsString;
/// The variables that place the cache when the file leaves it out (S-2.2).
const HUB: &str = "HF_HUB_CACHE";
/// See [`HUB`].
const HOME: &str = "HF_HOME";

/// The cache's places, as worked out at start-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HfCachePlaces {
    /// The folder above the cache, or the cache itself.
    home_dir: PathBuf,
    /// The cache folder.
    hub_dir: PathBuf,
    /// The Xet cache.
    xet_dir: PathBuf,
    /// The variable that decides the cache, if one does.
    set_by: Option<&'static str>,
}

/// The report (S-2.17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "HfCacheReport")]
pub(crate) struct HfCacheReport {
    /// The folder above the cache when the cache's own folder is named
    /// `hub` (any letter case), else the cache folder; `HF_HOME` when that
    /// variable decides.
    home_dir: String,
    /// The cache folder.
    hub_dir: String,
    /// `HF_XET_CACHE`, else `<HF_HOME or <home>/.cache/huggingface>/xet`
    /// when `HF_HUB_CACHE` decides, else `<home_dir>/xet`.
    xet_dir: String,
    /// Whether `home_dir` is a folder.
    exists: bool,
    /// Whether it exists and is not marked read-only.
    writable: bool,
    /// The free space on its drive; null when it does not exist.
    free_bytes: Option<u64>,
    /// The environment variable that decides the cache, or null.
    set_by: Option<String>,
}

/// Which variable decides the cache, read through `var` (empty counts as
/// not set): none when the file names it.
pub(crate) fn set_by(
    from_file: bool,
    var: &dyn Fn(&str) -> Option<String>,
) -> Option<&'static str> {
    if from_file {
        return None;
    }
    [HUB, HOME]
        .into_iter()
        .find(|name| var(name).is_some_and(|value| !value.is_empty()))
}

impl HfCachePlaces {
    /// The places of the cache `hub_dir` in effect, for the home folder
    /// `home`; `from_file` says whether the settings file names it.
    pub(crate) fn at_start(
        hub_dir: &Path,
        home: &Path,
        from_file: bool,
        var: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let set = |name: &str| {
            var(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let set_by = set_by(from_file, var);
        let home_dir = match (set_by, set(HOME)) {
            (Some(HOME), Some(hf_home)) => hf_home,
            _ if hub_dir
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("hub")) =>
            {
                hub_dir
                    .parent()
                    .map_or_else(|| hub_dir.to_path_buf(), Path::to_path_buf)
            }
            _ => hub_dir.to_path_buf(),
        };
        let xet_dir = set("HF_XET_CACHE").unwrap_or_else(|| {
            if set_by == Some(HUB) {
                set(HOME)
                    .unwrap_or_else(|| home.join(".cache").join("huggingface"))
                    .join("xet")
            } else {
                home_dir.join("xet")
            }
        });
        Self {
            home_dir,
            hub_dir: hub_dir.to_path_buf(),
            xet_dir,
            set_by,
        }
    }

    /// The report now, the system's variables read through `var` for the
    /// system folders.
    pub(crate) fn report(&self, var: &dyn Fn(&str) -> Option<OsString>) -> HfCacheReport {
        use crate::library::disk::hf_cache::readable;
        let may_look = readable(&self.hub_dir, var) && readable(&self.home_dir, var);
        let exists = may_look && self.home_dir.is_dir();
        let writable = exists
            && std::fs::metadata(&self.home_dir)
                .is_ok_and(|metadata| !metadata.permissions().readonly());
        HfCacheReport {
            home_dir: text(&self.home_dir),
            hub_dir: text(&self.hub_dir),
            xet_dir: text(&self.xet_dir),
            exists,
            writable,
            free_bytes: if exists {
                gateway_platform::free_space(&self.home_dir)
            } else {
                None
            },
            set_by: self.set_by.map(str::to_owned),
        }
    }
}

/// `path` as text.
pub(crate) fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// What `GET /admin/config` shows in place of a secret written as text, or
/// saved from the Settings page (S-2.6; OVERNIGHT-DECISIONS.md 358).
pub(crate) const STARS: &str = "***";

/// A secret's state (S-2.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SecretStatus")]
pub(crate) enum Status {
    /// It has a value.
    Set,
    /// It has none.
    Missing,
    /// A saved key that cannot be read; it must be entered again (S-2.14).
    Reenter,
}

/// Whether `text` is one `${NAME}` reference and nothing else, shown as
/// written in place of a secret (S-2.6).
pub(crate) fn is_reference(text: &str) -> bool {
    text.strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|name| !name.is_empty() && !name.contains(['}', '$', '{']))
}

/// How the secret `value`, as the settings file holds it, is shown in its
/// JSON (S-2.6): one `${NAME}` reference as written, an empty text as it
/// is, anything else as `"***"`.
pub(crate) fn shown(value: &toml::Value) -> serde_json::Value {
    match value {
        toml::Value::String(text) if text.is_empty() || is_reference(text) => {
            serde_json::Value::String(text.clone())
        }
        _ => serde_json::Value::String(STARS.to_owned()),
    }
}

/// `value`'s hint (S-2.12): for a value longer than 10 characters its
/// first 3 characters, `…` and its last 4 (`sk-…6789`), otherwise `••••`;
/// `None` when there is no value.
pub(crate) fn hint(value: Option<&str>) -> Option<String> {
    let value = value.filter(|value| !value.is_empty())?;
    let chars: Vec<char> = value.chars().collect();
    if chars.len() > 10 {
        let first: String = chars.iter().take(3).collect();
        let last: String = chars.iter().skip(chars.len() - 4).collect();
        Some(format!("{first}\u{2026}{last}"))
    } else {
        Some("\u{2022}\u{2022}\u{2022}\u{2022}".to_owned())
    }
}

#[cfg(test)]
#[path = "view-config-tests.rs"]
mod config_tests;

#[cfg(test)]
#[path = "view-env-tests.rs"]
mod env_tests;

#[cfg(test)]
#[path = "view-hf_cache-tests.rs"]
mod hf_cache_tests;

#[cfg(test)]
#[path = "view-secrets-tests.rs"]
mod secrets_tests;
