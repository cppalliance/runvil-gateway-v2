//! Every section and key the settings file may hold: the spec's (S-2.21 to
//! S-2.31, and the sections each points to) and every key of the existing
//! format (S-2.32), each with what its value must be and what it means
//! (decision 513). The sections' keys are in `sections`, a local model's
//! in `local_model`, the other entries' in `entries`(mod@entries).

use crate::settings::schema::Key;
use crate::settings::schema::Rule;
use crate::settings::schema::Rule::Number;
use crate::settings::schema::Rule::Whole;
use crate::settings::schema::Shape;
use crate::settings::schema::described;
/// The largest count the model server takes for many options.
const MAX: i64 = 2_147_483_647;

/// The kind problem of a secret, said without a `:` after its name, which
/// the log reads as a key to hide (S-3.15).
const SECRET_TEXT: &str = "{at}.{key} must be text";

/// Any whole number.
const WHOLE: Rule = Whole(i64::MIN, i64::MAX);

/// Any number.
const NUMBER: Rule = Number(f64::MIN, f64::MAX);

/// A whole number of at least 1, with S-2.4's message.
const fn at_least_one(name: &'static str) -> Key {
    Key::new(name, Whole(1, i64::MAX)).said("{at}.{key} must be at least 1")
}

/// A key accepted and kept with no effect (S-2.32), meaning `meaning`.
const fn kept(name: &'static str, rule: Rule, meaning: &'static str) -> Key {
    Key::new(name, rule).unused().means(meaning)
}

// Every key has its words (decision 513): the build stops otherwise.
const _: () = assert!(
    described(self::SERVER)
        && described(self::TIMEOUTS)
        && described(self::LOCAL)
        && described(self::DOWNLOADS)
        && described(self::HF)
        && described(self::TOOLS)
        && described(self::STT)
        && described(self::UI)
        && described(self::WORKSHOP)
        && described(self::DOMINION)
        && described(self::ENDPOINT)
        && described(self::MODEL)
        && described(self::LOCAL_MODEL)
        && described(self::ALIAS)
        && described(self::STT_MODEL)
        && described(self::PROFILE),
    "a settings key has no words (decision 513)"
);

/// A list of entries with `keys`, each named by its key `label` and
/// needing the keys `required`.
const fn entries(
    keys: &'static [Key],
    label: &'static str,
    required: &'static [&'static str],
) -> Shape {
    Shape::Entries {
        keys,
        label,
        required,
    }
}

/// Every top-level name the spec gives a shape, in the spec's order: the
/// sections, then the entry lists.
pub(crate) const NAMES: &[&str] = &[
    "server",
    "timeouts",
    "local",
    "downloads",
    "hf",
    "tools",
    "stt",
    "ui",
    "workshop",
    "local_model",
    "model",
    "endpoint",
    "alias",
    "stt_model",
    "profile",
    "dominion",
];

/// How the top-level name `name` is written, if the spec names it.
pub(crate) fn shape(name: &str) -> Option<Shape> {
    Some(match name {
        "server" => Shape::Section(self::SERVER),
        "timeouts" => Shape::Section(self::TIMEOUTS),
        "local" => Shape::Section(self::LOCAL),
        "downloads" => Shape::Section(self::DOWNLOADS),
        "hf" => Shape::Section(self::HF),
        "tools" => Shape::Section(self::TOOLS),
        "stt" => Shape::Section(self::STT),
        "ui" => Shape::Section(self::UI),
        "workshop" => Shape::Section(self::WORKSHOP),
        "dominion" => entries(self::DOMINION, "id", &[]),
        "endpoint" => entries(self::ENDPOINT, "id", &[]),
        "model" => entries(self::MODEL, "name", &["name"]),
        "local_model" => entries(self::LOCAL_MODEL, "name", &["name", "source"]),
        "alias" => entries(self::ALIAS, "name", &["name", "model"]),
        "stt_model" => entries(self::STT_MODEL, "name", &["name", "role", "source"]),
        "profile" => entries(self::PROFILE, "name", &["name"]),
        _ => return None,
    })
}

/// What the top-level name `name` means (decision 513), if the spec names
/// it; `config-version` included.
pub(crate) fn meaning(name: &str) -> Option<&'static str> {
    Some(match name {
        crate::settings::schema::VERSION => "The settings file's format version; it must be 0.",
        "server" => "How the Gateway listens and who may call it.",
        "timeouts" => "Time limits on loads and replies, in whole seconds.",
        "local" => "Local models: folders, the model server, loading and unloading.",
        "downloads" => "Where and how models are downloaded.",
        "hf" => "Hugging Face: its address, its cache and the token.",
        "tools" => "Tools the Gateway serves to programs: the web search.",
        "stt" => "Live transcription's tuning.",
        "ui" => "The Settings page's own settings.",
        "workshop" => "The existing format's Workshop section; accepted and kept, with no effect.",
        "local_model" => {
            "Local models with settings of their own (load settings, sampling defaults, companions), one entry each."
        }
        "model" => "Online models, one entry each, served through a provider connection.",
        "endpoint" => "Provider connections to online providers, one entry each.",
        "alias" => "Extra names for models, one entry each.",
        "stt_model" => "Speech models for live transcription, one entry each.",
        "profile" => "Profiles: the models loaded at start-up, one entry each.",
        "dominion" => "The existing format's dominions; accepted and kept, with no effect.",
        _ => return None,
    })
}

use crate::settings::schema::Rule::Bool;
use crate::settings::schema::Rule::Custom;
use crate::settings::schema::Rule::OneOf;
use crate::settings::schema::Rule::Table;
use crate::settings::schema::Rule::Text;
use crate::settings::schema::Rule::TextList;

use crate::settings::values;

/// `[[dominion]]`: accepted with no effect (S-2.32).
pub(crate) const DOMINION: &[Key] = &[
    kept(
        "id",
        Text,
        "The existing format's dominion name; accepted and kept, with no effect.",
    ),
    kept(
        "kind",
        Text,
        "The existing format's dominion kind; accepted and kept, with no effect.",
    ),
    kept(
        "max_concurrency",
        WHOLE,
        "The existing format's limit on requests at once; accepted and kept, with no effect.",
    ),
    kept(
        "max_queue",
        WHOLE,
        "The existing format's waiting-line limit; accepted and kept, with no effect.",
    ),
    kept(
        "policy",
        Text,
        "The existing format's policy; accepted and kept, with no effect.",
    ),
    kept(
        "fair_scheduling",
        Bool,
        "The existing format's fair queueing switch; accepted and kept, with no effect.",
    ),
    kept(
        "vram_gb",
        NUMBER,
        "The existing format's memory size; accepted and kept, with no effect.",
    ),
];

/// The existing format's dominion on an entry, kept with no effect.
const DOMINION_KEY: Key = kept(
    "dominion",
    Text,
    "The existing format's dominion; accepted and kept, with no effect.",
);

/// `[[endpoint]]` (S-16.1, S-16.24, S-16.39).
pub(crate) const ENDPOINT: &[Key] = &[
    Key::new("id", Text).means(
        "The connection's name, not empty and used by no other connection; online models name it in endpoints.",
    ),
    Key::new("protocol", OneOf(&["openai", "anthropic", "gemini"]))
        .said("{at}.protocol: one of openai, anthropic, gemini")
        .defaults_to("\"openai\"")
        .means("How the provider is called: openai (any OpenAI-compatible server), anthropic or gemini."),
    Key::new("base_url", Text).means(
        "The provider's address (for openai, the one /chat/completions hangs off, usually ending in /v1); a trailing / is removed. Changing it clears the connection's key; an address on this computer or the home network can only be written by hand.",
    ),
    Key::new("api_key", Text).said(SECRET_TEXT).secret().means(
        "The provider's key, a secret: text, a ${VAR} reference, or none in the file and a key saved from the Settings page. Default: none.",
    ),
    Key::new("headers", Custom(values::HEADERS)).means(
        "Extra headers sent with every request to the provider, a table of header names to text; their values show as \"***\".",
    ),
    Key::new("enabled", Bool).defaults_to("true").means(
        "Whether the connection is on; while it is off its models are not listed and requests naming them are refused, and its key and models are kept.",
    ),
    DOMINION_KEY,
];

/// The words of the capability fields (S-16.2), the same in the entry
/// and in its `[model.capabilities]` table.
const MAX_OUTPUT: &str = "The longest reply in tokens, shown in the model list; not above context.";
const TEMPERATURE: &str =
    "The model's usual temperature, shown in the model list; it does not change requests.";
const IMAGES: &str = "Whether the model takes pictures, shown in the model list.";
const TOOL_CALLS: &str =
    "Whether the model makes several tool calls in one reply, shown in the model list.";
const EFFORT_LEVELS: &str = "The thinking effort levels the model offers, shown in the model list; needs thinking other than never.";
const DEFAULT_EFFORT: &str =
    "The model's default effort level, shown in the model list; one of effort_levels.";
const ADAPTIVE: &str = "Whether the model chooses how long to think, shown in the model list.";
const VOICES: &str = "The voices a speech model offers; only speech models have it.";
const PROVIDER: &str = "The model's maker, shown in the model list: lower-case letters, digits, \".\", \"_\" and \"-\".";

/// The capability fields of an online model, in its entry or its
/// `[model.capabilities]` table (S-16.2).
const CAPABILITIES: &[Key] = &[
    Key::new("max_output", Whole(1, i64::MAX)).means(MAX_OUTPUT),
    Key::new("default_temperature", NUMBER).means(TEMPERATURE),
    Key::new("images", Bool).means(IMAGES),
    Key::new("parallel_tool_calls", Bool).means(TOOL_CALLS),
    Key::new("effort_levels", TextList).means(EFFORT_LEVELS),
    Key::new("default_effort", Text).means(DEFAULT_EFFORT),
    Key::new("adaptive_thinking", Bool).means(ADAPTIVE),
    Key::new("voices", TextList).means(VOICES),
    Key::new("provider", Custom(values::PROVIDER)).means(PROVIDER),
];

/// `[[model]]` (S-16.2).
pub(crate) const MODEL: &[Key] = &[
    Key::new("name", Text).means("The public name requests use; used by no other model."),
    Key::new(
        "kind",
        OneOf(&["chat", "embedding", "classifier", "speech"]),
    )
    .said("{at}.kind: one of chat, embedding, classifier, speech")
    .means("chat, embedding, classifier or speech; a speech model is kept but not listed or served."),
    Key::new("description", Text).means("Text shown with the model in the model list."),
    Key::new("context", Whole(1, i64::MAX))
        .said("{at}.context: a whole number from 1 up")
        .means("The model's context size in tokens, from 1 up."),
    Key::new("thinking", OneOf(&["never", "always", "switchable"]))
        .said("{at}.thinking: one of never, always, switchable")
        .means("Whether the model thinks: never, always or switchable (chat models only)."),
    Key::new("upstream", Text)
        .means("The provider's own name for the model. Left out: the entry's name."),
    Key::new("endpoints", TextList).means(
        "The connections that serve the model, by id, at least one; the first serves every request, the others are kept and not used.",
    ),
    Key::new("max_output", Whole(1, i64::MAX)).means(MAX_OUTPUT),
    Key::new("default_temperature", NUMBER).means(TEMPERATURE),
    Key::new("images", Bool).means(IMAGES),
    Key::new("parallel_tool_calls", Bool).means(TOOL_CALLS),
    Key::new("effort_levels", TextList).means(EFFORT_LEVELS),
    Key::new("default_effort", Text).means(DEFAULT_EFFORT),
    Key::new("adaptive_thinking", Bool).means(ADAPTIVE),
    Key::new("voices", TextList).means(VOICES),
    Key::new("provider", Custom(values::PROVIDER)).means(PROVIDER),
    Key::new("capabilities", Table(CAPABILITIES)).means(
        "The capability fields written as a table, the existing format's other spelling; the same keys as in the entry.",
    ),
    kept(
        "default_max_tokens",
        WHOLE,
        "The existing format's reply length; accepted and kept, with no effect.",
    ),
    kept(
        "tool_dialect",
        Text,
        "The existing format's emulated tools; accepted and kept, with no effect.",
    ),
    DOMINION_KEY,
];

/// `[[alias]]` (S-9.12).
pub(crate) const ALIAS: &[Key] = &[
    Key::new("name", Text).means(
        "The extra name: 1 to 64 ASCII letters, digits, '.', '_' or '-', starting with a letter or digit, and not default; at most 100 aliases.",
    ),
    Key::new("model", Text)
        .means("The model the name stands for, 1 to 512 characters; it need not exist."),
];

/// `[[stt_model]]` (S-23.3).
pub(crate) const STT_MODEL: &[Key] = &[
    Key::new("name", Text).means("The name profiles use; used by no other model."),
    Key::new("role", OneOf(&["interim", "final"]))
        .said("{at}.role must be interim or final")
        .means(
            "interim transcribes while a take is still recording; final transcribes finished stretches of audio again, more accurately.",
        ),
    Key::new("source", Custom(values::SPEECH_SOURCE))
        .means("An https:// link, or a file on this computer; never a plain http:// link."),
    Key::new("sha256", Custom(values::SHA256)).means(
        "The file's SHA-256 pin: 64 hexadecimal digits, any letter case, spaces around ignored.",
    ),
    kept(
        "vram_gb",
        NUMBER,
        "The existing format's memory estimate; accepted and kept, with no effect.",
    ),
    DOMINION_KEY,
];

/// `[[profile]]` (C-7, S-2.5, S-2.9).
pub(crate) const PROFILE: &[Key] = &[
    Key::new("name", Text).means(
        "The profile's name: not empty, no spaces around it, not . or .., no path separator, used once.",
    ),
    Key::new("models", TextList).means(
        "The local and speech models loaded at start-up with this profile, each once; never an online model. A change to the running profile's list takes effect at the next start.",
    ),
];

use crate::settings::schema::Rule::Load;

use crate::settings::schema::Rule::TextTable;

/// `[local_model.speculative]` (S-15.14, S-15.21, S-15.30).
const SPECULATIVE: &[Key] = &[
    Key::new("type", Text)
        .said("{at}: `{key}` must be a string")
        .defaults_to("\"auto\"")
        .means(
            "How the model server drafts tokens ahead: auto, off, mtp, dspark, dflash, eagle3, ngram, mtp-ngram or ngram-simple; the existing format's draft-mtp is read as mtp.",
        ),
    Key::new("draft_max", Load(1, 16)).means(
        "Tokens a helper drafts per step, 1 to 16. Left out: 2 with a graphics card, 3 without (3 for DSpark).",
    ),
    Key::new("source", Text).means(
        "The helper file, used in place of the one the Gateway would find: a path on this computer, or an https link with its sha256 pin.",
    ),
    Key::new("sha256", Text).means("The helper file's SHA-256 pin: 64 hexadecimal digits."),
];

/// `[local_model.multimodal_projector]` (S-14.34, S-18.37).
const PROJECTOR: &[Key] = &[
    Key::new("source", Text).means(
        "The projector: a GGUF file on this computer, \"auto\" (the projector of the model's Hugging Face repo, for an org/repo:QUANT source), or an https link with its sha256 pin.",
    ),
    Key::new("sha256", Text).means("The projector file's SHA-256 pin: 64 hexadecimal digits."),
];

/// A sampling default (S-6.9), with its words.
const fn sampling(
    name: &'static str,
    (low, high): (f64, f64),
    message: &'static str,
    meaning: &'static str,
) -> Key {
    Key::new(name, Number(low, high))
        .said(message)
        .means(meaning)
}

/// A load setting the model server decides when it is left out (S-11.1).
const fn load(name: &'static str, low: i64, high: i64, meaning: &'static str) -> Key {
    Key::new(name, Load(low, high)).means(meaning)
}

/// `[[local_model]]`.
pub(crate) const LOCAL_MODEL: &[Key] = &[
    Key::new("name", Text).means("The model's name in requests and lists; used by no other model."),
    Key::new("source", Text).means(
        "The model's file: a path on this computer, an https link with its sha256 pin, or org/repo:QUANT; on the sglang or vllm engine a repo org/repo or a folder. A change takes effect at the next load.",
    ),
    Key::new("sha256", Text)
        .means("The SHA-256 pin of an https link or a file: 64 hexadecimal digits."),
    Key::new("kind", OneOf(&["chat", "embedding", "classifier"]))
        .said("{at}.kind: one of chat, embedding, classifier")
        .means("chat, embedding or classifier. Left out: embedding for an embedding model's file, else chat."),
    Key::new("description", Text)
        .said("{at}.description: a string")
        .defaults_to("\"\"")
        .means("Text shown with the model in the model list."),
    Key::new("thinking", OneOf(&crate::settings::model::THINKING_VALUES))
        .said("{at}.thinking: one of never, always, switchable")
        .means(
            "Whether the model thinks: never, always or switchable. Left out: read from the chat template the model server reports at load.",
        ),
    Key::new("max_output", Whole(1, i64::MAX))
        .said("{at}.max_output: a whole number from 1 up, and not above context")
        .means("The longest reply in tokens, as the model list shows it; not above context. Default: none."),
    Key::new("parallel_tool_calls", Bool)
        .said("{at}.parallel_tool_calls: true or false")
        .means(
            "Whether several tool calls are asked for in one reply when the caller does not say. Left out: true for a chat model, false otherwise.",
        ),
    load(
        "context",
        1,
        1_048_576,
        "Context size in tokens, 1 to 1,048,576. Left out: the largest that fits on the graphics card, picked by the Gateway.",
    ),
    load(
        "parallel",
        1,
        64,
        "Request slots, 1 to 64. Left out: the model server's own number.",
    ),
    Key::new("gpu_layers", Custom(values::GPU_LAYERS))
        .defaults_to("\"auto\"")
        .means(
            "Layers on the graphics card: \"auto\" (the Gateway fits them), or a whole number from -1 to 2147483647 chosen by hand.",
        ),
    Key::new("flash_attention", Bool)
        .said("{at}: `flash_attention` must be true or false")
        .defaults_to("true")
        .means("Flash attention on or off."),
    Key::new("cache_type_k", Text)
        .said("{at}: `{key}` must be a string")
        .means(
            "Memory format of the conversation memory's keys: f16, bf16, q8_0, q4_0, q4_1, q5_0, q5_1, iq4_nl or f32 (other text is not passed). Left out: the model server's own (f16).",
        ),
    Key::new("cache_type_v", Text)
        .said("{at}: `{key}` must be a string")
        .means(
            "Memory format of the conversation memory's values, as cache_type_k. Left out: the model server's own (f16).",
        ),
    load(
        "n_batch",
        1,
        65_536,
        "Batch size, 1 to 65536. Left out: the model server's own.",
    ),
    load(
        "n_ubatch",
        1,
        65_536,
        "Micro-batch size, 1 to 65536. Left out: the model server's own.",
    ),
    load(
        "ctx_checkpoints",
        0,
        256,
        "Conversation checkpoints, 0 (off) to 256. Left out: the model server's own.",
    ),
    load(
        "cache_ram",
        -1,
        1_048_576,
        "Prompt cache size in MiB: -1 (no limit), 0 (off) or up to 1048576. Left out: the model server's own.",
    ),
    Key::new("memory_mapping", Custom(values::MEMORY_MAPPING))
        .defaults_to("\"auto\"")
        .means(
            "How the model file is held in memory: auto, none, mmap, mlock, mmap-mlock or direct-io (any letter case, spaces around ignored).",
        ),
    Key::new("chat_template", Custom(values::CHAT_TEMPLATE)).means(
        "A chat template as text, at most 524,288 bytes, used in place of the model's own; blank means not set.",
    ),
    Key::new("chat_template_file", Text)
        .said("{at}: `{key}` must be a string")
        .means(
            "A chat template file on this computer, used in place of the model's own; blank means not set.",
        ),
    load(
        "n_predict",
        -1,
        MAX,
        "The longest reply the model server writes, -1 (no limit) to 2147483647. Left out: not passed.",
    ),
    Key::new("extra_args", TextList)
        .defaults_to("[]")
        .means("Extra model server options, a list of text, given last so they win."),
    Key::new("env", TextTable)
        .said("{at}.env must be a table of text values")
        .defaults_to("{}")
        .by_hand()
        .means(
            "Extra environment variables for the model server, a table of text. Changed only by editing gateway.toml, at the next start; its values show as \"***\".",
        ),
    Key::new("reasoning_budget", Custom(values::REASONING_BUDGET))
        .defaults_to("-1")
        .means("The thinking budget in tokens: -1 (no limit) to 2147483647."),
    Key::new(
        "reasoning_budget_message",
        Custom(values::REASONING_BUDGET_MESSAGE),
    )
    .means(
        "The text the model server writes when the thinking budget runs out, at most 8192 bytes. Default: none.",
    ),
    load(
        "n_cpu_moe",
        0,
        MAX,
        "Experts of a mixture-of-experts model kept in the computer's memory, from 0 up. Default: none.",
    ),
    Key::new("gpus", Custom(values::GPUS)).means(
        "The graphics cards the model runs on, by their numbers; empty or left out lets the model server decide.",
    ),
    Key::new("tensor_split", Custom(values::TENSOR_SPLIT)).means(
        "Each card's share of the model, in gpus order (over every card when gpus is empty). Default: none.",
    ),
    Key::new("adapters", Custom(values::ADAPTERS)).means(
        "Fine-tune adapters, at most 8: a list of { path, scale } tables, each path once and 1 to 512 characters (spaces around not counted), scale from 0 to 2 (left out 1). Default: none.",
    ),
    Key::new("speculative", Table(SPECULATIVE))
        .means("Helper-model decoding: how the model server drafts tokens ahead."),
    Key::new("images", Bool)
        .said("{at}: `images` must be true or false")
        .defaults_to("true")
        .means("false turns the model's pictures off without removing its projector."),
    Key::new("multimodal_projector", Table(PROJECTOR))
        .means("The projector a vision or audio model needs beside its model file."),
    Key::new("engine", OneOf(&["llama-cpp", "sglang", "vllm", "npu"]))
        .said("{at}.engine: one of llama-cpp, sglang, vllm, npu")
        .defaults_to("\"llama-cpp\"")
        .means("Which engine runs the model: llama-cpp, sglang, vllm or npu."),
    sampling(
        "default_temperature",
        (0.0, 2.0),
        "{at}.{key}: a number from 0 to 2",
        "The model's own temperature, 0 to 2, for a request that gives none. Default: none.",
    ),
    sampling(
        "default_top_p",
        (0.0, 1.0),
        "{at}.{key}: a number from 0 to 1",
        "The model's own top_p, 0 to 1, for a request that gives none. Default: none.",
    ),
    Key::new("default_top_k", Whole(-1, 100))
        .said("{at}.{key}: a whole number from -1 to 100")
        .means("The model's own top_k, a whole number from -1 to 100, for a request that gives none. Default: none."),
    sampling(
        "default_min_p",
        (0.0, 1.0),
        "{at}.{key}: a number from 0 to 1",
        "The model's own min_p, 0 to 1, for a request that gives none. Default: none.",
    ),
    sampling(
        "default_presence_penalty",
        (0.0, 2.0),
        "{at}.{key}: a number from 0 to 2",
        "The model's own presence penalty, 0 to 2, for a request that gives none. Default: none.",
    ),
    sampling(
        "default_repetition_penalty",
        (1.0, 2.0),
        "{at}.{key}: a number from 1 to 2",
        "The model's own repetition penalty, 1 to 2, for a request that gives none; sent as repeat_penalty. Default: none.",
    ),
    kept("vram_gb", NUMBER, "The existing format's memory estimate; accepted and kept, with no effect."),
    kept("dominion", Text, "The existing format's dominion; accepted and kept, with no effect."),
    kept("effort_levels", TextList, "The existing format's effort levels; accepted and kept, with no effect."),
    kept("default_effort", Text, "The existing format's default effort; accepted and kept, with no effect."),
    kept("adaptive_thinking", Bool, "The existing format's adaptive thinking; accepted and kept, with no effect."),
    kept("voices", TextList, "The existing format's voices; accepted and kept, with no effect."),
    kept("provider", Text, "The existing format's provider; accepted and kept, with no effect."),
];

/// `[server]` (S-2.21, S-2.28, S-2.29, S-2.31; ENHANCEMENTS.md E-1, E-3).
pub(crate) const SERVER: &[Key] = &[
    Key::new("bind", Text).means(
        "The address and port the Gateway listens on; port 0 takes any free port on this computer.",
    ),
    Key::new("api_key", Text).said(SECRET_TEXT).means(
        "The one key programs send to use the Gateway, a secret; never empty. With none in the file, the Gateway makes its own and saves it.",
    ),
    Key::new("trust_loopback", Bool)
        .means("Admit callers on this computer without the key, to the routes the owner allowed."),
    Key::new("request_monitor", Bool).means("Keep recent requests and replies in memory."),
    Key::new("lan_access", Bool).means(
        "Let phones and other computers at home use the models: the Gateway also listens on this computer's network addresses, on lan_port. Callers arriving this way always need the key.",
    ),
    Key::new("lan_port", Whole(1, 65_535))
        .said("server.lan_port must be a whole number from 1 to 65535")
        .means("The port other computers at home use while lan_access is on; the same at every start."),
    Key::new("max_request_mb", Whole(1, i64::MAX))
        .said("server.max_request_mb must be at least 1")
        .means("The largest request body accepted on every route, in MiB (1,048,576 bytes)."),
    Key::new("public_tunnel", Bool).means(
        "Give the Gateway a temporary public address through Cloudflare, so its models can be reached from anywhere.",
    ),
    Key::new("cors_origins", Custom(values::ORIGINS)).means(
        "Websites allowed to call the Gateway from a browser, as origins (scheme://host[:port], no path; \"*\" is not allowed). Such a site must send the key.",
    ),
    Key::new(
        "log_level",
        OneOf(&["error", "warn", "info", "debug", "trace"]),
    )
    .said("server.log_level must be error, warn, info, debug, or trace")
    .means("How much gateway.log records. When RUST_LOG is set, it decides instead."),
    Key::new("cloud_models_url", Custom(values::HTTPS_ADDRESS)).means(
        "The https:// address the cloud model sheet is downloaded from. When RUNVIL_MODELS_SHEET_URL is set, it decides instead.",
    ),
    Key::new("mcp_server", Bool).means(
        "Turns on the agent tools over the Model Context Protocol, for this computer only; off by default, and a change takes effect at apply. The agent tools are not in this build yet, so for now it changes nothing.",
    ),
];

/// `[timeouts]` (S-2.22).
pub(crate) const TIMEOUTS: &[Key] = &[
    at_least_one("load_stall_seconds")
        .means("A model load fails after this many seconds without progress."),
    at_least_one("load_max_seconds").means("A model load fails after this many seconds in all."),
    Key::new("first_token_seconds", Whole(0, i64::MAX))
        .means("A reply must start within this many seconds; 0 means no limit."),
    at_least_one("stream_stall_seconds")
        .means("The longest gap, in seconds, once a reply has started."),
    at_least_one("keepalive_seconds")
        .means("How often, in seconds, a keep-alive is sent in a streamed reply."),
    Key::new("queue_wait_seconds", Whole(0, i64::MAX))
        .means("The longest wait, in seconds, in a model's waiting line; 0 means no limit."),
];

/// `[local]` (S-2.23).
pub(crate) const LOCAL: &[Key] = &[
    Key::new("cache_dir", Text).means(
        "The cache root; the program's llama.cpp install is in its llama.cpp folder. Default: the .runvil folder in the home folder.",
    ),
    Key::new("model_storage_dir", Text).means(
        "Where downloaded models go; listings and Remove from disk use it too. Default: the models folder inside cache_dir.",
    ),
    Key::new("llama_server_path", Text).means(
        "An exact model server program, used instead of the program's own llama.cpp install. Default: none.",
    ),
    Key::new("llama_backend", OneOf(&["auto", "cuda-blackwell", "cuda", "vulkan"]))
        .said("local.llama_backend must be auto, cuda-blackwell, cuda, or vulkan")
        .unused()
        .means("The existing format's llama.cpp build choice; accepted and kept, with no effect."),
    Key::new("scan_dirs", Custom(values::SCAN_DIRS)).means(
        "Extra folders to look for models in: each a folder (its subfolders not searched) or a table { path, subfolders = true }. A folder appears once.",
    ),
    Key::new("max_loaded_models", Whole(0, i64::MAX))
        .said("local.max_loaded_models must be a whole number, 0 or more (0 = no limit)")
        .means("The most local models loaded at once; 0 means no limit."),
    Key::new("max_queue", Whole(1, i64::MAX))
        .said("local.max_queue must be at least 1 (leave it out for the default)")
        .means("The waiting-line limit per model. Left out: 16 per request slot, at least 64."),
    Key::new("idle_unload_seconds", Custom(values::IDLE_UNLOAD))
        .means("Unload a model after this many seconds unused: 0 (never) or at least 60."),
    Key::new("load_on_request", Bool).means("Load the model a request names."),
    Key::new("idle_unload_save_slots", Bool)
        .means("Save conversations when a model is unloaded for idleness."),
    Key::new("idle_unload_requested_only", Bool)
        .means("Unload for idleness only the models a request loaded."),
    Key::new("pin_in_memory", Bool)
        .means("Keep models in memory; they are never unloaded for idleness."),
    Key::new("reserve_ram", Bool).means(
        "Whether a model file may be locked into the computer's memory; false leaves that memory free for the computer.",
    ),
    Key::new("co_residency", OneOf(&["off", "fit", "always"]))
        .said("local.co_residency must be off, fit, or always")
        .means("Several models side by side: off, fit or always."),
    Key::new("vram_fraction", Number(0.1, 1.0))
        .said("local.vram_fraction must be from 0.1 to 1.0 (the share of a graphics card a model may use)")
        .means("The share of a graphics card a model load may use."),
    Key::new("stats_interval_seconds", Whole(0, i64::MAX))
        .said("local.stats_interval_seconds must be a whole number, 0 or more (0 = off)")
        .means("Speed statistics in the log every this many seconds; 0 means off."),
    Key::new("embedding_model", Custom(values::EMBEDDING_MODEL))
        .means("The model that answers embeddings by default. Left out: the built-in default."),
    Key::new("embedding_device", OneOf(&["auto", "cpu", "gpu"]))
        .said("local.embedding_device must be auto, cpu, or gpu")
        .means("Where the embedding model runs: auto, cpu or gpu."),
];

/// `[downloads]` (S-2.24).
pub(crate) const DOWNLOADS: &[Key] = &[
    Key::new("hub", OneOf(&["huggingface", "modelscope"]))
        .said("downloads.hub must be huggingface or modelscope")
        .means("Where models are listed and downloaded from. Left out: chosen automatically."),
    Key::new("transport", OneOf(&["http", "xet", "auto"]))
        .said("Download transport must be one of: http, xet, auto.")
        .means("How files are fetched: http, xet or auto."),
    Key::new("speed_limit_mbps", Custom(values::SPEED_LIMIT)).means(
        "Download speed limit in Mbit/s (1 Mbit/s is 125,000 bytes a second); 0 means none. Running downloads keep their speed.",
    ),
    Key::new("on_request", Bool)
        .means("Download a model a request names (only with [local] load_on_request on)."),
];

/// `[hf]` (S-2.25).
pub(crate) const HF: &[Key] = &[
    Key::new("base_url", Text).means("The Hugging Face address; a mirror may be named."),
    Key::new("cache_dir", Text).means(
        "The Hugging Face hub cache, read only. Default: from HF_HUB_CACHE or HF_HOME, else the .cache folder's huggingface hub folder in the home folder.",
    ),
    Key::new("token", Text).said(SECRET_TEXT).means(
        "The Hugging Face token, a secret. HF_TOKEN, when set, wins over a token saved from the Settings page. Default: none.",
    ),
];

/// `[tools.web_search]` (S-23.8).
pub(crate) const WEB_SEARCH: &[Key] = &[
    Key::new("provider", OneOf(&["brave"]))
        .said("tools.web_search.provider must be brave")
        .means("The search provider: brave (Brave Search). Needed when the section is there."),
    Key::new("api_key", Text)
        .said(SECRET_TEXT)
        .means("The provider's key, a secret: text, or a ${VAR} reference. Default: none."),
    Key::new("base_url", Custom(values::WEB_ADDRESS)).means(
        "The provider's address: an https:// address, or a plain http:// one only on this computer.",
    ),
    Key::new("default_count", Custom(values::COUNT))
        .means("Results when a request gives no count; not above max_count."),
    Key::new("max_count", Custom(values::COUNT)).means("The most results a request can get."),
    Key::new("max_per_host", Custom(values::COUNT)).means("The most results from one site."),
    Key::new("default_freshness", Custom(values::FRESHNESS)).means(
        "Freshness when a request gives none: \"\" (none), pd, pw, pm, py or YYYY-MM-DDtoYYYY-MM-DD.",
    ),
    Key::new("default_safesearch", Custom(values::SAFESEARCH)).means(
        "Safe search when a request gives none: \"\" (the provider's own), off, moderate or strict.",
    ),
    Key::new("strip_tracking", Bool).means("Remove tracking parameters from result links."),
];

/// `[tools]`: only `[tools.web_search]`.
pub(crate) const TOOLS: &[Key] = &[Key::new("web_search", Table(WEB_SEARCH))
    .means("The web search for programs. Without this table the search route answers 404.")];

/// `[stt]` (S-23.2).
pub(crate) const STT: &[Key] = &[
    at_least_one("window_seconds")
        .means("Seconds of the latest audio transcribed in each pass."),
    at_least_one("interval_ms").means("Milliseconds between passes while a take records."),
    Key::new("vocabulary", TextList).means(
        "Words both passes are steered toward (names, terms). One longer than the speech model's prompt room is cut to fit.",
    ),
    Key::new("whisper_backend", OneOf(&["auto", "cpu", "cuda"]))
        .said("stt.whisper_backend must be auto, cpu, or cuda")
        .means("Which build of the speech runtime to use on Windows x86-64 and Linux x86-64."),
];

/// `[ui]` (S-2.30).
pub(crate) const UI: &[Key] = &[Key::new("favorite_models", TextList)
    .said("ui.favorite_models must be a list of model names")
    .means(
        "Models shown first, marked as favourites and in this order, in the Settings page's model lists and pickers. A name that matches no model is kept and skipped.",
    )];

/// `[workshop]`: accepted with no effect (S-2.32).
pub(crate) const WORKSHOP: &[Key] = &[
    Key::new("bind", Text)
        .unused()
        .means("The existing format's Workshop address; accepted and kept, with no effect."),
    Key::new("open_browser", Bool).unused().means(
        "The existing format's browser switch for Workshop; accepted and kept, with no effect.",
    ),
];

#[cfg(test)]
#[path = "keys-tests.rs"]
mod tests;
