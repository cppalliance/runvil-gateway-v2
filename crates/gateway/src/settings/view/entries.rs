//! Every setting `GET /admin/config` gives an entry (S-2.6): those of
//! S-2.21 to S-2.31, S-23.2 and S-23.8, each with its default, when a
//! change takes effect (its entry's "Takes effect" words, read as one
//! `applies` value), whether only a hand edit changes it (S-2.11) and
//! whether it is a secret (S-2.12). Keys accepted with no effect (S-2.32)
//! have none. Each `[[endpoint]]`'s key and each local model's `env`
//! (S-11.24) are added per entry ([`super::report`]).

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
/// When a change takes effect (S-2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Applies {
    /// At apply.
    Apply,
    /// From the next request.
    NextRequest,
    /// At a model's next load.
    NextLoad,
    /// From the next download.
    NextDownload,
    /// At the next start.
    NextStart,
}

impl Applies {
    /// The one value a "Takes effect" entry gives (S-2.6): read from its
    /// first words; the words after them only explain it.
    pub(crate) fn from_words(words: &str) -> Option<Self> {
        let words = words.trim().to_lowercase();
        [
            ("apply", Self::Apply),
            ("at apply", Self::Apply),
            ("next request", Self::NextRequest),
            ("next load", Self::NextLoad),
            ("next download", Self::NextDownload),
            ("next start", Self::NextStart),
        ]
        .into_iter()
        .find(|(first, _)| {
            words
                .strip_prefix(first)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ';', ':', '(']))
        })
        .map(|(_, applies)| applies)
    }
}

/// Where a setting's value comes from (S-2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    /// The command line, for this run only.
    CommandLine,
    /// `gateway.toml`.
    File,
    /// An environment variable.
    Environment,
    /// A key saved from the Settings page.
    Stored,
    /// The built-in default.
    Default,
}

/// A setting's built-in default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Builtin {
    /// This JSON value.
    Json(&'static str),
    /// `<home>/.runvil` (`[local] cache_dir`, S-2.23).
    StateDir,
    /// `<cache_dir>/models` (`[local] model_storage_dir`, S-2.23).
    ModelsUnderCache,
    /// `<home>/.cache/huggingface/hub` (`[hf] cache_dir`, S-2.17).
    HfCache,
}

/// One setting of the spec's tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Setting {
    /// `<section>.<key>`.
    pub(crate) name: &'static str,
    /// Its default.
    pub(crate) default: Builtin,
    /// Its "Takes effect" words, as the spec gives them.
    pub(crate) takes_effect: &'static str,
    /// Whether only a hand edit changes it (S-2.11).
    pub(crate) hand_edit: bool,
    /// Whether it is a secret (S-2.12).
    pub(crate) secret: bool,
}

impl Setting {
    /// Its `applies` value; `next_start` if the words were unknown, or
    /// while this build does not yet take it while running
    /// ([`crate::settings::live::NOT_YET_LIVE`]).
    pub(crate) fn applies(&self) -> Applies {
        if crate::settings::live::not_yet_live(self.name) {
            return Applies::NextStart;
        }
        Applies::from_words(self.takes_effect).unwrap_or(Applies::NextStart)
    }
}

/// An ordinary setting.
const fn plain(name: &'static str, default: &'static str, takes_effect: &'static str) -> Setting {
    Setting {
        name,
        default: Builtin::Json(default),
        takes_effect,
        hand_edit: false,
        secret: false,
    }
}

/// A setting only a hand edit changes (S-2.11).
const fn by_hand(name: &'static str, default: Builtin) -> Setting {
    Setting {
        name,
        default,
        takes_effect: "Next start; hand edit only",
        hand_edit: true,
        secret: false,
    }
}

/// A secret (S-2.12).
const fn secret(name: &'static str, takes_effect: &'static str, hand_edit: bool) -> Setting {
    Setting {
        name,
        default: Builtin::Json("null"),
        takes_effect,
        hand_edit,
        secret: true,
    }
}

/// The "Takes effect" words of every `[stt]` setting (S-23.2).
const STT: &str = "Next start";

/// The "Takes effect" words of `[tools.web_search]` (S-23.8).
const SEARCH: &str = "Apply";

/// Every setting of S-2.21 to S-2.31, S-23.2 and S-23.8, and the log level
/// (E-1.23), in the spec's order.
pub(crate) const SETTINGS: &[Setting] = &[
    by_hand("server.bind", Builtin::Json("\"127.0.0.1:0\"")),
    secret("server.api_key", "Next start; hand edit only", true),
    by_hand("server.trust_loopback", Builtin::Json("true")),
    plain("server.request_monitor", "true", "Next request"),
    plain("server.lan_access", "false", "Apply"),
    plain("server.lan_port", "8090", "Apply"),
    plain("server.max_request_mb", "64", "Next request"),
    plain("server.public_tunnel", "false", "Apply"),
    plain("server.cors_origins", "[]", "Apply"),
    plain("server.log_level", "\"info\"", "Apply"),
    plain(
        "server.cloud_models_url",
        "\"https://github.com/cppalliance/runvil-cloud-providers/releases/download/models/cloud-provider-models.json\"",
        "Next download",
    ),
    plain("timeouts.load_stall_seconds", "600", "Next load"),
    plain("timeouts.load_max_seconds", "3600", "Next load"),
    plain("timeouts.first_token_seconds", "1200", "Next request"),
    plain("timeouts.stream_stall_seconds", "120", "Next request"),
    plain("timeouts.keepalive_seconds", "5", "Next request"),
    plain("timeouts.queue_wait_seconds", "0", "Next request"),
    by_hand("local.cache_dir", Builtin::StateDir),
    Setting {
        name: "local.model_storage_dir",
        default: Builtin::ModelsUnderCache,
        takes_effect: "Next download (`next_download`); listings and Remove from disk use it from then on",
        hand_edit: false,
        secret: false,
    },
    by_hand("local.llama_server_path", Builtin::Json("null")),
    plain("local.scan_dirs", "[]", "Apply"),
    plain("local.max_loaded_models", "1", "Next load"),
    plain("local.max_queue", "null", "Next load"),
    plain("local.idle_unload_seconds", "0", "Apply"),
    plain("local.load_on_request", "false", "Next request"),
    plain("local.idle_unload_save_slots", "true", "Apply"),
    plain("local.idle_unload_requested_only", "false", "Apply"),
    plain("local.pin_in_memory", "false", "Next load"),
    plain("local.reserve_ram", "true", "Next load"),
    plain("local.co_residency", "\"off\"", "Next load"),
    plain("local.vram_fraction", "0.97", "Next load"),
    plain("local.stats_interval_seconds", "10", "Apply"),
    plain("local.embedding_model", "null", "Apply"),
    plain("local.embedding_device", "\"auto\"", "Apply"),
    plain(
        "downloads.hub",
        "null",
        "Apply: the next listing or download uses it",
    ),
    plain("downloads.transport", "\"auto\"", "Next download"),
    plain(
        "downloads.speed_limit_mbps",
        "0",
        "Next download; running ones keep their speed",
    ),
    plain("downloads.on_request", "false", "Next request"),
    by_hand("hf.base_url", Builtin::Json("\"https://huggingface.co\"")),
    Setting {
        name: "hf.cache_dir",
        default: Builtin::HfCache,
        takes_effect: "Apply",
        hand_edit: false,
        secret: false,
    },
    secret("hf.token", "Next request (to Hugging Face)", false),
    plain("ui.favorite_models", "[]", "Apply"),
    plain("stt.window_seconds", "15", STT),
    plain("stt.interval_ms", "500", STT),
    plain("stt.vocabulary", "[]", STT),
    plain("stt.whisper_backend", "\"auto\"", STT),
    plain("tools.web_search.provider", "null", SEARCH),
    secret("tools.web_search.api_key", SEARCH, false),
    plain(
        "tools.web_search.base_url",
        "\"https://api.search.brave.com/res/v1\"",
        SEARCH,
    ),
    plain("tools.web_search.default_count", "10", SEARCH),
    plain("tools.web_search.max_count", "20", SEARCH),
    plain("tools.web_search.max_per_host", "2", SEARCH),
    plain("tools.web_search.default_freshness", "\"\"", SEARCH),
    plain("tools.web_search.default_safesearch", "\"\"", SEARCH),
    plain("tools.web_search.strip_tracking", "true", SEARCH),
];

/// One setting's entry in `GET /admin/config` (S-2.6).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[schemars(rename = "SettingEntry")]
pub(crate) struct Entry {
    /// The value in effect now; a secret has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "any_json")]
    pub(crate) value: Option<Value>,
    /// The built-in default.
    #[schemars(schema_with = "any_json")]
    pub(crate) default: Value,
    /// Where the value comes from (S-2.2).
    pub(crate) source: Source,
    /// When a change takes effect.
    pub(crate) applies: Applies,
    /// Whether it can be changed through the Gateway: not for the settings
    /// only a hand edit changes (S-2.11, S-11.24), nor while an
    /// environment variable decides it.
    pub(crate) changeable: bool,
    /// A secret's state (S-2.12); only for secrets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<crate::settings::view::Status>,
    /// A secret's hint (S-2.12), null when there is none; only for secrets.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[expect(
        clippy::option_option,
        reason = "left out for settings that are not secrets, null for a secret with no value (S-2.12)"
    )]
    pub(crate) hint: Option<Option<String>>,
    /// The Hugging Face cache's report (S-2.17); only for `hf.cache_dir`.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub(crate) cache: Option<crate::settings::view::HfCacheReport>,
    /// Each scan folder in effect, with its status and models (S-19.18);
    /// only for `local.scan_dirs`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) folders: Option<Vec<crate::library::disk::scan::Folder>>,
    /// The public address's `state`, `address` and `error` (S-3.21);
    /// only for `server.public_tunnel`.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub(crate) tunnel: Option<crate::tunnel::Report>,
}

/// The shape of a setting's value: any JSON value.
pub(crate) fn any_json(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "number", "boolean", "null", "array", "object"]
    })
}

#[cfg(test)]
#[path = "entries-tests.rs"]
mod tests;
