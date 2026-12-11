//! The settings file, `gateway.toml`, found as C-12.1 says
//! ([`crate::startup::config_file`]), in the format of SPEC section 2.
//!
//! On first run `<home>/.runvil/gateway.toml` is written with a fresh random
//! key (C-12.1), the
//! listen address `127.0.0.1:0`, `trust_loopback = true` and the profile
//! `default` (C-12.1), selected in `gateway.state.toml` beside it, which loads the MVP's
//! model [`FIRST_RUN_MODEL`] at a [`FIRST_RUN_CONTEXT`]-token context with its
//! conversation memory at 8 bits ([`FIRST_RUN_MEMORY_FORMAT`]; PLAN.md,
//! first-run settings), and the recommended speech models unless the
//! installer declined them (C-3.11, S-23.3; [`first_run`]). An existing
//! file is never overwritten. A file with no `[server] api_key` at all gets
//! the Gateway's own key, saved encrypted ([`own_key()`], S-2.15; the saved
//! keys: [`store`], S-2.13). Settings files are written safely
//! ([`safe_write`], S-2.33).
//!
//! Reading a file: its `${NAME}` references are resolved ([`expand`],
//! S-2.3, with the `.env` beside it loaded first, [`dot_env`]); every
//! section and key is checked against the spec's list ([`schema`],
//! [`keys`], [`values`]: unknown ones, wrong kinds and ranges, S-2.4,
//! S-2.5, S-2.32) and against the rules across entries ([`rules`]: names
//! used twice, profiles, aliases, connections). Every problem is reported
//! at once. Keys the spec accepts with no effect give a log line each.
//!
//! Of what is checked, the Gateway uses `[server] bind`, `api_key`,
//! `trust_loopback` (S-3.2), `lan_access` and `lan_port` (S-2.28) and
//! `max_request_mb` (S-2.29) (`server`), `[local] cache_dir`, `model_storage_dir` and
//! `[hf] cache_dir` ([`folders`], S-2.16), `[local] llama_server_path`
//! (S-13.1), `[hf] base_url` and `token` (S-2.25), each
//! `[[local_model]]`'s `name`, `source` and its `sha256` pin (S-18.37,
//! `pins`), `context`, `thinking` (S-6.21),
//! `cache_type_k` and `cache_type_v` (S-11.8), `parallel`, `gpu_layers`,
//! `flash_attention` and `n_predict` (S-11.5, S-11.6, S-10.29, S-11.25),
//! `chat_template_file` (S-11.19, [`model_paths`]); `extra_args` and
//! `chat_template` as far as [`model_edits`] checks them; and `kind`, `description`, `parallel_tool_calls`, `max_output` and
//! `default_temperature` for the model list (S-9.2) ([`model`]),
//! `[timeouts] load_stall_seconds` and `load_max_seconds` (S-1.11),
//! `keepalive_seconds` (S-8.1), `first_token_seconds` (S-8.5) and
//! `stream_stall_seconds` (S-8.6), and every `[[profile]]`, of which the
//! one chosen at start loads its models ([`profiles`]), and the web search's
//! section with its key (`web_search`, S-23.8), and `[stt]` with the
//! speech models (`speech`, S-23.2, S-23.3). The other keys are read
//! and checked, and used as their features are built.

pub(crate) mod apply;
pub(crate) mod change_log;
pub(crate) mod dot_env;
mod first_run;
pub(crate) mod folders;
pub(crate) mod keys;
pub(crate) mod live;
mod model;
pub(crate) mod online;
pub(crate) mod owner_only;
pub(crate) mod problem;
pub(crate) mod profiles;
pub(crate) mod protected;
pub(crate) mod resources;
pub(crate) mod revision;
mod routes;
mod rules;
pub(crate) mod safe_write;
pub(crate) mod schema;
pub(crate) mod stage;
pub(crate) mod store;
mod values;
pub(crate) mod view;

pub(crate) use self::first_run::Speech;
pub(crate) use self::first_run::first_run_state_text;
#[cfg(test)]
pub(crate) use self::first_run::first_run_text;
pub(crate) use self::first_run::new_key;
pub(crate) use self::first_run::own_key;
pub(crate) use self::first_run::unsaved_key;
pub(crate) use self::folders::Folders;
pub(crate) use self::folders::is_network_path;
pub(crate) use self::folders::network_path_problem;
pub(crate) use self::folders::settings_file_place;
pub(crate) use self::folders::untouchable;
pub(crate) use self::live::CoResidency;
pub(crate) use self::live::EmbeddingDevice;
pub(crate) use self::live::Loading;
pub(crate) use self::model::GpuLayers;
pub(crate) use self::model::Hold;
pub(crate) use self::model::LocalModel;
pub(crate) use self::model::TemplateFile;
pub(crate) use self::model::Written;
pub(crate) use self::model::refused_now as template_refused_now;
pub(crate) use self::model::same_variable;
pub(crate) use self::model::template_path;
use self::problem::Place;
use self::problem::Problems;
pub(crate) use self::safe_write::create_new;
pub(crate) use self::values::TEMPLATE_LIMIT;
pub(crate) use self::values::budget_problem;
use serde::Deserialize;
use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::path::PathBuf;
/// `[server] max_request_mb` when left out (S-2.29).
pub(crate) const DEFAULT_MAX_REQUEST_MB: u64 = 64;

/// `[local] stats_interval_seconds` when left out (S-2.23, S-21.25).
pub(crate) const DEFAULT_STATS_INTERVAL_SECONDS: u64 = 10;

/// The listen address when the file names none (S-2.21).
pub(crate) const DEFAULT_BIND: &str = "127.0.0.1:0";

/// The profile the first-run file defines and selects (C-12.1).
pub(crate) const PROFILE: &str = "default";

/// The model the first-run profile loads, named by its source (PLAN.md,
/// the owner's decision 2).
pub(crate) const FIRST_RUN_MODEL: &str = "Qwen/Qwen3-4B-GGUF:Q4_K_M";

/// The first-run model's context, in tokens (PLAN.md, first-run settings:
/// the owner's decision of 2026-11-19, the least Workshop's chat agent
/// accepts).
pub(crate) const FIRST_RUN_CONTEXT: u32 = 32_768;

/// The first-run model's `cache_type_k` and `cache_type_v` (S-11.8): its
/// conversation memory at 8 bits (PLAN.md, the owner's decision of
/// 2026-11-19).
pub(crate) const FIRST_RUN_MEMORY_FORMAT: &str = "q8_0";

/// Hugging Face's address when `[hf] base_url` is left out (S-2.25).
pub(crate) const DEFAULT_HF_BASE_URL: &str = "https://huggingface.co";

/// The Gateway's bearer key (C-10.1). Never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ApiKey(String);

impl ApiKey {
    /// The key's text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// A key with this text, for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests(key: &str) -> Self {
        Self(key.to_owned())
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

/// The settings the MVP uses.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Settings {
    /// `[server] bind`: where to listen.
    pub(crate) bind: SocketAddr,
    /// `[server] api_key`: the bearer key.
    pub(crate) api_key: ApiKey,
    /// `[server] trust_loopback`: whether programs on this computer may
    /// use the routes S-3.2 lists without a key (C-10.2).
    pub(crate) trust_loopback: bool,
    /// `[server] lan_port` while `[server] lan_access` is on: the port the
    /// home-network listener takes (S-2.28); `None` while it is off.
    pub(crate) home_network: Option<u16>,
    /// `[local] llama_server_path`: the model server program to use
    /// (S-13.1); `None` when left out or empty.
    pub(crate) llama_server_path: Option<PathBuf>,
    /// `[hf] base_url` without a trailing `/` (S-2.25).
    pub(crate) hf_base_url: String,
    /// `[hf] token`, when written and not blank (S-2.25). Never logged.
    pub(crate) hf_token: Option<String>,
    /// The `[[local_model]]` entries, in the file's order.
    pub(crate) local_models: Vec<LocalModel>,
    /// The `[[profile]]` entries, in the file's order (C-7.1).
    pub(crate) profiles: Vec<self::profiles::Profile>,
    /// The `[[alias]]` entries, in the file's order (S-9.12).
    pub(crate) aliases: Vec<self::Alias>,
    /// `[timeouts] load_stall_seconds` (S-1.11, S-2.22).
    pub(crate) load_stall_seconds: u64,
    /// `[timeouts] load_max_seconds` (S-1.11, S-2.22).
    pub(crate) load_max_seconds: u64,
    /// `[timeouts] keepalive_seconds` (S-8.1, S-2.22).
    pub(crate) keepalive_seconds: u64,
    /// `[timeouts] first_token_seconds` (S-8.5, S-2.22); 0 = no limit.
    pub(crate) first_token_seconds: u64,
    /// `[timeouts] stream_stall_seconds` (S-8.6, S-2.22).
    pub(crate) stream_stall_seconds: u64,
    /// `[local] cache_dir`, `model_storage_dir` and `[hf] cache_dir`
    /// (S-2.16, S-2.17).
    pub(crate) folders: Folders,
    /// `[local] embedding_model` as written, for the hidden models (S-19.5).
    pub(crate) embedding_model: Option<String>,
    /// `[server] max_request_mb` in bytes: the largest request body
    /// (S-2.29).
    pub(crate) request_limit: usize,
    /// `[server] cors_origins`: the websites allowed to call the Gateway
    /// from a browser (S-3.19).
    pub(crate) cors_origins: Vec<String>,
    /// `[server] public_tunnel`: the public address through Cloudflare
    /// (S-3.21), off unless the owner turns it on.
    pub(crate) public_tunnel: bool,
    /// One line for each key set that is accepted with no effect (S-2.5),
    /// for the log at start-up.
    pub(crate) notes: Vec<String>,
    /// The keys saved from the Settings page as read at start-up (S-2.13),
    /// with those that must be entered again (S-2.14), kept for the page.
    pub(crate) saved: self::store::Saved,
    /// The file as written at start-up, before its references were
    /// resolved, for `GET /admin/config` (S-2.6).
    pub(crate) written: self::view::Written,
    /// `[server] log_level` (E-1.23): how much the log records unless
    /// `RUST_LOG` decides.
    pub(crate) log_level: tracing::level_filters::LevelFilter,
    /// The connections and online models (S-16.1, S-16.2).
    pub(crate) online: self::online::Online,
    /// `[server] cloud_models_url` (E-1.23).
    pub(crate) cloud_models_url: Option<String>,
    /// The web search `[tools.web_search]` sets up (S-23.8); `None` without it.
    pub(crate) web_search: Option<self::WebSearch>,
    /// `[server] request_monitor`: whether chats are recorded (S-21.14).
    pub(crate) request_monitor: bool,
    /// `[local] stats_interval_seconds`: the speed lines' interval; 0 = off
    /// (S-2.23, S-21.25).
    pub(crate) stats_interval_seconds: u64,
    /// `[local] pin_in_memory` and `reserve_ram`: how model files are held
    /// in memory (S-2.23, S-11.10).
    pub(crate) hold: Hold,
    /// The other `[local]` loading keys (S-2.23).
    pub(crate) loading: Loading,
    /// `[stt]` (S-23.2).
    pub(crate) stt: self::Stt,
    /// The `[[stt_model]]` entries, in the file's order (S-23.3).
    pub(crate) stt_models: Vec<self::SpeechModel>,
}

/// Gives the Gateway's own key when the settings file has none (S-2.15);
/// asked only once the file passes every check.
pub(crate) type OwnKey<'a> = &'a mut dyn FnMut() -> Result<ApiKey, SettingsError>;

impl Settings {
    /// The `[[local_model]]` entries the profile `profile` names, in order
    /// (S-1.2); empty with no profile or no such profile. The speech models
    /// it names (S-23.3) are left out: speech loads on its own (S-23.5).
    pub(crate) fn start_up_models(&self, profile: Option<&str>) -> Vec<String> {
        self.profiles
            .iter()
            .find(|entry| Some(entry.name.as_str()) == profile)
            .map_or_else(Vec::new, |entry| entry.models.clone())
            .into_iter()
            .filter(|name| self.local_models.iter().any(|model| model.name == *name))
            .collect()
    }
}

/// The settings file as written.
#[derive(Debug, Default, Deserialize)]
struct Document {
    #[serde(default)]
    server: self::Server,
    #[serde(default)]
    local: Local,
    #[serde(default)]
    hf: Hf,
    #[serde(default)]
    timeouts: self::Timeouts,
    #[serde(default)]
    local_model: Vec<LocalModel>,
    #[serde(default)]
    profile: Vec<self::profiles::Profile>,
    #[serde(default)]
    alias: Vec<toml::Table>,
    #[serde(default)]
    endpoint: Vec<toml::Table>,
    #[serde(default)]
    model: Vec<toml::Table>,
    tools: Option<toml::Table>,
    stt: Option<toml::Table>,
    #[serde(default)]
    stt_model: Vec<toml::Table>,
}

/// `[hf]` as written.
#[derive(Debug, Default, Deserialize)]
struct Hf {
    base_url: Option<String>,
    token: Option<String>,
    cache_dir: Option<String>,
}

/// `[local]` as written: only what the MVP reads.
#[derive(Debug, Default, Deserialize)]
struct Local {
    llama_server_path: Option<String>,
    cache_dir: Option<String>,
    model_storage_dir: Option<String>,
    scan_dirs: Option<toml::Value>,
    embedding_model: Option<String>,
    stats_interval_seconds: Option<i64>,
    pin_in_memory: Option<bool>,
    reserve_ram: Option<bool>,
    #[serde(flatten)]
    loading: self::live::Written,
}

/// Reads the settings file at `path`. When there is none and `may_create`
/// (the file is the default `<home>/.runvil/gateway.toml`, C-12.1), the
/// first-run file is written there first (making its folder), by way of the
/// new file `temp` in the same folder. Also says whether it was written now.
/// A file on another computer, a device or in another app's private folder
/// is refused, one on a drive letter
/// with no device now is not there ([`settings_file_place`], S-2.18), and
/// one over 1 MiB cannot be read.
/// `earlier` are problems found before the file was read (its `.env`
/// file's, S-2.3), reported with the file's own.
/// `speech` gives the installer's speech choice (C-3.11); it is asked only
/// when the first-run file is written. `own_key` gives the key when the
/// file has none (S-2.15).
pub(crate) fn load_or_create(
    path: &Path,
    temp: &Path,
    may_create: bool,
    earlier: &[String],
    speech: &dyn Fn() -> Speech,
    own_key: OwnKey<'_>,
) -> Result<(Settings, bool), SettingsError> {
    // Another computer, a device or a drive letter with no device now is
    // never touched (S-2.18); past 1 MiB the file is not read.
    settings_file_place(path)?;
    let created = if !may_create || path.exists() {
        false
    } else {
        self::first_run::create_first_run(path, temp, speech)?
    };
    let text = self::folders::read_capped(path).map_err(|source| SettingsError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let var = |name: &str| std::env::var(name).ok();
    let settings = parse_with(path, &text, &var, earlier.to_vec(), own_key)?;
    Ok((settings, created))
}

/// Reads and checks the settings in `text`, read from `path`, with `${NAME}`
/// references resolved from the process's environment, and a new key that
/// is never saved when the file has none.
#[cfg(test)]
pub(crate) fn parse(path: &Path, text: &str) -> Result<Settings, SettingsError> {
    let var = |name: &str| std::env::var(name).ok();
    parse_with(path, text, &var, Vec::new(), &mut unsaved_key)
}

/// Reads and checks the settings in `text`, read from `path`, with
/// `${NAME}` references resolved through `var`; `problems` holds those
/// found before (S-2.3's `.env` lines), reported with the file's own.
/// With no `[server] api_key` at all, the key is `own_key`'s (S-2.15).
pub(crate) fn parse_with(
    path: &Path,
    text: &str,
    var: &dyn Fn(&str) -> Option<String>,
    problems: Vec<String>,
    own_key: OwnKey<'_>,
) -> Result<Settings, SettingsError> {
    parse_against(path, text, var, problems, own_key, None)
}

/// [`parse_with`] for a staged edit (S-2.7): each model's `extra_args` and
/// `chat_template` are compared with `on_disk`, the file on disk now with
/// its references resolved, as [`model_edits`] says.
pub(crate) fn parse_against(
    path: &Path,
    text: &str,
    var: &dyn Fn(&str) -> Option<String>,
    problems: Vec<String>,
    own_key: OwnKey<'_>,
    on_disk: Option<&toml::Table>,
) -> Result<Settings, SettingsError> {
    let (mut problems, mut notes) = (Problems::from(problems), Vec::new());
    let (document, key_written, written) =
        checked_document(path, text, var, (&mut problems, &mut notes), on_disk)?;
    let server = document.server.checked(&mut problems);
    let llama_server_path = document
        .local
        .llama_server_path
        .filter(|path| !path.trim().is_empty());
    if let Some(path) = &llama_server_path {
        let at = Place::key(&["local", "llama_server_path"]);
        if is_network_path(path) {
            problems.at(
                at,
                network_path_problem("local.llama_server_path", Path::new(path)),
            );
        } else if self::protected::is_private(Path::new(path.trim())) {
            problems.at(
                at,
                self::protected::private_problem("local.llama_server_path", path),
            );
        }
    }
    let hf_base_url = document
        .hf
        .base_url
        .map(|url| url.trim().trim_end_matches('/').to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| DEFAULT_HF_BASE_URL.to_owned());
    let hf_token = document.hf.token.filter(|token| !token.trim().is_empty());
    let folders = Folders::checked(
        document.local.cache_dir,
        document.local.model_storage_dir,
        document.hf.cache_dir,
        document.local.scan_dirs.as_ref(),
        &mut problems,
    );
    let timeouts = document.timeouts.checked(&mut problems);
    // A problem two checks both find is said once. Messages and notes quote
    // values as written, never what a reference gave (S-2.12).
    problems.dedupe();
    let used = self::dot_env::used(&[written.table()], var);
    problems.rewrite(|message| self::dot_env::written_back(message, &used));
    let notes = notes
        .iter()
        .map(|note| self::dot_env::written_back(note, &used))
        .collect();
    let api_key = match server.api_key {
        Some(key) => Some(key),
        None if !key_written && problems.is_empty() => Some(own_key()?),
        None => None,
    };
    match (server.bind, api_key) {
        (Some(bind), Some(api_key)) if problems.is_empty() => Ok(Settings {
            bind,
            api_key,
            trust_loopback: server.trust_loopback,
            home_network: server.home_network,
            llama_server_path: llama_server_path.map(PathBuf::from),
            hf_base_url,
            hf_token,
            local_models: document.local_model,
            profiles: document.profile,
            aliases: self::of(&document.alias),
            load_stall_seconds: timeouts.load_stall,
            load_max_seconds: timeouts.load_max,
            keepalive_seconds: timeouts.keepalive,
            first_token_seconds: timeouts.first_token,
            stream_stall_seconds: timeouts.stream_stall,
            folders,
            embedding_model: document.local.embedding_model,
            request_limit: server.request_limit,
            cors_origins: server.cors_origins,
            public_tunnel: server.public_tunnel,
            notes,
            saved: self::store::Saved::default(),
            written,
            log_level: server.log_level,
            online: self::online::Online::of(&document.endpoint, &document.model),
            cloud_models_url: server.cloud_models_url,
            web_search: self::WebSearch::of(document.tools.as_ref()),
            request_monitor: server.request_monitor,
            // A value below 0 is a problem already (S-2.23).
            stats_interval_seconds: document
                .local
                .stats_interval_seconds
                .map_or(DEFAULT_STATS_INTERVAL_SECONDS, |seconds| {
                    u64::try_from(seconds).unwrap_or(DEFAULT_STATS_INTERVAL_SECONDS)
                }),
            hold: Hold {
                pin_in_memory: document.local.pin_in_memory.unwrap_or(false),
                reserve_ram: document.local.reserve_ram.unwrap_or(true),
            },
            loading: document.local.loading.read(),
            stt: self::Stt::of(document.stt.as_ref()),
            stt_models: self::models(&document.stt_model),
        }),
        _ => Err(SettingsError::Invalid {
            path: path.to_path_buf(),
            problems,
        }),
    }
}

use toml::Table;
use toml::Value;
/// One `[[alias]]` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Alias {
    /// The extra name, trimmed.
    pub(crate) name: String,
    /// The model it names, trimmed (S-9.10 looks it up by exact and
    /// public names only).
    pub(crate) model: String,
}

/// The aliases `entries` give, in the file's order.
pub(crate) fn of(entries: &[Table]) -> Vec<Alias> {
    let text = |entry: &Table, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    entries
        .iter()
        .map(|entry| Alias {
            name: text(entry, "name"),
            model: text(entry, "model"),
        })
        .collect()
}

use self as hide;
use self::dot_env as expand;
use self::model as model_edits;
use self::model as model_paths;
/// The document in `text`, read from `path`, once its references are
/// resolved through `var` and every key is checked (`super::schema`, `super::rules`,
/// `super::model_edits` against `on_disk`, `super::model_paths`), adding to the problems and notes;
/// also whether `[server] api_key` was written at all, and the file as
/// written.
fn checked_document(
    path: &Path,
    text: &str,
    var: &dyn Fn(&str) -> Option<String>,
    (problems, notes): (&mut Problems, &mut Vec<String>),
    on_disk: Option<&toml::Table>,
) -> Result<(Document, bool, view::Written), SettingsError> {
    let syntax = |message: String, span: Option<std::ops::Range<usize>>| {
        let message = hide::hide_written_keys(message.trim(), text);
        let message = match span {
            Some(span) => {
                let line = text.get(..span.start).unwrap_or(text).matches('\n').count() + 1;
                format!("line {line}: {message}")
            }
            None => message,
        };
        SettingsError::Parse {
            path: path.to_path_buf(),
            message,
        }
    };
    let mut table: toml::Table =
        toml::from_str(text).map_err(|error| syntax(error.message().to_owned(), error.span()))?;
    let written = view::Written::new(table.clone());
    expand::expand(&mut table, var, problems);
    let key_written = table
        .get("server")
        .and_then(toml::Value::as_table)
        .is_some_and(|server| server.contains_key("api_key"));
    let kept = schema::check(&mut table, problems, notes);
    rules::check(&table, &kept, problems);
    self::online::check(&table, on_disk, &kept, problems);
    model_edits::check(&table, on_disk, &kept, problems);
    // Read after the references are resolved: the message quotes them as
    // written (S-2.12).
    let used = expand::used(&[written.table()], var);
    let document: Document =
        toml::Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| {
                syntax(expand::written_back(error.message(), &used), None)
            })?;
    model_paths::check_model_paths(&document.local_model, &kept, problems, notes);
    Ok((document, key_written, written))
}

use std::io;
/// Why the settings could not be had.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SettingsError {
    /// The settings folder could not be made.
    #[error("cannot make the settings folder {}", path.display())]
    Folder {
        /// The folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file could not be read.
    #[error("cannot read config file {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The first-run file could not be written.
    #[error("cannot write the first-run config file {}", path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// No random key could be made.
    #[error("cannot make a random key: {0}")]
    Random(String),
    /// The file is not TOML of the right shape.
    #[error("in config file {}: {message}", path.display())]
    Parse {
        /// The file.
        path: PathBuf,
        /// What the TOML reader said.
        message: String,
    },
    /// The file's own path names another computer or a device (S-2.18):
    /// S-2.18's message.
    #[error("{0}")]
    Refused(String),
    /// The file breaks the checks (S-2.4's message form).
    #[error("in config file {}: {} problem(s): {}", path.display(), problems.len(), problems.joined())]
    Invalid {
        /// The file.
        path: PathBuf,
        /// Every problem found, each where it is (E-1.5).
        problems: Problems,
    },
}

/// Whether the key `piece` (as written, maybe quoted) names a table whose
/// values are keys: `headers` or `env` (OVERNIGHT-DECISIONS.md 397).
fn holds_keys(piece: &str) -> bool {
    self::view::holds_keys(piece.trim().trim_matches(['"', '\'']))
}

/// The pieces of the written `value` to hide: all of it, and each piece
/// between quotes, brackets, commas and spaces; in an inline table of keys
/// (`in_table`), only what follows each name's `=`.
fn pieces_of<'a>(value: &'a str, in_table: bool, pieces: &mut Vec<&'a str>) {
    pieces.push(value.trim());
    let inline = in_table && value.trim_start().starts_with('{');
    for item in value.split([',', '{', '}', '[', ']']) {
        let item = match item.split_once('=') {
            Some((_, after)) if inline => after,
            _ => item,
        };
        pieces.extend(
            item.split(|c: char| c.is_whitespace() || "\"'".contains(c))
                .filter(|piece| !piece.is_empty()),
        );
    }
}

/// `message` with every value written for an `api_key` or a `token` (the
/// Hugging Face token), or in a `headers` or `env` table, in `text`
/// replaced by `<redacted>`, so a TOML error that quotes a wrongly written
/// secret never shows it (S-3.15). Each piece of such a value (between
/// quotes, brackets, commas and spaces) is hidden, longest first; the
/// names in a `headers` or `env` table stay.
pub(crate) fn hide_written_keys(message: &str, text: &str) -> String {
    let mut pieces: Vec<&str> = Vec::new();
    // Whether the lines are in a `[... .headers]` or `[... .env]` table.
    let mut in_keys = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            let name = trimmed.trim_start_matches('[');
            let name = name.split(']').next().unwrap_or(name);
            in_keys = name.split('.').any(holds_keys);
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let last = name.rsplit('.').next().unwrap_or(name);
        let in_table = name.split('.').any(holds_keys);
        let key = matches!(last.trim().trim_matches(['"', '\'']), "api_key" | "token");
        if key || in_table || in_keys {
            pieces_of(value, in_table, &mut pieces);
        }
    }
    pieces.sort_by_key(|piece| std::cmp::Reverse(piece.len()));
    let mut message = message.to_owned();
    for piece in pieces.into_iter().filter(|piece| !piece.is_empty()) {
        message = message.replace(piece, crate::log::mask::REDACTED);
    }
    message
}

use tracing::level_filters::LevelFilter;
/// `[server] lan_port` when left out (S-2.28).
pub(crate) const DEFAULT_LAN_PORT: u16 = 8090;

/// `[server]` as written.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Server {
    bind: Option<String>,
    pub(crate) api_key: Option<String>,
    max_request_mb: Option<u64>,
    trust_loopback: Option<bool>,
    lan_access: Option<bool>,
    lan_port: Option<u16>,
    log_level: Option<String>,
    cloud_models_url: Option<String>,
    request_monitor: Option<bool>,
    cors_origins: Option<Vec<String>>,
    public_tunnel: Option<bool>,
}

/// `[server]` defaulted and checked; `bind` and `api_key` are `None` when
/// they have a problem, which is added to the problems.
#[derive(Debug)]
pub(crate) struct CheckedServer {
    pub(crate) bind: Option<SocketAddr>,
    pub(crate) api_key: Option<ApiKey>,
    /// The largest request body, in bytes.
    pub(crate) request_limit: usize,
    pub(crate) trust_loopback: bool,
    /// The home-network port while `lan_access` is on.
    pub(crate) home_network: Option<u16>,
    /// How much the log records (E-1.23).
    pub(crate) log_level: LevelFilter,
    /// `cloud_models_url`, when written and not blank (E-1.23).
    pub(crate) cloud_models_url: Option<String>,
    /// `request_monitor`, default true (S-2.21, S-21.14).
    pub(crate) request_monitor: bool,
    /// `cors_origins`, default empty (S-3.19).
    pub(crate) cors_origins: Vec<String>,
    /// `public_tunnel`, default false (S-3.21).
    pub(crate) public_tunnel: bool,
}

impl Server {
    /// Every value, defaulted and checked. Each problem is added to
    /// `problems`. A key not written at all is no problem: the Gateway then
    /// uses its own (S-2.15).
    pub(crate) fn checked(self, problems: &mut Problems) -> CheckedServer {
        let bind_text = self.bind.as_deref().unwrap_or(DEFAULT_BIND);
        let bind = bind_text.trim().parse::<SocketAddr>().ok();
        if bind.is_none() {
            problems.at(Place::key(&["server", "bind"]), format!(
                "server.bind: expected an address and port such as {DEFAULT_BIND}, found {bind_text:?}"
            ));
        }
        let key_at = || Place::key(&["server", "api_key"]);
        let api_key = match self.api_key {
            None => None,
            Some(key) if key.is_empty() => {
                problems.at(key_at(), "server.api_key must not be empty");
                None
            }
            Some(key) if key.contains(['\r', '\n']) => {
                problems.at(key_at(), "server.api_key must not hold a line break");
                None
            }
            Some(key) => Some(ApiKey(key)),
        };
        let request_limit = self
            .max_request_mb
            .unwrap_or(DEFAULT_MAX_REQUEST_MB)
            .saturating_mul(1024 * 1024);
        // The values are checked before (`super::keys`).
        let log_level = match self.log_level.as_deref() {
            Some("error") => LevelFilter::ERROR,
            Some("warn") => LevelFilter::WARN,
            Some("debug") => LevelFilter::DEBUG,
            Some("trace") => LevelFilter::TRACE,
            _ => LevelFilter::INFO,
        };
        CheckedServer {
            log_level,
            request_monitor: self.request_monitor.unwrap_or(true),
            cors_origins: self.cors_origins.unwrap_or_default(),
            public_tunnel: self.public_tunnel.unwrap_or(false),
            cloud_models_url: self
                .cloud_models_url
                .map(|url| url.trim().to_owned())
                .filter(|url| !url.is_empty()),
            bind,
            api_key,
            request_limit: usize::try_from(request_limit).unwrap_or(usize::MAX),
            trust_loopback: self.trust_loopback.unwrap_or(true),
            home_network: self
                .lan_access
                .unwrap_or(false)
                .then(|| self.lan_port.unwrap_or(DEFAULT_LAN_PORT)),
        }
    }
}

/// `[timeouts] load_stall_seconds` when left out (S-2.22).
pub(crate) const DEFAULT_LOAD_STALL_SECONDS: u64 = 600;

/// `[timeouts] load_max_seconds` when left out (S-2.22).
pub(crate) const DEFAULT_LOAD_MAX_SECONDS: u64 = 3600;

/// `[timeouts] keepalive_seconds` when left out (S-2.22).
pub(crate) const DEFAULT_KEEPALIVE_SECONDS: u64 = 5;

/// `[timeouts] first_token_seconds` when left out (S-2.22): 20 minutes.
pub(crate) const DEFAULT_FIRST_TOKEN_SECONDS: u64 = 1200;

/// `[timeouts] stream_stall_seconds` when left out (S-2.22): 2 minutes.
pub(crate) const DEFAULT_STREAM_STALL_SECONDS: u64 = 120;

/// `[timeouts]` as written.
#[derive(Debug, Default, Deserialize)]
#[expect(
    clippy::struct_field_names,
    reason = "the fields are the settings file's key names (S-2.22)"
)]
pub(crate) struct Timeouts {
    load_stall_seconds: Option<i64>,
    load_max_seconds: Option<i64>,
    keepalive_seconds: Option<i64>,
    first_token_seconds: Option<i64>,
    stream_stall_seconds: Option<i64>,
}

/// `[timeouts]` defaulted and checked, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CheckedTimeouts {
    pub(crate) load_stall: u64,
    pub(crate) load_max: u64,
    pub(crate) keepalive: u64,
    /// 0 = no limit.
    pub(crate) first_token: u64,
    pub(crate) stream_stall: u64,
}

impl Timeouts {
    /// Every value, defaulted and checked; each problem is added to
    /// `problems` (S-2.4).
    pub(crate) fn checked(&self, problems: &mut Problems) -> CheckedTimeouts {
        let mut get = |key, value, default| at_least_one(key, value, default, problems);
        let load_stall = get(
            "load_stall_seconds",
            self.load_stall_seconds,
            DEFAULT_LOAD_STALL_SECONDS,
        );
        let load_max = get(
            "load_max_seconds",
            self.load_max_seconds,
            DEFAULT_LOAD_MAX_SECONDS,
        );
        let keepalive = get(
            "keepalive_seconds",
            self.keepalive_seconds,
            DEFAULT_KEEPALIVE_SECONDS,
        );
        let stream_stall = get(
            "stream_stall_seconds",
            self.stream_stall_seconds,
            DEFAULT_STREAM_STALL_SECONDS,
        );
        let first_token = match self.first_token_seconds.map(u64::try_from) {
            None => DEFAULT_FIRST_TOKEN_SECONDS,
            Some(Ok(value)) => value,
            Some(Err(_)) => {
                problems.at(
                    Place::key(&["timeouts", "first_token_seconds"]),
                    "timeouts.first_token_seconds: expected a whole number, 0 or more",
                );
                DEFAULT_FIRST_TOKEN_SECONDS
            }
        };
        CheckedTimeouts {
            load_stall,
            load_max,
            keepalive,
            first_token,
            stream_stall,
        }
    }
}

/// `[timeouts] <key>`: `value`, or `default` when left out; a value below 1
/// is a problem (S-2.4) and gives `default`.
fn at_least_one(key: &str, value: Option<i64>, default: u64, problems: &mut Problems) -> u64 {
    match value.map(u64::try_from) {
        None => default,
        Some(Ok(value)) if value >= 1 => value,
        Some(_) => {
            problems.at(
                Place::key(&["timeouts", key]),
                format!("timeouts.{key} must be at least 1"),
            );
            default
        }
    }
}

/// `[stt] whisper_backend` (S-23.2): which build of the speech runtime to
/// use (S-23.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Backend {
    /// The CUDA build when this computer can run it, else the CPU build.
    #[default]
    Auto,
    /// The CPU build.
    Cpu,
    /// The CUDA build.
    Cuda,
}

/// `[stt]` in effect (S-23.2), each key's default when left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stt {
    /// `window_seconds`: seconds of the latest audio in each pass.
    pub(crate) window_seconds: u64,
    /// `interval_ms`: milliseconds between passes while a take records.
    pub(crate) interval_ms: u64,
    /// `vocabulary`: words both passes are steered toward.
    pub(crate) vocabulary: Vec<String>,
    /// `whisper_backend`.
    pub(crate) backend: Backend,
}

impl Stt {
    /// `[stt]` as the checked `section` gives it; the defaults without one.
    pub(crate) fn of(section: Option<&Table>) -> Self {
        let get = |key: &str| section.and_then(|section| section.get(key));
        // A value below 1 is a problem already (S-23.2).
        let whole = |key: &str, default: u64| {
            get(key)
                .and_then(Value::as_integer)
                .and_then(|value| u64::try_from(value).ok())
                .unwrap_or(default)
        };
        Self {
            window_seconds: whole("window_seconds", 15),
            interval_ms: whole("interval_ms", 500),
            vocabulary: get("vocabulary").and_then(Value::as_array).map_or_else(
                Vec::new,
                |words| {
                    words
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                },
            ),
            backend: match get("whisper_backend").and_then(Value::as_str) {
                Some("cpu") => Backend::Cpu,
                Some("cuda") => Backend::Cuda,
                _ => Backend::Auto,
            },
        }
    }
}

/// A speech model's `role` (S-23.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// Transcribes while a take is still recording.
    Interim,
    /// Transcribes finished stretches of audio again, more accurately.
    Final,
}

/// One `[[stt_model]]` entry (S-23.3): what the speech load needs of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpeechModel {
    /// `name`: the name profiles use, and its `id` in the model list.
    pub(crate) name: String,
    /// `role`.
    pub(crate) role: Role,
    /// `source`: an `https` link or a file on this computer.
    pub(crate) source: String,
    /// `sha256` without surrounding spaces (as S-18.37); `None` when left
    /// out.
    pub(crate) sha256: Option<String>,
}

/// The checked `[[stt_model]]` `entries`, in the file's order.
pub(crate) fn models(entries: &[Table]) -> Vec<SpeechModel> {
    fn text<'e>(entry: &'e Table, key: &str) -> Option<&'e str> {
        entry.get(key).and_then(Value::as_str)
    }
    entries
        .iter()
        .map(|entry| SpeechModel {
            name: text(entry, "name").unwrap_or_default().to_owned(),
            role: match text(entry, "role") {
                Some("final") => Role::Final,
                _ => Role::Interim,
            },
            source: text(entry, "source").unwrap_or_default().to_owned(),
            sha256: text(entry, "sha256").map(|pin| pin.trim().to_owned()),
        })
        .collect()
}

impl Settings {
    /// The speech models the profile `profile` names, in its order
    /// (S-23.3); empty with no profile or no such profile.
    pub(crate) fn speech_models(&self, profile: Option<&str>) -> Vec<SpeechModel> {
        self.profiles
            .iter()
            .find(|entry| Some(entry.name.as_str()) == profile)
            .map_or(&[][..], |entry| entry.models.as_slice())
            .iter()
            .filter_map(|name| self.stt_models.iter().find(|model| model.name == *name))
            .cloned()
            .collect()
    }
}

use self::store::Saved;
/// The saved key's setting (S-2.13).
pub(crate) const SEARCH_KEY: &str = "tools.web_search.api_key";

/// `base_url` when left out (S-23.8).
pub(crate) const DEFAULT_BASE_URL: &str = "https://api.search.brave.com/res/v1";

/// The search provider (S-23.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Provider {
    /// Brave Search.
    Brave,
}

/// The search in effect. Its key is never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WebSearch {
    /// `provider`: only Brave (S-23.8).
    pub(crate) provider: Provider,
    /// `base_url` without surrounding spaces or a trailing `/`.
    pub(crate) base_url: String,
    /// The key in effect (S-2.2); `None` when there is none.
    pub(crate) api_key: Option<String>,
    /// `default_count`: results when a request gives no `count`.
    pub(crate) default_count: u32,
    /// `max_count`: the most results a request can get.
    pub(crate) max_count: u32,
    /// `max_per_host`: the most results from one site.
    pub(crate) max_per_host: u32,
    /// `default_freshness`; `""` for none.
    pub(crate) default_freshness: String,
    /// `default_safesearch`; `""` for the provider's own.
    pub(crate) default_safesearch: String,
    /// `strip_tracking`.
    pub(crate) strip_tracking: bool,
}

impl fmt::Debug for WebSearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSearch")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("default_count", &self.default_count)
            .field("max_count", &self.max_count)
            .field("max_per_host", &self.max_per_host)
            .field("default_freshness", &self.default_freshness)
            .field("default_safesearch", &self.default_safesearch)
            .field("strip_tracking", &self.strip_tracking)
            .finish()
    }
}

impl WebSearch {
    /// The search the checked `[tools]` table sets up, with the file's key
    /// ([`Settings::fill_saved`] adds the saved one); `None` without a
    /// `[tools.web_search]` section.
    pub(crate) fn of(tools: Option<&Table>) -> Option<Self> {
        let section = tools?.get("web_search")?.as_table()?;
        let text = |key: &str| section.get(key).and_then(Value::as_str);
        let count = |key: &str, default: u32| {
            section
                .get(key)
                .and_then(Value::as_integer)
                .and_then(|count| u32::try_from(count).ok())
                .unwrap_or(default)
        };
        let base_url = text("base_url")
            .map(|url| url.trim().trim_end_matches('/'))
            .filter(|url| !url.is_empty())
            .unwrap_or(DEFAULT_BASE_URL);
        Some(Self {
            provider: Provider::Brave,
            base_url: base_url.to_owned(),
            api_key: text("api_key")
                .filter(|key| !key.trim().is_empty())
                .map(str::to_owned),
            default_count: count("default_count", 10),
            max_count: count("max_count", 20),
            max_per_host: count("max_per_host", 2),
            default_freshness: text("default_freshness").unwrap_or_default().to_owned(),
            default_safesearch: text("default_safesearch").unwrap_or_default().to_owned(),
            strip_tracking: section
                .get("strip_tracking")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        })
    }
}

impl Settings {
    /// Takes `saved`, the keys saved from the Settings page as just read
    /// (at start-up or after an apply, S-2.13), into these settings: each
    /// connection and the web search with no key in the file uses its
    /// saved key when it can be read (S-2.2, S-2.14).
    pub(crate) fn fill_saved(&mut self, saved: Saved) {
        self.online.fill_saved(&saved);
        if let Some(search) = &mut self.web_search
            && search.api_key.is_none()
        {
            search.api_key = saved
                .value(SEARCH_KEY)
                .filter(|key| !key.trim().is_empty())
                .map(str::to_owned);
        }
        self.saved = saved;
    }

    /// The provider keys in effect: each connection's and the web
    /// search's, for the log to hide (S-3.15).
    pub(crate) fn provider_keys(&self) -> Vec<&str> {
        self.online
            .endpoints
            .iter()
            .filter_map(|endpoint| endpoint.api_key.as_deref())
            .chain(self.web_search.iter().filter_map(|s| s.api_key.as_deref()))
            .collect()
    }
}

/// Whether `text` is a freshness S-23.8 and S-23.9 accept, other than
/// `""`: `pd`, `pw`, `pm`, `py` or `YYYY-MM-DDtoYYYY-MM-DD`.
pub(crate) fn is_freshness(text: &str) -> bool {
    matches!(text, "pd" | "pw" | "pm" | "py")
        || text
            .split_once("to")
            .is_some_and(|(from, to)| is_date(from) && is_date(to))
}

/// Whether `text` is written `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

#[cfg(test)]
#[path = "settings-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "settings/checks-tests.rs"]
mod checks_tests;

#[cfg(test)]
#[path = "settings/embedding-tests.rs"]
mod embedding_tests;

#[cfg(test)]
#[path = "settings-alias-tests.rs"]
mod alias_tests;

#[cfg(test)]
#[path = "settings-hide-tests.rs"]
mod hide_tests;

#[cfg(test)]
#[path = "settings-server-tests.rs"]
mod server_tests;

#[cfg(test)]
#[path = "settings-speech-tests.rs"]
mod speech_tests;

#[cfg(test)]
#[path = "settings-web_search-tests.rs"]
mod web_search_tests;
