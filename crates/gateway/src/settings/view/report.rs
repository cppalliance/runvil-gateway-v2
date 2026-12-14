//! `GET /admin/config`'s `settings` (S-2.6), worked out at start-up from
//! the file as written, the environment and the saved keys: each setting's
//! value in effect, its default, where it comes from (S-2.2), when a
//! change takes effect and whether it can be changed through the Gateway
//! (S-2.11, S-11.24). A secret has no value: its `status` and `hint`
//! instead (S-2.12). A text value holding a `${NAME}` reference is shown as
//! written, since `.env`'s values are secrets (S-2.12); `$$` is one `$`.

use crate::library::disk::scan::ScanDir;
use crate::settings::store;
use crate::settings::store::Saved;
use crate::settings::view as hf_cache;
use crate::settings::view::Status;
use crate::settings::view::entries::Applies;
use crate::settings::view::entries::Builtin;
use crate::settings::view::entries::Entry;
use crate::settings::view::entries::SETTINGS;
use crate::settings::view::entries::Setting;
use crate::settings::view::entries::Source;
use crate::settings::view::hidden;
use crate::settings::view::hint;
use crate::settings::view::json;
use crate::settings::view::label;
use crate::settings::view::text;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use toml::Table;
use toml::Value as Toml;
/// What the settings in effect are worked out from, at start-up.
pub(crate) struct Start<'a> {
    /// The settings file as written.
    pub(crate) written: &'a Table,
    /// The Gateway's key in effect (S-2.15).
    pub(crate) api_key: &'a str,
    /// The keys saved from the Settings page (S-2.13).
    pub(crate) saved: &'a Saved,
    /// `<home>`.
    pub(crate) home: &'a Path,
    /// `<home>/.runvil`, `[local] cache_dir`'s default.
    pub(crate) state_dir: &'a Path,
    /// `[local] cache_dir` in effect.
    pub(crate) cache_dir: &'a Path,
    /// The Hugging Face cache in effect (S-2.17).
    pub(crate) hf_cache: &'a Path,
    /// The scan folders in use: `[local] scan_dirs`, then the `--scan-dir`
    /// folders accepted, none twice (S-1.5, S-19.15), as the library has
    /// them.
    pub(crate) scan_dirs: &'a [ScanDir],
    /// The environment.
    pub(crate) var: &'a dyn Fn(&str) -> Option<String>,
    /// The environment, values as they are (`RUST_LOG`, E-1.23).
    pub(crate) var_os: &'a dyn Fn(&str) -> Option<OsString>,
}

/// The environment, read as text.
pub(crate) type Var = dyn Fn(&str) -> Option<String>;

/// The environment, read as it is.
pub(crate) type VarOs = dyn Fn(&str) -> Option<OsString>;

/// What [`Report::at_start`] reads besides the settings, kept to work the
/// report out again after an apply (S-2.9).
#[derive(Debug, Clone)]
pub(crate) struct Places {
    /// `<home>`.
    pub(crate) home: std::path::PathBuf,
    /// `<home>/.runvil`.
    pub(crate) state_dir: std::path::PathBuf,
    /// `[local] cache_dir` in effect.
    pub(crate) cache_dir: std::path::PathBuf,
    /// The Hugging Face cache in effect.
    pub(crate) hf_cache: std::path::PathBuf,
    /// The scan folders in use.
    pub(crate) scan_dirs: Vec<ScanDir>,
}

impl Places {
    /// The start of a report for `settings`, the environment read
    /// through `var` (as text) and `var_os` (as it is).
    pub(crate) fn start<'a>(
        &'a self,
        settings: &'a crate::settings::Settings,
        (var, var_os): (&'a Var, &'a VarOs),
    ) -> Start<'a> {
        Start {
            written: settings.written.table(),
            api_key: settings.api_key.as_str(),
            saved: &settings.saved,
            home: &self.home,
            state_dir: &self.state_dir,
            cache_dir: &self.cache_dir,
            hf_cache: &self.hf_cache,
            scan_dirs: &self.scan_dirs,
            var,
            var_os,
        }
    }
}

/// The settings in effect, as worked out at start-up.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Report {
    /// Each setting's entry, the cache's report left to [`Report::settings`].
    entries: Vec<(String, Entry)>,
    /// The settings with a key saved from the Settings page.
    saved: Vec<String>,
    /// The Hugging Face cache's places.
    cache: Option<hf_cache::HfCachePlaces>,
}

impl Report {
    /// The settings in effect, from `start`.
    pub(crate) fn at_start(start: &Start<'_>) -> Self {
        let mut entries: Vec<(String, Entry)> = SETTINGS
            .iter()
            .map(|setting| {
                let entry = if setting.secret {
                    secret(
                        start,
                        setting.name,
                        setting,
                        written(start.written, setting.name),
                    )
                } else {
                    plain(start, setting)
                };
                (setting.name.to_owned(), entry)
            })
            .collect();
        entries.extend(per_entry(start));
        let from_file = written_text(start.written, "hf.cache_dir").is_some();
        Self {
            entries,
            saved: start.saved.settings(),
            cache: Some(hf_cache::HfCachePlaces::at_start(
                start.hf_cache,
                start.home,
                from_file,
                start.var,
            )),
        }
    }

    /// This report after an apply, `running` being the one before: an entry
    /// whose change waits for the next start (its `applies`, or not yet
    /// taken while running in this build) keeps its entry from `running`.
    #[must_use]
    pub(crate) fn kept_from(mut self, running: &Self) -> Self {
        for (name, entry) in &mut self.entries {
            let waits =
                entry.applies == Applies::NextStart || crate::settings::live::not_yet_live(name);
            if let Some((_, was)) = running.entries.iter().find(|(had, _)| had == name)
                && waits
            {
                *entry = was.clone();
            }
        }
        self.cache.clone_from(&running.cache);
        self
    }

    /// The settings with a key saved from the Settings page.
    pub(crate) fn saved(&self) -> &[String] {
        &self.saved
    }

    /// Every entry by name, with the Hugging Face cache's report as it is
    /// now (the system's variables read through `var`).
    pub(crate) fn settings(
        &self,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> BTreeMap<String, Entry> {
        let mut settings: BTreeMap<String, Entry> = self.entries.iter().cloned().collect();
        if let (Some(cache), Some(entry)) = (&self.cache, settings.get_mut("hf.cache_dir")) {
            entry.cache = Some(cache.report(var));
        }
        settings
    }
}

/// The value written for `name` (`<section>.<key>`, the section's own
/// dots included) in `table`.
fn written<'a>(table: &'a Table, name: &str) -> Option<&'a Toml> {
    let mut parts = name.split('.');
    let mut value = table.get(parts.next()?)?;
    for part in parts {
        value = value.as_table()?.get(part)?;
    }
    Some(value)
}

/// [`written`] when it is text that is not blank.
fn written_text<'a>(table: &'a Table, name: &str) -> Option<&'a str> {
    written(table, name)
        .and_then(Toml::as_str)
        .filter(|text| !text.trim().is_empty())
}

/// A written value as the value in effect: a text holding a `${NAME}`
/// reference as written, others with `$$` read as `$`.
fn in_effect(value: &Toml) -> Value {
    json(value, &|text| {
        if text.contains("${") {
            text.to_owned()
        } else {
            crate::settings::dot_env::resolve(text, &|_| None).unwrap_or_else(|_| text.to_owned())
        }
    })
}

/// An entry with `value` from `source`.
fn entry(setting: &Setting, value: Value, default: Value, source: Source) -> Entry {
    Entry {
        value: Some(value),
        default,
        source,
        applies: setting.applies(),
        changeable: !setting.hand_edit && source != Source::Environment,
        status: None,
        hint: None,
        cache: None,
        folders: None,
        tunnel: None,
    }
}

/// An ordinary setting's entry (S-2.2's order: the command line, the file,
/// a variable standing in for it, the default).
fn plain(start: &Start<'_>, setting: &Setting) -> Entry {
    let path = |path: &Path| Value::String(text(path));
    let default = match setting.default {
        Builtin::Json(json) => serde_json::from_str(json).unwrap_or(Value::Null),
        Builtin::StateDir => path(start.state_dir),
        Builtin::ModelsUnderCache => path(&start.cache_dir.join("models")),
        Builtin::HfCache => path(&start.home.join(".cache").join("huggingface").join("hub")),
    };
    let file = written(start.written, setting.name);
    let variable = |name: &str| (start.var)(name).filter(|value| !value.is_empty());
    match setting.name {
        "hf.cache_dir" if written_text(start.written, setting.name).is_none() => {
            let source = if hf_cache::set_by(false, start.var).is_some() {
                Source::Environment
            } else {
                Source::Default
            };
            entry(setting, path(start.hf_cache), default, source)
        }
        "local.llama_server_path" if written_text(start.written, setting.name).is_none() => {
            match variable("RUNVIL_LLAMA_SERVER") {
                Some(program) => entry(
                    setting,
                    Value::String(program),
                    default,
                    Source::Environment,
                ),
                None => entry(setting, Value::Null, default, Source::Default),
            }
        }
        // RUST_LOG decides (E-1.23); it may come from `.env`, whose values
        // are never shown (S-2.12; decision 414).
        "server.log_level"
            if gateway_platform::set_by_environment((start.var_os)("RUST_LOG").as_deref()) =>
        {
            entry(setting, Value::Null, default, Source::Environment)
        }
        // RUNVIL_MODELS_SHEET_URL decides (E-1.23), shown like RUST_LOG.
        "server.cloud_models_url"
            if crate::download::sheet::decided((start.var_os)(
                crate::download::sheet::VARIABLE,
            ))
            .is_some() =>
        {
            entry(setting, Value::Null, default, Source::Environment)
        }
        "local.scan_dirs" => {
            // The folders in use; each one's own source is S-19.18's.
            let folders = start
                .scan_dirs
                .iter()
                .map(|dir| {
                    if dir.subfolders {
                        serde_json::json!({"path": text(&dir.path), "subfolders": true})
                    } else {
                        Value::String(text(&dir.path))
                    }
                })
                .collect::<Vec<_>>();
            let source = match (file, folders.is_empty()) {
                (Some(_), _) => Source::File,
                (None, true) => Source::Default,
                (None, false) => Source::CommandLine,
            };
            entry(setting, Value::Array(folders), default, source)
        }
        _ => match file {
            Some(value) => entry(setting, in_effect(value), default, Source::File),
            None => entry(setting, default.clone(), default, Source::Default),
        },
    }
}

/// A secret's entry for the setting `name` (of the kind `setting`), written in the file as `file` (S-2.2's
/// order for secrets: the file's value, `HF_TOKEN` for the Hugging Face
/// token, the saved key; the Gateway's own key when the file has none,
/// S-2.15).
fn secret(start: &Start<'_>, name: &str, setting: &Setting, file: Option<&Toml>) -> Entry {
    let file = file.and_then(Toml::as_str).and_then(|value| {
        crate::settings::dot_env::resolve(value, start.var)
            .ok()
            .filter(|value| !value.trim().is_empty())
    });
    let variable = (name == store::HF_TOKEN)
        .then(|| (start.var)("HF_TOKEN"))
        .flatten()
        .filter(|value| !value.trim().is_empty());
    let (source, status, shown) = if let Some(value) = file {
        (Source::File, Status::Set, hint(Some(value.trim())))
    } else if let Some(value) = variable {
        (Source::Environment, Status::Set, hint(Some(value.trim())))
    } else if name == store::OWN_KEY {
        (Source::Stored, Status::Set, hint(Some(start.api_key)))
    } else {
        match start.saved.status(name) {
            Some(store::Status::Set(key)) => {
                (Source::Stored, Status::Set, hint(Some(key.as_str())))
            }
            Some(store::Status::Reenter(_)) => (Source::Stored, Status::Reenter, None),
            None => (Source::Default, Status::Missing, None),
        }
    };
    Entry {
        value: None,
        default: Value::Null,
        source,
        applies: setting.applies(),
        changeable: !setting.hand_edit && source != Source::Environment,
        status: Some(status),
        hint: Some(shown),
        cache: None,
        folders: None,
        tunnel: None,
    }
}

/// What each `[[endpoint]]`'s key is: a secret, changed at apply (S-2.27).
const ENDPOINT_KEY: Setting = Setting {
    name: "endpoint.<id>.api_key",
    default: Builtin::Json("null"),
    takes_effect: "Apply",
    hand_edit: false,
    secret: true,
};

/// The entries of each `[[endpoint]]`'s key (S-2.6; at apply, S-2.27) and
/// each local model's `env`, changed only by hand (S-11.24).
fn per_entry(start: &Start<'_>) -> Vec<(String, Entry)> {
    let tables = |section: &str| -> Vec<(String, &Table)> {
        start
            .written
            .get(section)
            .and_then(Toml::as_array)
            .map_or_else(Vec::new, |items| {
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        let table = item.as_table()?;
                        let named = label(
                            table.get("id").and_then(Toml::as_str),
                            table.get("name").and_then(Toml::as_str),
                            index,
                        );
                        Some((named, table))
                    })
                    .collect()
            })
    };
    let mut found = Vec::new();
    for (named, table) in tables("endpoint") {
        let name = format!("endpoint.{named}.api_key");
        let entry = secret(start, &name, &ENDPOINT_KEY, table.get("api_key"));
        found.push((name, entry));
    }
    for (named, table) in tables("local_model") {
        if let Some(env) = table.get("env") {
            // Its values are keys (OVERNIGHT-DECISIONS.md 397).
            let entry = Entry {
                value: Some(hidden(env)),
                default: Value::Object(serde_json::Map::new()),
                source: Source::File,
                applies: Applies::NextStart,
                changeable: false,
                status: None,
                hint: None,
                cache: None,
                folders: None,
                tunnel: None,
            };
            found.push((format!("local_model.{named}.env"), entry));
        }
    }
    found
}

#[cfg(test)]
#[path = "report-tests.rs"]
mod tests;
