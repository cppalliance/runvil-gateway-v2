//! The checks of every section and key (S-2.4, S-2.5, S-2.32), `${NAME}`
//! references and `.env` (S-2.3), and the rules across entries.

use super::Settings;
use super::SettingsError;
use super::parse_with;
use super::unsaved_key;
use std::path::Path;
/// The smallest valid file.
const MINIMAL: &str = "config-version = 0\n[server]\napi_key = \"k\"\n";

/// The settings in `text`, with only `FROM_ENV=value` and `EMPTY=` set.
fn read(text: &str) -> Result<Settings, SettingsError> {
    let var = |name: &str| match name {
        "FROM_ENV" => Some("value".to_owned()),
        "EMPTY" => Some(String::new()),
        _ => None,
    };
    parse_with(
        Path::new("s.toml"),
        text,
        &var,
        Vec::new(),
        &mut unsaved_key,
    )
}

/// The problems of `text`, after [`MINIMAL`].
fn problems(text: &str) -> Vec<String> {
    match read(&format!("{MINIMAL}{text}")) {
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        other => panic!("expected problems, got {other:?}"),
    }
}

/// Whether `text`, after [`MINIMAL`], is valid.
fn valid(text: &str) -> Settings {
    read(&format!("{MINIMAL}{text}")).unwrap()
}

/// A file written for the existing Gateway, with every key S-2.32 lists.
const OLD_FORMAT: &str = include_str!("old-format.toml");

#[test]
fn s2_32_c12_3_every_key_of_the_existing_format_is_accepted() {
    let settings = read(OLD_FORMAT).unwrap();
    assert_eq!(settings.api_key.as_str(), "value");
    // Its pinned link model (S-18.37) is an entry too, outside the profile.
    assert_eq!(settings.local_models.len(), 2);
    // The profile's speech model is not a start-up local model (S-23.3).
    assert_eq!(settings.start_up_models(Some("default")), ["local-chat"]);
    // Each key with no effect is named once (S-2.5).
    for key in [
        "workshop.bind",
        "workshop.open_browser",
        "local.llama_backend",
        "dominion \"gpu0\".max_concurrency",
        "endpoint \"openai\".dominion",
        "model \"cloud-chat\".tool_dialect",
        "model \"cloud-chat\".default_max_tokens",
        "local_model \"local-chat\".vram_gb",
        "stt_model \"whisper-base\".vram_gb",
    ] {
        let line = format!("{key} is accepted but has no effect in this Gateway");
        assert_eq!(
            settings.notes.iter().filter(|note| **note == line).count(),
            1,
            "{line} in {:?}",
            settings.notes
        );
    }
}

#[test]
fn s2_5_s2_32_unknown_keys_and_sections_are_problems() {
    let found = problems(
        "[server.extra]\n[local]\nnot_a_key = 1\n[gpu]\n[[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\nlayers = 3\n\
         [local_model.speculative]\nkind = \"mtp\"\n[workshop.stt]\nwindow_seconds = 3\n",
    );
    same(
        found,
        &[
            "unknown setting server.extra",
            "unknown setting local.not_a_key",
            "unknown section [gpu]",
            "unknown setting local_model \"m\".layers",
            "unknown setting local_model \"m\".speculative.kind",
            "unknown setting workshop.stt",
        ],
    );
}

#[test]
fn s2_5_config_version_must_be_0() {
    let missing = read("[server]\napi_key = \"k\"\n").unwrap_err().to_string();
    assert!(
        missing.contains("config-version is missing (it must be 0)"),
        "{missing}"
    );
    let wrong = read("config-version = 1\n[server]\napi_key = \"k\"\n")
        .unwrap_err()
        .to_string();
    assert!(wrong.contains("config-version must be 0"), "{wrong}");
}

#[test]
fn s2_4_s2_22_s2_23_every_problem_is_reported_in_one_message() {
    let found = problems(
        "[timeouts]\nload_stall_seconds = 0\nqueue_wait_seconds = -1\n[local]\nco_residency = \"sometimes\"\nvram_fraction = 1.5\n\
         max_loaded_models = -1\nmax_queue = 0\nidle_unload_seconds = 30\nstats_interval_seconds = 1.5\n\
         embedding_device = \"npu\"\nload_on_request = \"yes\"\nllama_backend = \"rocm\"\n",
    );
    same(
        found,
        &[
            "timeouts.load_stall_seconds must be at least 1",
            "timeouts.queue_wait_seconds: a whole number, 0 or more",
            "local.co_residency must be off, fit, or always",
            "local.vram_fraction must be from 0.1 to 1.0 (the share of a graphics card a model may use)",
            "local.max_loaded_models must be a whole number, 0 or more (0 = no limit)",
            "local.max_queue must be at least 1 (leave it out for the default)",
            "local.idle_unload_seconds must be 0 (off) or at least 60",
            "local.stats_interval_seconds must be a whole number, 0 or more (0 = off)",
            "local.embedding_device must be auto, cpu, or gpu",
            "local.load_on_request: true or false",
            "local.llama_backend must be auto, cuda-blackwell, cuda, or vulkan",
        ],
    );
}

#[test]
fn s2_21_s2_24_s2_28_s2_30_s2_31_server_download_and_page_values_are_checked() {
    let found = problems(
        "lan_port = 0\nmax_request_mb = 0\nrequest_monitor = 1\nlog_level = \"loud\"\n\
         cloud_models_url = \"http://sheet\"\ncors_origins = [\"https://ok.example:8443\", \"*\", \"https://x/path\"]\n\
         [downloads]\nhub = \"github\"\ntransport = \"ftp\"\nspeed_limit_mbps = -1\n[ui]\nfavorite_models = [1]\n",
    );
    same(
        found,
        &[
            "server.lan_port must be a whole number from 1 to 65535",
            "server.max_request_mb must be at least 1",
            "server.request_monitor: true or false",
            "server.log_level must be error, warn, info, debug, or trace",
            "server.cloud_models_url must be an https:// address",
            "server.cors_origins: \"*\" is not a website origin (scheme://host[:port], no path; \"*\" is not allowed)",
            "downloads.hub must be huggingface or modelscope",
            "Download transport must be one of: http, xet, auto.",
            "downloads.speed_limit_mbps must be a number of Mbit/s above zero, or 0 for no limit",
            "ui.favorite_models must be a list of model names",
        ],
    );
}

#[test]
fn s3_19_s2_31_cors_origins_is_read() {
    assert!(valid("").cors_origins.is_empty());
    let written = "cors_origins = [\"http://a.example\", \"https://B.example:8443\"]\n";
    assert_eq!(
        valid(written).cors_origins,
        ["http://a.example", "https://B.example:8443"]
    );
}

#[test]
fn s3_21_s2_31_public_tunnel_is_read_and_off_by_default() {
    assert!(!valid("").public_tunnel);
    assert!(valid("public_tunnel = true\n").public_tunnel);
    assert!(!valid("public_tunnel = false\n").public_tunnel);
}

#[test]
fn s2_29_max_request_mb_is_read() {
    assert_eq!(valid("").request_limit, 64 * 1024 * 1024);
    assert_eq!(valid("max_request_mb = 2\n").request_limit, 2 * 1024 * 1024);
}

#[test]
fn s2_3_references_are_resolved_in_text_values_only() {
    let settings = valid(
        "[hf]\nbase_url = \"http://127.0.0.1:9/${FROM_ENV}/$$/${EMPTY}\"\n# ${NOT_SET} in a comment\n",
    );
    assert_eq!(settings.hf_base_url, "http://127.0.0.1:9/value/$");
    let found = problems("[hf]\nbase_url = \"${NOT_SET}\"\ntoken = \"${FROM_ENV\"\n");
    same(
        found,
        &[
            "the variable NOT_SET is not set (in hf.base_url)",
            "a ${ is not closed with } (in hf.token)",
        ],
    );
    let key = read("config-version = 0\n[server]\napi_key = \"${EMPTY}\"\n")
        .unwrap_err()
        .to_string();
    assert!(key.contains("server.api_key must not be empty"), "{key}");
}

#[test]
fn s2_3_dot_env_lines_are_read_and_bad_ones_named() {
    let read = super::dot_env::parse(
        Path::new(".env"),
        "# keys\n\nexport A=1\nB = \"two words\"\nC='x'\n1BAD=2\nno equals sign\n",
    );
    assert_eq!(
        read.values,
        [
            ("A".to_owned(), "1".to_owned()),
            ("B".to_owned(), "two words".to_owned()),
            ("C".to_owned(), "x".to_owned()),
        ]
    );
    assert_eq!(
        read.problems,
        [
            ".env (.env) line 6: expected NAME=value",
            ".env (.env) line 7: expected NAME=value",
        ]
    );
    let earlier = vec![".env (.env) line 6: expected NAME=value".to_owned()];
    let error = parse_with(
        Path::new("s.toml"),
        MINIMAL,
        &|_| None,
        earlier,
        &mut unsaved_key,
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("1 problem(s): .env (.env) line 6"),
        "{error}"
    );
}

#[test]
fn s2_3_a_dot_env_starting_with_a_byte_order_mark_is_read() {
    for text in ["\u{feff}A=1\n", "\u{feff}# keys\nA=1\n"] {
        let read = super::dot_env::parse(Path::new(".env"), text);
        assert_eq!(read.values, [("A".to_owned(), "1".to_owned())], "{text:?}");
        assert!(read.problems.is_empty(), "{:?}", read.problems);
    }
}

#[test]
fn s23_3_s1_2_the_start_up_profile_s_speech_models_are_not_local_models() {
    let settings = valid(
        "[[local_model]]\nname = \"chat\"\nsource = \"o/r:Q\"\n\
         [[stt_model]]\nname = \"ears\"\nrole = \"interim\"\nsource = \"https://h/e.bin\"\n\
         [[profile]]\nname = \"default\"\nmodels = [\"ears\", \"chat\"]\n",
    );
    assert_eq!(settings.start_up_models(Some("default")), ["chat"]);
}

#[test]
fn s2_4_s2_5_profiles_and_model_names_follow_the_rules() {
    let found = problems(
        "[[local_model]]\nname = \"a\"\nsource = \"o/r:Q\"\n[[local_model]]\nname = \"a\"\nsource = \"o/s:Q\"\n\
         [[endpoint]]\nid = \"e\"\nbase_url = \"https://x/v1\"\n[[model]]\nname = \"online\"\nendpoints = [\"e\"]\n\
         [[profile]]\nname = \"p\"\nmodels = [\"a\", \"a\", \"online\", \"nowhere\"]\n[[profile]]\nname = \"p\"\n\
         [[profile]]\nname = \" q\"\n[[profile]]\nname = \"..\"\n[[profile]]\nname = \"x/y\"\n[[profile]]\nname = \"\"\n",
    );
    same(
        found,
        &[
            "model name \"a\" is used more than once",
            "profile \"p\" names \"a\" more than once",
            "profile \"p\" names the online model \"online\"; profiles name only [[local_model]] and [[stt_model]] entries",
            "profile \"p\" names \"nowhere\", which is not a [[local_model]] or [[stt_model]] entry",
            "profile name \"p\" is used more than once",
            "profile \" q\": the name has spaces around it",
            "profile \"..\": the name cannot be . or ..",
            "profile \"x/y\": the name cannot hold / or \\",
            "a [[profile]] has an empty name",
        ],
    );
}

#[test]
fn s23_3_speech_models_and_profiles_are_checked() {
    let speech = |name: &str, role: &str| {
        format!(
            "[[stt_model]]\nname = \"{name}\"\nrole = \"{role}\"\nsource = \"https://h/{name}.bin\"\n"
        )
    };
    let found = problems(&format!(
        "{}{}{}[[stt_model]]\nname = \"bad\"\nrole = \"draft\"\nsource = \"http://h/b.bin\"\nsha256 = \"abc\"\n\
         [[profile]]\nname = \"two\"\nmodels = [\"i1\", \"i2\"]\n[[profile]]\nname = \"lonely\"\nmodels = [\"f\"]\n",
        speech("i1", "interim"),
        speech("i2", "interim"),
        speech("f", "final"),
    ));
    same(
        found,
        &[
            "stt_model \"bad\".role must be interim or final",
            "stt_model \"bad\": http://h/b.bin is plain http; only https links may be downloaded",
            "stt_model \"bad\".sha256 must be 64 hexadecimal digits",
            "stt_model \"bad\": role is missing",
            "stt_model \"bad\": source is missing",
            "profile \"two\" names more than one interim speech model: i1 and i2",
            "profile \"lonely\" names the final speech model f without an interim one; add one interim speech model or remove the final one",
        ],
    );
}

#[test]
fn s23_3_spaces_around_a_speech_model_s_pin_are_ignored() {
    // D-144, as S-18.37: any letter case, surrounding spaces ignored.
    let pin = "AB".repeat(32);
    valid(&format!(
        "[[stt_model]]\nname = \"s\"\nrole = \"interim\"\nsource = \"https://h/s.bin\"\nsha256 = \"  {pin}\\t\"\n"
    ));
    let (head, tail) = pin.split_at(32);
    same(
        problems(&format!(
            "[[stt_model]]\nname = \"s\"\nrole = \"interim\"\nsource = \"https://h/s.bin\"\nsha256 = \"{head} {tail}\"\n"
        )),
        &["stt_model \"s\".sha256 must be 64 hexadecimal digits"],
    );
}

#[test]
fn s2_26_s11_2_s6_9_s6_18_load_and_sampling_settings_are_checked() {
    let found = problems(
        "[[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\ncontext = 0\nparallel = true\ngpu_layers = \"all\"\n\
         flash_attention = 1\nmemory_mapping = \"swap\"\nn_batch = 70000\ncache_type_k = 8\nenv = { A = 1 }\n\
         reasoning_budget = -2\ndefault_top_k = 1.5\ndefault_temperature = 3\nengine = \"onnx\"\nkind = \"tts\"\n\
         [local_model.speculative]\ndraft_max = 17\n",
    );
    same(
        found,
        &[
            "local_model \"m\": `context` must be a whole number from 1 to 1048576",
            "local_model \"m\": `parallel`: Expected a number, got a boolean.",
            "local_model \"m\": `gpu_layers` must be \"auto\" or a whole number from -1 to 2147483647",
            "local_model \"m\": `flash_attention` must be true or false",
            "local_model \"m\": `memory_mapping` must be one of auto, none, mmap, mlock, mmap-mlock, direct-io",
            "local_model \"m\": `n_batch` must be a whole number from 1 to 65536",
            "local_model \"m\": `cache_type_k` must be a string",
            "local_model \"m\".env must be a table of text values",
            "local_model \"m\": llama-server --reasoning-budget requires a value of at least -1",
            "local_model \"m\".default_top_k: a whole number from -1 to 100",
            "local_model \"m\".default_temperature: a number from 0 to 2",
            "local_model \"m\".engine: one of llama-cpp, sglang, vllm, npu",
            "local_model \"m\".kind: one of chat, embedding, classifier",
            "local_model \"m\": `speculative.draft_max` must be a whole number from 1 to 16",
        ],
    );
}

#[test]
fn s11_2_gpu_layers_true_or_false_is_a_boolean_where_a_number_belongs() {
    // S-11.7 gives the same message on the load route, not built yet.
    let found = problems(
        "[[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\ngpu_layers = true\n\
         [[local_model]]\nname = \"n\"\nsource = \"o/r:Q\"\ngpu_layers = false\n\
         [[local_model]]\nname = \"o\"\nsource = \"o/r:Q\"\ngpu_layers = -2\n",
    );
    same(
        found,
        &[
            "local_model \"m\": `gpu_layers`: Expected a number, got a boolean.",
            "local_model \"n\": `gpu_layers`: Expected a number, got a boolean.",
            "local_model \"o\": `gpu_layers` must be \"auto\" or a whole number from -1 to 2147483647",
        ],
    );
}

#[test]
fn s9_2_each_key_check_has_its_message() {
    let found = problems(
        "[[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\nkind = \"speech\"\ndescription = 3\n\
         parallel_tool_calls = \"yes\"\nmax_output = 0\n\
         [[local_model]]\nname = \"n\"\nsource = \"o/r:Q\"\ncontext = 10\nmax_output = 11\n",
    );
    same(
        found,
        &[
            "local_model \"m\".kind: one of chat, embedding, classifier",
            "local_model \"m\".description: a string",
            "local_model \"m\".parallel_tool_calls: true or false",
            "local_model \"m\".max_output: a whole number from 1 up, and not above context",
            "local_model \"n\".max_output: a whole number from 1 up, and not above context",
        ],
    );
    // Good values are read for the model list.
    let settings = valid(
        "[[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\nkind = \"embedding\"\ndescription = \"d\"\n\
         parallel_tool_calls = true\nmax_output = 9\ndefault_temperature = 1\n",
    );
    let model = &settings.local_models[0];
    assert_eq!(model.kind.as_deref(), Some("embedding"));
    assert_eq!(model.description.as_deref(), Some("d"));
    assert_eq!(model.parallel_tool_calls, Some(true));
    assert_eq!(model.max_output, Some(9));
    assert_eq!(model.default_temperature, Some(1.0));
}

#[test]
fn s15_1_s14_34_s9_2_rules_inside_one_entry() {
    let found = problems(
        "[[local_model]]\nname = \"m\"\nsource = \"C:/models/m.gguf\"\ncontext = 100\nmax_output = 200\nkind = \"embedding\"\n\
         adapters = [{ path = \"a.gguf\", scale = 3 }, { path = \"a.gguf\" }, { file = \"b\" }]\n\
         [local_model.multimodal_projector]\nsource = \"auto\"\n[local_model.speculative]\ntype = \"mtp\"\n",
    );
    same(
        found,
        &[
            "local_model \"m\": LoRA 'a.gguf': `scale` must be a number from 0 to 2; duplicate LoRA path 'a.gguf'; list each adapter at most once; `adapters`: `file` is not an adapter field (use `path` and `scale`); each LoRA needs a `path` of 1 to 512 characters",
            "local_model \"m\".max_output: a whole number from 1 up, and not above context",
            "local_model \"m\": multimodal_projector source \"auto\" needs a model source of the form org/repo:QUANT; give the projector's file instead",
            "local_model \"m\": speculative decoding is only for chat models",
        ],
    );
}

#[test]
fn s9_12_aliases_are_checked() {
    let found = problems(
        "[[local_model]]\nname = \"Chat\"\nsource = \"o/r:Q\"\n[[alias]]\nname = \"Default\"\nmodel = \"x\"\n\
         [[alias]]\nname = \"-bad\"\nmodel = \"\"\n[[alias]]\nname = \"short\"\nmodel = \"x\"\n[[alias]]\nname = \"SHORT\"\nmodel = \"short\"\n\
         [[alias]]\nname = \"chat\"\nmodel = \"x\"\n",
    );
    same(
        found,
        &[
            "'default' is reserved and cannot be an alias name.",
            "Alias name '-bad' must be 1 to 64 letters, digits, '.', '_' or '-' and start with a letter or digit.",
            "Alias '-bad' needs a model to point at.",
            "Alias 'SHORT' is defined twice.",
            "Alias 'SHORT' cannot point at another alias.",
            "'chat' is already the name of a model on this server.",
        ],
    );
}

#[test]
fn s9_12_alias_names_ignore_only_plain_letter_case() {
    // The Kelvin sign (U+212A) lower-cases to "k" in Unicode, but only
    // plain letters' case is ignored: it is a bad name, not "k" again,
    // and a model it points at is not the alias "k".
    let found = problems(
        "[[alias]]\nname = \"k\"\nmodel = \"x\"\n[[alias]]\nname = \"\u{212A}\"\nmodel = \"x\"\n",
    );
    same(
        found,
        &[
            "Alias name '\u{212A}' must be 1 to 64 letters, digits, '.', '_' or '-' and start with a letter or digit.",
        ],
    );
    valid(
        "[[alias]]\nname = \"k\"\nmodel = \"x\"\n[[alias]]\nname = \"a\"\nmodel = \"\u{212A}\"\n",
    );
}

#[test]
fn s2_27_s16_1_s16_2_s23_2_s23_8_other_sections_are_checked() {
    let found = problems(
        "[[endpoint]]\nid = \"e\"\nprotocol = \"grpc\"\nheaders = { \"bad name\" = \"v\" }\n[[endpoint]]\nid = \"e\"\n[[endpoint]]\n\
         [[model]]\nname = \"o\"\nkind = \"video\"\nprovider = \"Big Co\"\n[[model]]\nname = \"p\"\nendpoints = [\"nowhere\"]\n\
         [tools.web_search]\ndefault_count = 30\nmax_count = 0\ndefault_freshness = \"week\"\ndefault_safesearch = \"on\"\n\
         [stt]\nwindow_seconds = 0\ninterval_ms = 0\nwhisper_backend = \"rocm\"\nvocabulary = \"words\"\n",
    );
    same(
        found,
        &[
            "endpoint \"e\".protocol: one of openai, anthropic, gemini",
            "endpoint \"e\": bad header name \"bad name\"",
            "model \"o\".kind: one of chat, embedding, classifier, speech",
            "model \"o\".provider: lower-case letters, digits, \".\", \"_\" and \"-\" only",
            "tools.web_search.max_count must be at least 1",
            "tools.web_search.default_freshness \"week\" is not one of pd, pw, pm, py or a date range",
            "tools.web_search.default_safesearch \"on\" is not off, moderate, strict or empty",
            "endpoint id \"e\" is used more than once",
            "an [[endpoint]] has an empty id",
            "model \"o\" has no endpoints",
            "model \"p\" names endpoint \"nowhere\", which is not defined",
            "tools.web_search.provider must be brave",
            "tools.web_search.default_count must not exceed max_count",
            "stt.window_seconds must be at least 1",
            "stt.interval_ms must be at least 1",
            "stt.whisper_backend must be auto, cpu, or cuda",
            "stt.vocabulary: a list of text",
        ],
    );
    valid(
        "[tools.web_search]\nprovider = \"brave\"\ndefault_freshness = \"2025-01-01to2025-02-01\"\n\
         [stt]\nwindow_seconds = 15\nvocabulary = [\"Runvil\"]\n",
    );
}

/// Checks `found` holds exactly `expected`, in any order: sections and
/// keys are checked in the order of their names.
fn same(mut found: Vec<String>, expected: &[&str]) {
    let mut expected: Vec<String> = expected.iter().map(|text| (*text).to_owned()).collect();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
}
