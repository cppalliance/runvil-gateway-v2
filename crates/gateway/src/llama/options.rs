//! A load's own options and environment for its model server (S-11.3),
//! from the model's `[[local_model]]` entry and the build's help
//! ([`super::help`], S-11.13), in this order after the fixed start of
//! S-1.7:
//!
//! - `-c <context>` when `context` is set (S-11.4);
//! - `--parallel <n>` when `parallel` is set (S-11.5);
//! - the layers (S-11.6): `--fit on`, llama.cpp's own fitting, for
//!   `"auto"`, left out, and -1 (S-10.29; the MVP makes no fitting plan,
//!   S-12, OVERNIGHT-DECISIONS.md 332); `--n-gpu-layers <n> --fit off` for
//!   layers chosen by hand; `--fit` only when the build's help lists it or
//!   could not be read (S-11.3, S-11.13, as for S-11.8's options);
//! - flash attention (S-11.8, S-11.25): `on`, or `off` for
//!   `flash_attention = false`, as the build takes it;
//! - the memory formats (S-11.8), a quantized value format given as `f16`
//!   when flash attention is off;
//! - the batch sizes, checkpoints and prompt cache (S-11.9, `batch`);
//! - how the model file is held in memory (S-11.10, `memory`), from
//!   `memory_mapping` and `[local] pin_in_memory` and `reserve_ram`
//!   ([`Hold`]);
//! - `--n-predict <n>` when `n_predict` is set and not -1 (S-11.25);
//! - the model's `chat_template` (S-11.18), as a file written in the chat
//!   templates folder when its model server starts and passed as
//!   `--chat-template-file <that file>` ([`LoadOptions::template`],
//!   `super::server::template_file`); else `--chat-template-file <the
//!   path as written>` when `chat_template_file` names a file, a leading
//!   `~` read as the home folder (S-11.19, D-143; blank and `builtin:`
//!   names pass nothing);
//! - the start-up defaults (S-11.11);
//! - `--embeddings` for an embedding model (S-15.33, [`Inputs::embedding`]);
//! - last, the model's `extra_args` as written, so they win (S-11.3),
//!   except the memory options S-11.10 takes out of them.
//!
//! Each of the Gateway's own options above is left out when `extra_args`
//! already set it ([`given`]): `-c` (S-11.4); every layer and `--fit`
//! option when they set layers, which then count as chosen by hand
//! (S-11.6; ruling 1 of PLAN-12.md); flash attention, and each memory
//! format (S-11.8, S-11.25), flash attention then being as `extra_args`
//! set it; `--metrics` and `--no-context-shift` (S-11.11); either
//! template (S-11.18, S-11.19); S-11.9's options and S-11.10's memory options, each
//! the same way. `--kv-unified` is never given (S-11.26).
//!
//! The environment (S-11.23), after the model server's key (S-1.7): the
//! memory variables S-11.10 removes from the inherited environment;
//! `CUDA_VISIBLE_DEVICES=-1` for an entry's 0 layers, so no NVIDIA card is
//! used, unless the model's `env` sets that variable (S-11.6; also when
//! `extra_args` set layers); then each entry of the model's `env`, which
//! replaces a variable of the same name, `LLAMA_API_KEY` included. The
//! Gateway puts no key of its own there and nothing of `env` on the
//! command line; the environment's values never show in debug output.

use self as given;
use crate::llama::help;
use crate::llama::help::Help;
use crate::llama::help::Listed;
use crate::llama::server::Override;
use crate::llama::server::path_for;
use crate::settings::GpuLayers;
use crate::settings::Hold;
use crate::settings::LocalModel;
use crate::settings::TemplateFile;
use crate::settings::template_path;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
/// A load's options and environment. Its debug output names the
/// environment's variables only, since a value of the model's `env` may be
/// a key (D-146).
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct LoadOptions {
    /// The options after the fixed start (S-1.7), in order.
    pub(crate) args: Vec<OsString>,
    /// Variables set in the model server's environment after its key
    /// (S-1.7).
    pub(crate) env: Vec<(OsString, OsString)>,
    /// Variables of the Gateway's own environment the model server does
    /// not inherit (S-11.10), removed before [`LoadOptions::env`] is set.
    pub(crate) removed_env: Vec<OsString>,
    /// The model's `extra_args` as given, also the last of
    /// [`LoadOptions::args`] (S-11.3), for S-13.35's rule.
    pub(crate) extra_args: Vec<String>,
    /// The model's `chat_template`, written and added to
    /// [`LoadOptions::args`] when its model server starts (S-11.18).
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
    /// Adds the option `name` and its `value`.
    fn pair(&mut self, name: &str, value: &dyn fmt::Display) {
        self.args.push(name.into());
        self.args.push(value.to_string().into());
    }

    /// Adds `--embeddings` after the Gateway's own options and before the
    /// model's `extra_args`, unless they hold `--embedding` or
    /// `--embeddings` (S-15.33).
    fn embedding_mode(&mut self) {
        self.mode("--embeddings", ["--embedding", "--embeddings"]);
    }

    /// Adds `--reranking` the same way, unless `extra_args` hold `--rerank`
    /// or `--reranking` (S-15.44).
    fn rerank_mode(&mut self) {
        self.mode("--reranking", ["--rerank", "--reranking"]);
    }

    /// Adds `option` after the Gateway's own options and before the model's
    /// `extra_args`, unless they hold one of `written`.
    fn mode(&mut self, option: &str, written: [&str; 2]) {
        if self.extra_args.iter().any(|arg| written.contains(&&**arg)) {
            return;
        }
        let at = self.args.len().saturating_sub(self.extra_args.len());
        self.args.insert(at, option.into());
        tracing::info!("starting in {} mode ({option})", &option[2..]);
    }

    /// Puts `--n-gpu-layers <layers> --fit off` among the Gateway's own
    /// options, before the model's `extra_args` (S-15.37), in place of the
    /// layer options the model's settings gave.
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

    /// Whether a model server started with these options and one started
    /// with `other` get the same command line and environment (S-11.3):
    /// the same options and `chat_template` (its text too, S-11.18), and
    /// the same variables set or removed, in whatever order.
    pub(crate) fn same_start(&self, other: &Self) -> bool {
        self.args == other.args
            && self.template == other.template
            && self.environment() == other.environment()
    }

    /// The variables these options set (`Some`) or remove (`None`).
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

/// What a load's options are worked out from besides the model's settings
/// ([`of`]), kept with a running model so the settings in effect later can
/// be compared by what they would give its model server (S-11.3, S-10.7).
#[derive(Debug, Clone, Default)]
pub(crate) struct Inputs {
    /// The build's help (S-11.13).
    pub(crate) help: Arc<Help>,
    /// `[local] pin_in_memory` and `reserve_ram` (S-11.10).
    pub(crate) hold: Hold,
    /// The saved-conversations folder (S-11.11).
    pub(crate) slots: Option<PathBuf>,
    /// The home folder (S-11.19).
    pub(crate) home: PathBuf,
    /// The chat templates folder (S-11.18).
    pub(crate) templates: PathBuf,
    /// Whether the model's file makes it an embedding model (S-9.16), which
    /// starts in embedding mode (S-15.33).
    pub(crate) embedding: bool,
    /// Whether its entry says `kind = "classifier"`, which starts it in
    /// rerank mode (S-15.44).
    pub(crate) rerank: bool,
    /// For the default embedding helper: its fixed `--n-gpu-layers`, with
    /// `--fit off` (S-15.37).
    pub(crate) helper_layers: Option<i64>,
}

impl Inputs {
    /// The options and environment a load of `model` gives.
    pub(crate) fn options(&self, model: &LocalModel) -> LoadOptions {
        let mut options = of(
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

/// The options and environment a load of `model`, its file held in memory
/// as `hold` says, gives a model server whose help is `help`, with the
/// saved-conversations folder `slots` (S-11.11, see
/// [`help::slots_folder`]), the home folder `home` (S-11.19) and the
/// chat templates folder `templates` (S-11.18).
pub(crate) fn of(
    model: &LocalModel,
    hold: Hold,
    help: &Help,
    slots: Option<&Path>,
    (home, templates): (&Path, &Path),
) -> LoadOptions {
    let in_memory = self::held(&model.extra_args, hold, model.memory_mapping(), help);
    let given = Given(&in_memory.extra_args);
    let mut options = LoadOptions::default();
    if let Some(context) = model.context
        && !given.sets(self::CONTEXT)
    {
        options.pair("-c", &context);
    }
    if let Some(parallel) = model.parallel {
        options.pair("--parallel", &parallel);
    }
    if !given.sets(self::LAYERS) {
        layers(&mut options, model, help);
    }
    // The processor only (S-11.6): NVIDIA cards hidden, unless the model's
    // `env` sets the variable, even when `extra_args` set layers.
    if model.gpu_layers == GpuLayers::Layers(0) && !model.env.sets("CUDA_VISIBLE_DEVICES") {
        options
            .env
            .push(("CUDA_VISIBLE_DEVICES".into(), "-1".into()));
    }
    // Flash attention as `extra_args` set it, else the Gateway's own.
    let on = if let Some(on) = given.flash_attention() {
        on
    } else {
        let wanted = model.flash_attention();
        let flash_attention = help::flash_attention(help, wanted);
        let on = wanted && !flash_attention.is_empty();
        options.args.extend(flash_attention);
        on
    };
    options.args.extend(help::memory_formats(
        help,
        on,
        model.key_format().filter(|_| !given.sets(self::KEY_FORMAT)),
        model
            .value_format()
            .filter(|_| !given.sets(self::VALUE_FORMAT)),
    ));
    self::add(&mut options, model, help, given);
    options.args.extend(in_memory.args);
    if let Some(longest) = model.n_predict.filter(|longest| *longest != -1) {
        options.pair("--n-predict", &longest);
    }
    if let Some(text) = template_used(model) {
        options.template = Some(Override {
            path: path_for(templates, &model.name),
            text: text.to_owned(),
            at: options.args.len(),
        });
    } else if let TemplateFile::Path(path) = model.template_file()
        && !given.sets(self::TEMPLATE)
    {
        options.args.push("--chat-template-file".into());
        options.args.push(template_path(path, home).into());
    }
    let (metrics, context_shift) = (given.sets(self::METRICS), given.sets(self::CONTEXT_SHIFT));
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

/// The `chat_template` a load of `model` uses (S-11.18): none when blank,
/// or when `extra_args` name `--chat-template` or `--chat-template-file`
/// (those win). Only this one is checked before a load (S-11.21).
pub(crate) fn template_used(model: &LocalModel) -> Option<&str> {
    model
        .chat_template()
        .filter(|_| !Given(&model.extra_args).sets(self::TEMPLATE))
}

/// S-11.6's layer options for `model`.
fn layers(options: &mut LoadOptions, model: &LocalModel, help: &Help) {
    // `--fit` depends on the build (S-11.3): given when its help lists it
    // or could not be read, as for S-11.8's options (S-11.13).
    let fit = !matches!(help.option("--fit"), Listed::No);
    match model.gpu_layers {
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

/// Adds S-11.9's options of `model` to `options`, with the build's help
/// `help` and what its `extra_args` set, `given`.
pub(crate) fn add(options: &mut LoadOptions, model: &LocalModel, help: &Help, given: Given<'_>) {
    let name = &model.name;
    if let Some(batch) = model.n_batch
        && !given.sets(given::BATCH)
    {
        let own = help::default_parallel_slots(help);
        let slots = given.slots(own).or(model.parallel).unwrap_or(own);
        options.pair("--batch-size", &batch.max(2).max(slots));
    }
    if let Some(micro) = model.n_ubatch
        && !given.sets(given::MICRO_BATCH)
    {
        options.pair("--ubatch-size", &micro);
    }
    if let Some(checkpoints) = model.ctx_checkpoints
        && !given.sets(given::CHECKPOINTS)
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
        && !given.sets(given::CACHE_RAM)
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

use crate::llama::extra_args::last_use;
/// The context (S-11.4).
pub(crate) const CONTEXT: &[&str] = &["-c", "--ctx-size"];

/// The layers: options that count as layers chosen by hand (S-11.6; ruling
/// 1 of PLAN-12.md).
pub(crate) const LAYERS: &[&str] = &["-ngl", "--gpu-layers", "--n-gpu-layers", "--fit", "-fit"];

/// Flash attention (S-11.8, S-11.25).
const FLASH_ATTENTION: &[&str] = &["-fa", "--flash-attn"];

/// The memory format of the conversation memory's keys (S-11.8).
pub(crate) const KEY_FORMAT: &[&str] = &["-ctk", "--cache-type-k"];

/// The memory format of its values (S-11.8).
pub(crate) const VALUE_FORMAT: &[&str] = &["-ctv", "--cache-type-v"];

/// The statistics (S-11.11).
pub(crate) const METRICS: &[&str] = &["--metrics", "--no-metrics"];

/// Context shift (S-11.11).
pub(crate) const CONTEXT_SHIFT: &[&str] = &["--context-shift", "--no-context-shift"];

/// A chat template (S-11.18, S-11.19).
pub(crate) const TEMPLATE: &[&str] = &["--chat-template", "--chat-template-file"];

/// The request slots (S-11.5, S-11.15's names).
pub(crate) const SLOTS: &[&str] = &["-np", "--parallel", "--n-parallel"];

/// The batch size (S-11.9): only the name the spec gives.
pub(crate) const BATCH: &[&str] = &["--batch-size"];

/// The micro-batch size (S-11.9; S-12's estimate names `-ub` too).
pub(crate) const MICRO_BATCH: &[&str] = &["-ub", "--ubatch-size"];

/// The conversation checkpoints, under either name (S-11.9).
pub(crate) const CHECKPOINTS: &[&str] = &["--ctx-checkpoints", "--swa-checkpoints"];

/// The prompt cache (S-11.9).
pub(crate) const CACHE_RAM: &[&str] = &["--cache-ram"];

/// A model's `extra_args`, as far as the Gateway's own options look at
/// them.
#[derive(Clone, Copy)]
pub(crate) struct Given<'a>(pub(crate) &'a [String]);

impl Given<'_> {
    /// Whether they set any of the options `names`.
    pub(crate) fn sets(self, names: &[&str]) -> bool {
        last_use(self.0, names).is_some()
    }

    /// Whether they turn flash attention on (`Some(true)`) or off
    /// (`Some(false)`), by the last `-fa` or `--flash-attn`: off when its
    /// value is `off`, `disabled`, `false` or `0` (any letter case,
    /// surrounding spaces removed), else on (a bare option, as an older
    /// build reads it, and `auto` included); `None` when they set neither.
    pub(crate) fn flash_attention(self) -> Option<bool> {
        let values = last_use(self.0, FLASH_ATTENTION)?;
        let off = values.first().is_some_and(|value| {
            let value = value.trim().to_ascii_lowercase();
            matches!(value.as_str(), "off" | "disabled" | "false" | "0")
        });
        Some(!off)
    }

    /// The request slots they set, by the last `-np`, `--parallel` or
    /// `--n-parallel`: its value when a whole number from 1, else (`-1`,
    /// for one) the model server's own number `own`; `None` when they set
    /// none.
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

use crate::llama::extra_args::read_option;
/// The memory options: S-11.10 takes these out of `extra_args` for a
/// pinned model, in its words: "`--mlock`, `--no-mmap`, `--mmap`,
/// `--direct-io`, `-dio`, `--no-direct-io`, and `--load-mode` or `-lm`
/// with its value, are taken out of `extra_args`".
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

/// The memory options that take a value.
const LOAD_MODE: &[&str] = &["--load-mode", "-lm"];

/// The memory variables S-11.10 removes from the inherited environment.
const VARIABLES: [&str; 6] = [
    "LLAMA_ARG_MLOCK",
    "LLAMA_ARG_MMAP",
    "LLAMA_ARG_NO_MMAP",
    "LLAMA_ARG_LOAD_MODE",
    "LLAMA_ARG_DIO",
    "LLAMA_ARG_DIRECT_IO",
];

/// How a load holds its model file in memory.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    /// The model's `extra_args`, without the options S-11.10 takes out.
    pub(crate) extra_args: Vec<String>,
    /// The Gateway's own memory options.
    pub(crate) args: Vec<OsString>,
    /// The inherited variables removed from the model server's
    /// environment.
    pub(crate) removed_env: Vec<OsString>,
}

/// S-11.10 for a model with `extra_args` and `memory_mapping` (read by
/// [`crate::settings::LocalModel::memory_mapping`]: `None` for `auto`),
/// held as `hold` says, with the build's help `help`.
pub(crate) fn held(
    extra_args: &[String],
    hold: Hold,
    memory_mapping: Option<&'static str>,
    help: &Help,
) -> Held {
    // "While `pin_in_memory` is `true` or `reserve_ram` is `false`, the
    // variables ... inherited from the Gateway's own environment are
    // removed from the model server's" (S-11.10).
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
        // "`--mlock`, `--no-mmap`, `--no-direct-io`, and `--load-mode` or
        // `-lm` with `none`, `mlock` or `mmap+mlock`, are taken out of
        // `extra_args`, and a `memory_mapping` of `none`, `mlock` or
        // `mmap-mlock` is not used" (S-11.10, `reserve_ram = false`).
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

/// The options of the `memory_mapping` value `mapping` (not `auto`).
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

/// `list` without the options `drop` picks, given each option's name and,
/// for `--load-mode` and `-lm`, its value: the attached one, or the next
/// item, which the model server reads as its value even when it starts
/// with `-` (DECISIONS.md D-149); a dropped one goes with that value.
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
