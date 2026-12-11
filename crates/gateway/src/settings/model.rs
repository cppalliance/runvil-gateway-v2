//! One `[[local_model]]` entry, as far as the MVP reads it (S-2.26, S-9.2,
//! S-11.1), read once [`super::schema`] has checked its values (S-6.21,
//! S-11.2).

use serde::Deserialize;
use serde::de::IgnoredAny;
use std::fmt;
/// The values `[[local_model]] thinking` may take (S-6.21), as
/// [`super::keys`] checks them.
pub(crate) const THINKING_VALUES: [&str; 3] = ["never", "always", "switchable"];

/// The conversation memory's formats a model server is given (S-11.2).
pub(crate) const MEMORY_FORMATS: [&str; 9] = [
    "f16", "bf16", "q8_0", "q4_0", "q4_1", "q5_0", "q5_1", "iq4_nl", "f32",
];

/// One `[[local_model]]` entry, as far as the MVP reads it. `Default` is an
/// entry with every key left out, an empty name and source.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub(crate) struct LocalModel {
    /// Its name (S-9.8).
    pub(crate) name: String,
    /// Where its file comes from: `org/repo:QUANT` for a Hugging Face model
    /// (S-18.2), a file on this computer, or an `https` link (S-18.37).
    pub(crate) source: String,
    /// `sha256`, the pin an `https` link's file or a file on this computer
    /// is checked against (S-18.37); `None` when left out. Checked as
    /// `super::pins` says, and read without surrounding spaces (D-144),
    /// so every check of the file compares the trimmed pin.
    #[serde(default, deserialize_with = "trimmed")]
    pub(crate) sha256: Option<String>,
    /// Its context, in tokens; `None` when left out.
    #[serde(default)]
    pub(crate) context: Option<u32>,
    /// `thinking`: `never`, `always` or `switchable` (S-6.21); `None` when
    /// left out. Checked as [`super::keys`] says.
    #[serde(default)]
    pub(crate) thinking: Option<String>,
    /// `cache_type_k`, the memory format of the conversation memory's keys
    /// (S-11.8); `None` when left out.
    #[serde(default)]
    pub(crate) cache_type_k: Option<Written>,
    /// `cache_type_v`, the memory format of its values (S-11.8); `None`
    /// when left out.
    #[serde(default)]
    pub(crate) cache_type_v: Option<Written>,
    /// `kind`: `chat`, `embedding` or `classifier` (S-9.2); `None` when
    /// left out. Checked as [`super::keys`] says.
    #[serde(default)]
    pub(crate) kind: Option<String>,
    /// `description`, for the model list (S-9.2); `None` when left out.
    #[serde(default)]
    pub(crate) description: Option<String>,
    /// `parallel_tool_calls`, for the model list (S-9.2); `None` when left
    /// out.
    #[serde(default)]
    pub(crate) parallel_tool_calls: Option<bool>,
    /// `max_output`, for the model list (S-9.2); `None` when left out.
    #[serde(default)]
    pub(crate) max_output: Option<u64>,
    /// `default_temperature`, for the model list (S-9.2, S-6.9); `None`
    /// when left out.
    #[serde(default)]
    pub(crate) default_temperature: Option<f64>,
    /// `parallel`, the request slots (S-11.5); `None` when left out.
    #[serde(default)]
    pub(crate) parallel: Option<u32>,
    /// `gpu_layers` (S-11.6, S-10.29).
    #[serde(default)]
    pub(crate) gpu_layers: GpuLayers,
    /// `flash_attention` (S-11.8, S-11.25); `None` when left out. Read it
    /// with [`LocalModel::flash_attention`].
    #[serde(default)]
    pub(crate) flash_attention: Option<bool>,
    /// `n_predict`, the longest reply (S-11.25); `None` when left out.
    #[serde(default)]
    pub(crate) n_predict: Option<i64>,
    /// `n_batch`, the batch size (S-11.9); `None` when left out.
    #[serde(default)]
    pub(crate) n_batch: Option<u32>,
    /// `n_ubatch`, the micro-batch size (S-11.9); `None` when left out.
    #[serde(default)]
    pub(crate) n_ubatch: Option<u32>,
    /// `ctx_checkpoints`, the conversation checkpoints (S-11.9); `None`
    /// when left out.
    #[serde(default)]
    pub(crate) ctx_checkpoints: Option<u32>,
    /// `cache_ram`, the prompt cache size in MiB (S-11.9); `None` when left
    /// out.
    #[serde(default)]
    pub(crate) cache_ram: Option<i64>,
    /// `memory_mapping` (S-11.10); `None` when left out. Read it with
    /// [`LocalModel::memory_mapping`].
    #[serde(default)]
    pub(crate) memory_mapping: Option<Written>,
    /// `chat_template_file`, a chat template file for the model server
    /// (S-11.19); `None` when left out. Read it with
    /// [`LocalModel::template_file`].
    #[serde(default)]
    pub(crate) chat_template_file: Option<Written>,
    /// `chat_template`, a chat template as text (S-11.18); `None` when
    /// left out. Read it with [`LocalModel::chat_template`].
    #[serde(default)]
    pub(crate) chat_template: Option<Written>,
    /// `extra_args`, the extra model server options given last (S-11.3);
    /// empty when left out. Items that are not text are a problem of
    /// S-2.4 and are not read.
    #[serde(default, deserialize_with = "text_list")]
    pub(crate) extra_args: Vec<String>,
    /// `env`, the model server's extra environment variables (S-11.23);
    /// empty when left out.
    #[serde(default)]
    pub(crate) env: ModelEnv,
}

/// A model's `env` (S-11.23): its variables in name order, each with its
/// text value. Values that are not text are a problem of S-2.4 and are not
/// read. Its debug output names the variables only, since a value may be a
/// key (D-146).
#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "AnyTable")]
pub(crate) struct ModelEnv(Vec<(String, String)>);

impl ModelEnv {
    /// Its variables and values, in name order.
    pub(crate) fn iter(&self) -> std::slice::Iter<'_, (String, String)> {
        self.0.iter()
    }

    /// Whether it sets the variable `name` (in any letter case on
    /// Windows, where variable names are read so).
    pub(crate) fn sets(&self, name: &str) -> bool {
        self.0.iter().any(|(set, _)| same_variable(set, name))
    }
}

impl fmt::Debug for ModelEnv {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_map()
            .entries(self.0.iter().map(|(name, _)| (name, "***")))
            .finish()
    }
}

/// Whether the environment variable names `one` and `other` are the same
/// variable: in any letter case on Windows, exactly elsewhere.
pub(crate) fn same_variable(one: &str, other: &str) -> bool {
    if cfg!(windows) {
        one.eq_ignore_ascii_case(other)
    } else {
        one == other
    }
}

/// Any value where a table belongs: its text values, in name order.
#[derive(Deserialize)]
#[serde(untagged)]
enum AnyTable {
    /// A table.
    Table(std::collections::BTreeMap<String, AnyValue>),
    /// Anything else.
    Other(IgnoredAny),
}

impl From<AnyTable> for ModelEnv {
    fn from(value: AnyTable) -> Self {
        let AnyTable::Table(table) = value else {
            return Self::default();
        };
        Self(
            table
                .into_iter()
                .filter_map(|(name, value)| match value {
                    AnyValue::Text(text) => Some((name, text)),
                    AnyValue::Other(_) => None,
                })
                .collect(),
        )
    }
}

/// A list of text, its items that are not text left out; anything else
/// than a list reads as an empty one.
fn text_list<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    /// A list, or anything else.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum AnyList {
        /// A list.
        List(Vec<AnyValue>),
        /// Anything else.
        Other(IgnoredAny),
    }
    Ok(match AnyList::deserialize(deserializer)? {
        AnyList::List(items) => items
            .into_iter()
            .filter_map(|item| match item {
                AnyValue::Text(text) => Some(text),
                AnyValue::Other(_) => None,
            })
            .collect(),
        AnyList::Other(_) => Vec::new(),
    })
}

/// `gpu_layers` as read (S-11.1, S-11.6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "LayersValue")]
pub(crate) enum GpuLayers {
    /// `"auto"` or left out: section 12's fitting places the model.
    #[default]
    Auto,
    /// `-1`: llama.cpp places the model alone (S-10.29).
    LlamaCpp,
    /// A whole number from 0 up: layers chosen by hand.
    Layers(u32),
}

impl GpuLayers {
    /// The setting as S-13.35's rule reads it: `None` for `"auto"`, else
    /// the number.
    pub(crate) fn setting(self) -> Option<i64> {
        match self {
            Self::Auto => None,
            Self::LlamaCpp => Some(-1),
            Self::Layers(layers) => Some(i64::from(layers)),
        }
    }
}

/// `gpu_layers` as written, once [`super::values::gpu_layers`] has checked
/// it: `"auto"`, or a whole number from -1 to 2147483647.
#[derive(Deserialize)]
#[serde(untagged)]
enum LayersValue {
    /// A number.
    Number(i64),
    /// Text: `"auto"`.
    Text(IgnoredAny),
}

impl From<LayersValue> for GpuLayers {
    fn from(value: LayersValue) -> Self {
        match value {
            LayersValue::Number(-1) => Self::LlamaCpp,
            LayersValue::Number(layers) => u32::try_from(layers).map_or(Self::Auto, Self::Layers),
            LayersValue::Text(_) => Self::Auto,
        }
    }
}

/// A value written where text belongs: the text, or something else, which
/// is a problem of S-2.4 rather than a file that cannot be read (S-11.2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "AnyValue")]
pub(crate) enum Written {
    /// Text.
    Text(String),
    /// A number, `true` or `false`, a list or a table.
    NotText,
}

/// Any value, as read.
#[derive(Deserialize)]
#[serde(untagged)]
enum AnyValue {
    /// Text.
    Text(String),
    /// Anything else.
    Other(IgnoredAny),
}

impl From<AnyValue> for Written {
    fn from(value: AnyValue) -> Self {
        match value {
            AnyValue::Text(text) => Self::Text(text),
            AnyValue::Other(_) => Self::NotText,
        }
    }
}

impl LocalModel {
    /// `cache_type_k` as the model server is given it (S-11.8): surrounding
    /// spaces removed and in lower case, when it is one of
    /// [`MEMORY_FORMATS`]; other text is accepted but not passed (S-11.2).
    pub(crate) fn key_format(&self) -> Option<&'static str> {
        memory_format(self.cache_type_k.as_ref())
    }

    /// `cache_type_v` as [`LocalModel::key_format`] reads `cache_type_k`.
    pub(crate) fn value_format(&self) -> Option<&'static str> {
        memory_format(self.cache_type_v.as_ref())
    }

    /// Whether the entry wants flash attention (S-11.8): `true` unless
    /// `flash_attention = false` (S-11.25).
    pub(crate) fn flash_attention(&self) -> bool {
        self.flash_attention != Some(false)
    }

    /// `chat_template` as S-11.18 reads it: the text, unless blank or only
    /// spaces (not set) or not text (a problem of S-11.2 already).
    pub(crate) fn chat_template(&self) -> Option<&str> {
        match &self.chat_template {
            Some(Written::Text(text)) if !text.trim().is_empty() => Some(text),
            Some(Written::Text(_) | Written::NotText) | None => None,
        }
    }

    /// `memory_mapping` as S-11.10 reads it: `none`, `mmap`, `mlock`,
    /// `mmap-mlock` or `direct-io`, surrounding spaces removed and in lower
    /// case; `None` for `auto` and when left out (or not one of them, a
    /// problem of S-11.2 already).
    pub(crate) fn memory_mapping(&self) -> Option<&'static str> {
        const MAPPINGS: [&str; 5] = ["none", "mmap", "mlock", "mmap-mlock", "direct-io"];
        let Some(Written::Text(text)) = &self.memory_mapping else {
            return None;
        };
        let text = text.trim().to_ascii_lowercase();
        MAPPINGS
            .into_iter()
            .find(|mapping| *mapping == text.as_str())
    }
}

/// How `[local]` says model files are held in memory (S-2.23, S-11.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hold {
    /// `[local] pin_in_memory`: keep models in memory.
    pub(crate) pin_in_memory: bool,
    /// `[local] reserve_ram`: whether a model file may be locked into the
    /// computer's memory.
    pub(crate) reserve_ram: bool,
}

impl Default for Hold {
    /// Both left out: not pinned, and memory may be reserved.
    fn default() -> Self {
        Self {
            pin_in_memory: false,
            reserve_ram: true,
        }
    }
}

/// The format of [`MEMORY_FORMATS`] that `written` names, if any.
fn memory_format(written: Option<&Written>) -> Option<&'static str> {
    let Some(Written::Text(text)) = written else {
        return None;
    };
    let text = text.trim().to_ascii_lowercase();
    MEMORY_FORMATS
        .into_iter()
        .find(|format| *format == text.as_str())
}

/// An optional text read without surrounding spaces.
fn trimmed<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let text: Option<String> = Option::deserialize(deserializer)?;
    Ok(text.map(|text| text.trim().to_owned()))
}

use crate::llama::extra_args;
use crate::llama::template_check;
use crate::settings::problem::Kept;
use crate::settings::problem::Problems;
use toml::Table;
use toml::Value;
/// The `[[local_model]]` entries of `document` that have a name, each with
/// its place in the list and its name.
fn entries(document: &Table) -> impl Iterator<Item = (usize, &str, &Table)> {
    document
        .get("local_model")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, entry)| {
            let entry = entry.as_table()?;
            Some((index, entry.get("name")?.as_str()?, entry))
        })
}

/// The first entry named `name` in `document`.
fn named<'a>(document: &'a Table, name: &str) -> Option<&'a Table> {
    entries(document)
        .find(|(_, found, _)| *found == name)
        .map(|(_, _, entry)| entry)
}

/// Whether the staged `entry`'s `key` differs from the entry of the same
/// name on disk (missing there counts as different).
fn changed(entry: &Table, on_disk: Option<&Table>, key: &str) -> bool {
    on_disk.and_then(|disk| disk.get(key)) != entry.get(key)
}

/// Adds S-2.4's problems of the `extra_args` and `chat_template` of the
/// entries of `document`, compared with `on_disk` (`None` at start-up),
/// each entry named at its place as sent (`kept`).
pub(super) fn check(
    document: &Table,
    on_disk: Option<&Table>,
    kept: &Kept,
    problems: &mut Problems,
) {
    for (index, name, entry) in entries(document) {
        let at = |key: &str| kept.item("local_model", index).then(key);
        let disk_entry = on_disk.map(|disk| named(disk, name));
        if let Some(list) = edits_text_list(entry.get("extra_args")) {
            let checked = match disk_entry {
                Some(disk) if changed(entry, disk, "extra_args") => extra_args::check(&list),
                _ => extra_args::check_files(&list),
            };
            if let Err(problem) = checked {
                problems.at(
                    at("extra_args"),
                    format!("local_model \"{name}\": {problem}"),
                );
            }
        }
        if let Some(disk) = disk_entry
            && changed(entry, disk, "chat_template")
            && let Some(template) = set_template(entry.get("chat_template"))
            && let Err(problem) = template_check::check(template)
        {
            problems.at(
                at("chat_template"),
                format!("local_model \"{name}\": Chat template can't be used: {problem}"),
            );
        }
    }
}

/// `value` as a list of text, when it is one.
fn edits_text_list(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// A `chat_template` that is set and may be parsed: text that is not blank
/// and not over S-11.18's limit (that is refused by its size alone).
fn set_template(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|text| {
        !text.trim().is_empty() && text.len() <= crate::settings::values::TEMPLATE_LIMIT
    })
}

/// An `env` as compared: left out or empty is none.
fn env_of(entry: Option<&Table>) -> Option<&Value> {
    entry
        .and_then(|entry| entry.get("env"))
        .filter(|env| env.as_table().is_none_or(|table| !table.is_empty()))
}

/// The place in the list and name of each model whose `env` the staged
/// `document` adds, changes or removes, compared with `on_disk` (S-11.24),
/// in the staged entries' order: each setting `local_model.<name>.env`.
pub(crate) fn env_changes(document: &Table, on_disk: &Table) -> Vec<(usize, String)> {
    entries(document)
        .filter(|(_, name, entry)| env_of(Some(entry)) != env_of(named(on_disk, name)))
        .map(|(index, name, _)| (index, name.to_owned()))
        .collect()
}

use crate::settings::Settings;
use crate::settings::is_network_path;
use crate::settings::network_path_problem;
use crate::settings::protected;
use std::path::Path;
use std::path::PathBuf;
/// The start of the existing Gateway's names for its bundled templates.
const BUILTIN: &str = "builtin:";

/// What an entry's `chat_template_file` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TemplateFile<'a> {
    /// Left out, blank, or not text (a problem of S-2.4 already).
    NotSet,
    /// A `builtin:` name: accepted, with no effect.
    Builtin,
    /// A path, exactly as written.
    Path(&'a str),
}

impl LocalModel {
    /// The entry's `chat_template_file` (S-11.19).
    pub(crate) fn template_file(&self) -> TemplateFile<'_> {
        match &self.chat_template_file {
            Some(Written::Text(text)) if text.trim().is_empty() => TemplateFile::NotSet,
            Some(Written::Text(text)) if text.trim_start().starts_with(BUILTIN) => {
                TemplateFile::Builtin
            }
            Some(Written::Text(text)) => TemplateFile::Path(text),
            Some(Written::NotText) | None => TemplateFile::NotSet,
        }
    }
}

impl Settings {
    /// The template files the entries name, each as the model server is
    /// given it ([`template_path`]; it reads a relative one from the
    /// working folder), for the test safeguard (R-41.3).
    pub(crate) fn template_files(&self, home: &Path) -> Vec<PathBuf> {
        self.local_models
            .iter()
            .filter_map(|model| match model.template_file() {
                TemplateFile::Path(path) => Some(template_path(path, home)),
                TemplateFile::NotSet | TemplateFile::Builtin => None,
            })
            .collect()
    }
}

/// The template file written `path` as the model server is given it
/// (S-11.19, DECISIONS.md D-143): exactly as written, except that a leading
/// `~` (alone, or before a `/` or `\`) is the home folder `home`.
pub(crate) fn template_path(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    }
}

/// The forms of `path` judged from its text at start-up: exactly as
/// written, and without surrounding spaces, as S-2.18 reads a path. A
/// refusal of either refuses it.
fn judged(path: &str) -> impl Iterator<Item = &Path> {
    let trimmed = path.trim();
    std::iter::once(Path::new(path)).chain((trimmed != path).then(|| Path::new(trimmed)))
}

/// The forms of `path` judged before a load, a leading `~` read as `home`
/// ([`template_path`]): as the model server is given it, and without
/// surrounding spaces, as S-2.18 reads a path. A refusal of either refuses
/// it.
fn judged_at(path: &str, home: &Path) -> Vec<PathBuf> {
    let given = template_path(path, home);
    let trimmed = template_path(path.trim(), home);
    if trimmed == given {
        vec![given]
    } else {
        vec![given, trimmed]
    }
}

/// How the problems of model `name` name the setting.
fn setting(name: &str) -> String {
    format!("model \"{name}\": chat_template_file")
}

/// The refusal of the template file `path` of model `name` from its text
/// alone (S-2.18, S-2.19), if any.
fn refused_by_text(name: &str, path: &str) -> Option<String> {
    if is_network_path(path) {
        Some(network_path_problem(&setting(name), Path::new(path)))
    } else if judged(path).any(protected::is_private) {
        Some(protected::private_problem(&setting(name), path))
    } else {
        None
    }
}

/// Adds S-2.4's problems of the entries `models`' template files, and
/// S-2.5's note for each `builtin:` one; `kept` gives where each of
/// `models` was in the list as sent.
pub(super) fn check_model_paths(
    models: &[LocalModel],
    kept: &crate::settings::problem::Kept,
    problems: &mut crate::settings::problem::Problems,
    notes: &mut Vec<String>,
) {
    for (index, model) in models.iter().enumerate() {
        match model.template_file() {
            TemplateFile::NotSet => {}
            TemplateFile::Builtin => notes.push(format!(
                "local_model \"{}\".chat_template_file is accepted but has no effect in this Gateway",
                model.name
            )),
            TemplateFile::Path(path) => {
                if let Some(problem) = refused_by_text(&model.name, path) {
                    let at = kept.item("local_model", index);
                    problems.at(at.then("chat_template_file"), problem);
                }
            }
        }
    }
}

/// Why a load of `model` may not hand its template file to the model server
/// now, if it names one: its text names another computer or a device (a
/// drive mapped since start-up included) or another app's private folder; its
/// drive letter has no device now; or a link on the way may not be followed
/// (the private-folder refusal, as OVERNIGHT-DECISIONS.md 276 and 300).
/// Its text is judged as at start-up, then each form of the path with a
/// leading `~` read as `home` ([`judged_at`]). Every part of the path, the
/// file's own name last, is looked at with `symlink_metadata` only, so a
/// file that is itself a link is caught too; nothing is opened, read or
/// written.
pub(crate) fn refused_now(model: &LocalModel, home: &Path) -> Option<String> {
    let TemplateFile::Path(path) = model.template_file() else {
        return None;
    };
    let name = &model.name;
    if let Some(refusal) = refused_by_text(name, path) {
        return Some(refusal);
    }
    let forms = judged_at(path, home);
    if forms
        .iter()
        .any(|form| is_network_path(&form.to_string_lossy()))
    {
        return Some(network_path_problem(&setting(name), Path::new(path)));
    }
    if forms.iter().any(|form| protected::is_private(form)) {
        return Some(protected::private_problem(&setting(name), path));
    }
    if forms
        .iter()
        .any(|form| crate::library::browse::without_device(form))
    {
        return Some(format!("{} ({path}): Path does not exist", setting(name)));
    }
    if !forms
        .iter()
        .all(|form| crate::library::disk::followable(form))
    {
        return Some(protected::private_problem(&setting(name), path));
    }
    None
}

use crate::download::link::is_link;
use crate::settings::problem::Place;
/// The tables inside an entry that may hold a `source` and a pin.
const TABLES: [&str; 2] = ["multimodal_projector", "speculative"];

/// Adds a problem to `problems` for each pin rule `document` breaks, each
/// entry named at its place as sent (`kept`).
pub(super) fn check_pins(document: &Table, kept: &Kept, problems: &mut Problems) {
    let entries = document
        .get("local_model")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, entry)| Some((index, entry.as_table()?)));
    for (index, entry) in entries {
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let prefix = format!("local_model \"{name}\": ");
        let at: Place = kept.item("local_model", index);
        table(entry, (&prefix, &at), problems);
        for inner in TABLES {
            if let Some(found) = entry.get(inner).and_then(Value::as_table) {
                let place = at.clone().then(inner);
                table(found, (&format!("{prefix}{inner}: "), &place), problems);
            }
        }
    }
}

/// The problems of the `source` and `sha256` of `table` (found at
/// `place`), each after `prefix`.
fn table(table: &Table, (prefix, place): (&str, &Place), problems: &mut Problems) {
    let source_at = || place.clone().then("source");
    let pin_at = || place.clone().then("sha256");
    let source = table.get("source").and_then(Value::as_str);
    // Surrounding spaces are ignored, as the existing format accepts them
    // (D-144).
    let pin = table.get("sha256").and_then(Value::as_str).map(str::trim);
    if let Some(source) = source {
        let https = source
            .get(..8)
            .is_some_and(|head| head.eq_ignore_ascii_case("https://"));
        if is_link(source) && !https {
            problems.at(source_at(), format!(
                "{prefix}{source} is plain http; only https links with a sha256 pin may be downloaded"
            ));
        } else if https && pin.is_none() {
            problems.at(
                source_at(),
                format!("{prefix}an https source needs a sha256 pin"),
            );
        }
    }
    if let Some(pin) = pin {
        if pin.len() != 64 || !pin.chars().all(|c| c.is_ascii_hexdigit()) {
            problems.at(
                pin_at(),
                format!("{prefix}sha256 must be 64 hexadecimal digits"),
            );
        }
        if source.is_some_and(is_repo) {
            problems.at(pin_at(), format!(
                "{prefix}sha256 pins a link or a file; an org/repo:QUANT source is checked against Hugging Face's own checksums"
            ));
        }
    }
}

/// Whether `source` names a Hugging Face model rather than a link, a file
/// on this computer (S-9.8's locations and `.gguf` files) or the
/// projector's `"auto"`.
fn is_repo(source: &str) -> bool {
    !crate::download::is_path_or_link(source) && source != "auto"
}

#[cfg(test)]
#[path = "model-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "model-model_edits-tests.rs"]
mod model_edits_tests;

#[cfg(test)]
#[path = "model-model_paths-tests.rs"]
mod model_paths_tests;

#[cfg(test)]
#[path = "model-pins-tests.rs"]
mod pins_tests;
