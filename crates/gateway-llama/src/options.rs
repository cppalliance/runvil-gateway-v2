//! CLI option and environment builder for `llama-server` (`S-11.3` to `S-11.11`,
//! `S-11.18`, `S-11.19`, `S-11.23`, `S-15.33`, `S-15.44`).

use crate::extra_args::{last_use, read_option};
use crate::help::{self, Help, Listed};
use crate::server::{Override, path_for};
use gateway_platform::same_env_var;
use serde::{Deserialize, de::IgnoredAny};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `gpu_layers` setting for a local model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "LayersValue")]
pub enum GpuLayers {
    /// `"auto"` or omitted.
    #[default]
    Auto,
    /// `-1`: `llama.cpp` fits layers on its own.
    LlamaCpp,
    /// Explicit non-negative layer count.
    Layers(u32),
}

impl GpuLayers {
    /// Setting value used by fallback placement (`None` for `Auto`, `-1` for
    /// `LlamaCpp`, else `Some(layers)`).
    #[must_use]
    pub fn setting(self) -> Option<i64> {
        match self {
            Self::Auto => None,
            Self::LlamaCpp => Some(-1),
            Self::Layers(layers) => Some(i64::from(layers)),
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LayersValue {
    Number(i64),
    Text(IgnoredAny),
}

impl From<LayersValue> for GpuLayers {
    fn from(value: LayersValue) -> Self {
        match value {
            LayersValue::Number(-1) => Self::LlamaCpp,
            LayersValue::Number(n) => u32::try_from(n).map_or(Self::Auto, Self::Layers),
            LayersValue::Text(_) => Self::Auto,
        }
    }
}

/// `[local]` `pin_in_memory` and `reserve_ram` memory-retention policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    /// `[local] pin_in_memory`.
    pub pin_in_memory: bool,
    /// `[local] reserve_ram`.
    pub reserve_ram: bool,
}

impl Default for Hold {
    fn default() -> Self {
        Self {
            pin_in_memory: false,
            reserve_ram: true,
        }
    }
}

/// Model `chat_template_file` setting after blank/`builtin:` classification.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TemplateSource<'a> {
    /// Unset, blank, or non-string.
    #[default]
    NotSet,
    /// `builtin:` prefix (accepted, passes no flag).
    Builtin,
    /// Explicit path string.
    Path(&'a str),
}

/// Expands a leading `~` (`~`, `~/...`, `~\...`) in `path` against `home`.
#[must_use]
pub fn template_path(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(path),
    }
}

/// Borrowed view of a model's `llama-server` CLI and environment configuration,
/// decoupling `gateway-llama` from `gateway`'s TOML settings structs.
#[derive(Debug, Clone, Copy)]
pub struct ModelArgsSpec<'a> {
    /// Model name.
    pub name: &'a str,
    /// `-c` context size.
    pub context: Option<u32>,
    /// `--parallel` slot count.
    pub parallel: Option<u32>,
    /// GPU layer placement.
    pub gpu_layers: GpuLayers,
    /// Whether flash attention is desired (`true` by default).
    pub flash_attention: bool,
    /// Normalized KV key cache format (`f16`, `q8_0`, etc.).
    pub key_format: Option<&'a str>,
    /// Normalized KV value cache format.
    pub value_format: Option<&'a str>,
    /// `--batch-size`.
    pub n_batch: Option<u32>,
    /// `--ubatch-size`.
    pub n_ubatch: Option<u32>,
    /// `--ctx-checkpoints` / `--swa-checkpoints`.
    pub ctx_checkpoints: Option<u32>,
    /// `--cache-ram` in MiB.
    pub cache_ram: Option<i64>,
    /// `--n-predict`.
    pub n_predict: Option<i64>,
    /// Normalized `memory_mapping` (`None` for `auto`).
    pub memory_mapping: Option<&'static str>,
    /// Non-empty inline `chat_template` text, if set.
    pub chat_template: Option<&'a str>,
    /// `chat_template_file` source.
    pub template_file: TemplateSource<'a>,
    /// Raw `extra_args` list.
    pub extra_args: &'a [String],
    /// Environment `(key, value)` pairs configured on the model.
    pub env: &'a [(String, String)],
}

impl Default for ModelArgsSpec<'_> {
    fn default() -> Self {
        Self {
            name: "",
            context: None,
            parallel: None,
            gpu_layers: GpuLayers::Auto,
            flash_attention: true,
            key_format: None,
            value_format: None,
            n_batch: None,
            n_ubatch: None,
            ctx_checkpoints: None,
            cache_ram: None,
            n_predict: None,
            memory_mapping: None,
            chat_template: None,
            template_file: TemplateSource::NotSet,
            extra_args: &[],
            env: &[],
        }
    }
}

/// Computed `llama-server` command-line arguments and environment overrides for
/// one load. `Debug` redacts environment variable values (`"***"`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LoadOptions {
    pub(crate) args: Vec<OsString>,
    pub(crate) env: Vec<(OsString, OsString)>,
    pub(crate) removed_env: Vec<OsString>,
    pub(crate) extra_args: Vec<String>,
    pub(crate) template: Option<Override>,
}

impl fmt::Debug for LoadOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env: Vec<(&OsString, &str)> = self.env.iter().map(|(name, _)| (name, "***")).collect();
        formatter
            .debug_struct("LoadOptions")
            .field("args", &self.args)
            .field("env", &env)
            .field("removed_env", &self.removed_env)
            .field("extra_args", &self.extra_args)
            .field(
                "template",
                &self.template.as_ref().map(|template| &template.path),
            )
            .finish()
    }
}

impl LoadOptions {
    /// Computed CLI arguments after the fixed `-m... --no-webui` prefix.
    #[must_use]
    pub fn args(&self) -> &[OsString] {
        &self.args
    }

    fn pair(&mut self, name: &str, value: &dyn fmt::Display) {
        self.args.push(name.into());
        self.args.push(value.to_string().into());
    }

    fn embedding_mode(&mut self) {
        self.mode("--embeddings", ["--embedding", "--embeddings"]);
    }

    fn rerank_mode(&mut self) {
        self.mode("--reranking", ["--rerank", "--reranking"]);
    }

    fn mode(&mut self, option: &str, written: [&str; 2]) {
        if self.extra_args.iter().any(|arg| written.contains(&&**arg)) {
            return;
        }
        let at = self.args.len().saturating_sub(self.extra_args.len());
        self.args.insert(at, option.into());
        tracing::info!("starting in {} mode ({option})", &option[2..]);
    }

    fn fixed_layers(&mut self, layers: i64) {
        let own = self.args.len().saturating_sub(self.extra_args.len());
        let mut kept: Vec<OsString> = Vec::new();
        let mut skip = false;
        for arg in self.args.drain(..own) {
            if skip {
                skip = false;
            } else if arg == "--fit" || arg == "--n-gpu-layers" {
                skip = true;
            } else {
                kept.push(arg);
            }
        }
        kept.extend([
            "--n-gpu-layers".into(),
            layers.to_string().into(),
            "--fit".into(),
            "off".into(),
        ]);
        self.args.splice(0..0, kept);
    }

    /// Whether two `LoadOptions` produce the exact same command line, inline
    /// template file, and environment variable map.
    #[must_use]
    pub fn same_start(&self, other: &Self) -> bool {
        self.args == other.args
            && self.template == other.template
            && self.environment() == other.environment()
    }

    fn environment(&self) -> BTreeMap<&OsString, Option<&OsString>> {
        let mut variables = BTreeMap::new();
        for name in &self.removed_env {
            variables.insert(name, None);
        }
        for (name, value) in &self.env {
            variables.insert(name, Some(value));
        }
        variables
    }
}

/// Build/runtime context combined with a [`ModelArgsSpec`] to produce
/// [`LoadOptions`].
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    /// Probed `--help` capabilities.
    pub help: Arc<Help>,
    /// `[local]` memory-retention settings.
    pub hold: Hold,
    /// Optional `--slot-save-path` directory.
    pub slots: Option<PathBuf>,
    /// User home directory for `~` expansion.
    pub home: PathBuf,
    /// Directory where inline `chat_template` files are written.
    pub templates: PathBuf,
    /// Whether the model starts in `--embeddings` mode.
    pub embedding: bool,
    /// Whether the model starts in `--reranking` mode.
    pub rerank: bool,
    /// Fixed `--n-gpu-layers` override for the default embedding helper.
    pub helper_layers: Option<i64>,
}

impl Inputs {
    /// Builds complete [`LoadOptions`] for `model`.
    #[must_use]
    pub fn options(&self, model: &ModelArgsSpec<'_>) -> LoadOptions {
        let mut options = build(
            model,
            self.hold,
            &self.help,
            self.slots.as_deref(),
            (&self.home, &self.templates),
        );
        if self.embedding {
            options.embedding_mode();
        }
        if self.rerank {
            options.rerank_mode();
        }
        if let Some(layers) = self.helper_layers {
            options.fixed_layers(layers);
        }
        options
    }
}

/// Inline `chat_template` that actually takes effect for a model (`None` when
/// unset/blank or overridden by `--chat-template` / `--chat-template-file` in
/// `extra_args`).
#[must_use]
pub fn effective_chat_template<'a>(
    chat_template: Option<&'a str>,
    extra_args: &[String],
) -> Option<&'a str> {
    chat_template.filter(|_| !Given(extra_args).sets(TEMPLATE))
}

pub(crate) fn build(
    model: &ModelArgsSpec<'_>,
    hold: Hold,
    help: &Help,
    slots: Option<&Path>,
    (home, templates): (&Path, &Path),
) -> LoadOptions {
    let in_memory = held(model.extra_args, hold, model.memory_mapping, help);
    let given = Given(&in_memory.extra_args);
    let mut options = LoadOptions::default();
    if let Some(context) = model.context
        && !given.sets(CONTEXT)
    {
        options.pair("-c", &context);
    }
    if let Some(parallel) = model.parallel {
        options.pair("--parallel", &parallel);
    }
    if !given.sets(LAYERS) {
        layers(&mut options, model.gpu_layers, help);
    }
    let env_sets_cuda = model
        .env
        .iter()
        .any(|(name, _)| same_env_var(name, "CUDA_VISIBLE_DEVICES"));
    if model.gpu_layers == GpuLayers::Layers(0) && !env_sets_cuda {
        options
            .env
            .push(("CUDA_VISIBLE_DEVICES".into(), "-1".into()));
    }
    let on = if let Some(on) = given.flash_attention() {
        on
    } else {
        let wanted = model.flash_attention;
        let flash_attention = help::flash_attention(help, wanted);
        let on = wanted && !flash_attention.is_empty();
        options.args.extend(flash_attention);
        on
    };
    options.args.extend(help::memory_formats(
        help,
        on,
        model.key_format.filter(|_| !given.sets(KEY_FORMAT)),
        model.value_format.filter(|_| !given.sets(VALUE_FORMAT)),
    ));
    add(&mut options, model, help, given);
    options.args.extend(in_memory.args);
    if let Some(longest) = model.n_predict.filter(|longest| *longest != -1) {
        options.pair("--n-predict", &longest);
    }
    if let Some(text) = effective_chat_template(model.chat_template, model.extra_args) {
        options.template = Some(Override {
            path: path_for(templates, model.name),
            text: text.to_owned(),
            at: options.args.len(),
        });
    } else if let TemplateSource::Path(path) = model.template_file
        && !given.sets(TEMPLATE)
    {
        options.args.push("--chat-template-file".into());
        options.args.push(template_path(path, home).into());
    }
    let (metrics, context_shift) = (given.sets(METRICS), given.sets(CONTEXT_SHIFT));
    options.args.extend(
        help::start_up_defaults(help, slots)
            .into_iter()
            .filter(|arg| !(metrics && arg == "--metrics"))
            .filter(|arg| !(context_shift && arg == "--no-context-shift")),
    );
    options
        .args
        .extend(in_memory.extra_args.iter().map(OsString::from));
    options.extra_args = in_memory.extra_args;
    options.removed_env = in_memory.removed_env;
    options.env.extend(
        model
            .env
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value))),
    );
    options
}

fn layers(options: &mut LoadOptions, gpu_layers: GpuLayers, help: &Help) {
    let fit = !matches!(help.option("--fit"), Listed::No);
    match gpu_layers {
        GpuLayers::Auto | GpuLayers::LlamaCpp => {
            if fit {
                options.pair("--fit", &"on");
            }
        }
        GpuLayers::Layers(layers) => {
            options.pair("--n-gpu-layers", &layers);
            if fit {
                options.pair("--fit", &"off");
            }
        }
    }
}

pub(crate) fn add(
    options: &mut LoadOptions,
    model: &ModelArgsSpec<'_>,
    help: &Help,
    given: Given<'_>,
) {
    let name = model.name;
    if let Some(batch) = model.n_batch
        && !given.sets(BATCH)
    {
        let own = help::default_parallel_slots(help);
        let slots = given.slots(own).or(model.parallel).unwrap_or(own);
        options.pair("--batch-size", &batch.max(2).max(slots));
    }
    if let Some(micro) = model.n_ubatch
        && !given.sets(MICRO_BATCH)
    {
        options.pair("--ubatch-size", &micro);
    }
    if let Some(checkpoints) = model.ctx_checkpoints
        && !given.sets(CHECKPOINTS)
    {
        match (
            help.option("--ctx-checkpoints"),
            help.lists("--swa-checkpoints"),
        ) {
            (Listed::Unknown | Listed::Yes { .. }, _) => {
                options.pair("--ctx-checkpoints", &checkpoints);
            }
            (Listed::No, true) => options.pair("--swa-checkpoints", &checkpoints),
            (Listed::No, false) => tracing::info!(
                "model \"{name}\": ctx_checkpoints is not passed: this llama-server has neither --ctx-checkpoints nor --swa-checkpoints"
            ),
        }
    }
    if let Some(cache) = model.cache_ram
        && !given.sets(CACHE_RAM)
    {
        if matches!(help.option("--cache-ram"), Listed::No) {
            tracing::info!(
                "model \"{name}\": cache_ram is not passed: this llama-server has no --cache-ram"
            );
        } else {
            options.pair("--cache-ram", &cache);
        }
    }
}

pub(crate) const CONTEXT: &[&str] = &["-c", "--ctx-size"];
pub(crate) const LAYERS: &[&str] = &["-ngl", "--gpu-layers", "--n-gpu-layers", "--fit", "-fit"];
const FLASH_ATTENTION: &[&str] = &["-fa", "--flash-attn"];
pub(crate) const KEY_FORMAT: &[&str] = &["-ctk", "--cache-type-k"];
pub(crate) const VALUE_FORMAT: &[&str] = &["-ctv", "--cache-type-v"];
pub(crate) const METRICS: &[&str] = &["--metrics", "--no-metrics"];
pub(crate) const CONTEXT_SHIFT: &[&str] = &["--context-shift", "--no-context-shift"];
pub(crate) const TEMPLATE: &[&str] = &["--chat-template", "--chat-template-file"];
pub(crate) const SLOTS: &[&str] = &["-np", "--parallel", "--n-parallel"];
pub(crate) const BATCH: &[&str] = &["--batch-size"];
pub(crate) const MICRO_BATCH: &[&str] = &["-ub", "--ubatch-size"];
pub(crate) const CHECKPOINTS: &[&str] = &["--ctx-checkpoints", "--swa-checkpoints"];
pub(crate) const CACHE_RAM: &[&str] = &["--cache-ram"];

#[derive(Clone, Copy)]
pub(crate) struct Given<'a>(pub(crate) &'a [String]);

impl Given<'_> {
    pub(crate) fn sets(self, names: &[&str]) -> bool {
        last_use(self.0, names).is_some()
    }

    pub(crate) fn flash_attention(self) -> Option<bool> {
        let values = last_use(self.0, FLASH_ATTENTION)?;
        let off = values.first().is_some_and(|value| {
            let value = value.trim().to_ascii_lowercase();
            matches!(value.as_str(), "off" | "disabled" | "false" | "0")
        });
        Some(!off)
    }

    pub(crate) fn slots(self, own: u32) -> Option<u32> {
        let values = last_use(self.0, SLOTS)?;
        Some(
            values
                .first()
                .and_then(|value| value.trim().parse::<u32>().ok())
                .filter(|slots| *slots >= 1)
                .unwrap_or(own),
        )
    }
}

const MEMORY: &[&str] = &[
    "--mlock",
    "--no-mmap",
    "--mmap",
    "--direct-io",
    "-dio",
    "--no-direct-io",
    "--load-mode",
    "-lm",
];
const LOAD_MODE: &[&str] = &["--load-mode", "-lm"];
const VARIABLES: [&str; 6] = [
    "LLAMA_ARG_MLOCK",
    "LLAMA_ARG_MMAP",
    "LLAMA_ARG_NO_MMAP",
    "LLAMA_ARG_LOAD_MODE",
    "LLAMA_ARG_DIO",
    "LLAMA_ARG_DIRECT_IO",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) extra_args: Vec<String>,
    pub(crate) args: Vec<OsString>,
    pub(crate) removed_env: Vec<OsString>,
}

pub(crate) fn held(
    extra_args: &[String],
    hold: Hold,
    memory_mapping: Option<&'static str>,
    help: &Help,
) -> Held {
    let removed_env = if hold.pin_in_memory || !hold.reserve_ram {
        VARIABLES.iter().map(OsString::from).collect()
    } else {
        Vec::new()
    };
    if hold.pin_in_memory && hold.reserve_ram {
        let args = match help.option("--load-mode") {
            Listed::Yes { .. } => vec!["--load-mode".into(), "mmap+mlock".into()],
            Listed::No => vec!["--mlock".into()],
            Listed::Unknown => Vec::new(),
        };
        return Held {
            extra_args: without(extra_args, |name, _| MEMORY.contains(&name)),
            args,
            removed_env,
        };
    }
    let (extra_args, memory_mapping) = if hold.reserve_ram {
        (extra_args.to_vec(), memory_mapping)
    } else {
        let kept = without(extra_args, |name, value| {
            matches!(name, "--mlock" | "--no-mmap" | "--no-direct-io")
                || (LOAD_MODE.contains(&name)
                    && value.is_some_and(|value| {
                        let value = value.trim().to_ascii_lowercase();
                        matches!(value.as_str(), "none" | "mlock" | "mmap+mlock")
                    }))
        });
        let mapping =
            memory_mapping.filter(|mapping| !matches!(*mapping, "none" | "mlock" | "mmap-mlock"));
        (kept, mapping)
    };
    let given = last_use(&extra_args, MEMORY).is_some();
    let args = match memory_mapping {
        Some(mapping) if !given => mapped(mapping, help),
        _ => Vec::new(),
    };
    Held {
        extra_args,
        args,
        removed_env,
    }
}

fn mapped(mapping: &str, help: &Help) -> Vec<OsString> {
    if !matches!(help.option("--load-mode"), Listed::No) {
        let mode = match mapping {
            "mmap-mlock" => "mmap+mlock",
            "direct-io" => "dio",
            other => other,
        };
        return vec!["--load-mode".into(), mode.into()];
    }
    let words: &[&str] = match mapping {
        "none" => &["--no-mmap"],
        "mlock" => &["--no-mmap", "--mlock"],
        "mmap-mlock" => &["--mlock"],
        _ => &[],
    };
    words.iter().map(OsString::from).collect()
}

fn without(list: &[String], drop: impl Fn(&str, Option<&str>) -> bool) -> Vec<String> {
    let mut kept = Vec::with_capacity(list.len());
    let mut items = list.iter().peekable();
    while let Some(item) = items.next() {
        let Some((name, attached)) = read_option(item) else {
            kept.push(item.clone());
            continue;
        };
        let takes_value = LOAD_MODE.contains(&name.as_str());
        let value = if takes_value {
            attached.or_else(|| items.peek().map(|next| next.as_str()))
        } else {
            None
        };
        if drop(&name, value) {
            if takes_value && attached.is_none() {
                items.next();
            }
        } else {
            kept.push(item.clone());
        }
    }
    kept
}

#[cfg(test)]
#[path = "options-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "options/extra-tests.rs"]
mod extra_tests;

#[cfg(test)]
#[path = "options/common-tests.rs"]
mod common_tests;

#[cfg(test)]
#[path = "options/batch-tests.rs"]
mod batch_tests;

#[cfg(test)]
#[path = "options/memory-tests.rs"]
mod memory_tests;

#[cfg(test)]
#[path = "options/embedding-tests.rs"]
mod embedding_tests;

#[cfg(test)]
#[path = "options/rerank-tests.rs"]
mod rerank_tests;
