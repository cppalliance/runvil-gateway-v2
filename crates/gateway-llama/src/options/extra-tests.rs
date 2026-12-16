//! The model's `extra_args` and `env` in a load's options (S-11.3,
//! S-11.23): a split of `options-tests.rs`, which would pass 500 lines.

use super::LoadOptions;
use super::build as of;
use crate::help::Help;
use crate::options::Hold;
use crate::scratch::TestModel as LocalModel;
use crate::server::arguments;
use std::ffi::OsString;
use std::path::Path;
/// A help in llama-server's layout listing the options the load uses,
/// `--kv-unified` among them.
const HELP: &str = "\
-c,    --ctx-size N                     size of the prompt context
-ngl,  --gpu-layers, --n-gpu-layers N   max. number of layers to store in VRAM
--fit [on|off]                          fit unset arguments to the device memory
-fa,   --flash-attn [on|off|auto]       set Flash Attention use
-ctk,  --cache-type-k TYPE              KV cache data type for K
-ctv,  --cache-type-v TYPE              KV cache data type for V
-kvu,  --kv-unified                     use a single unified KV buffer
--metrics, --no-metrics                 enable prometheus compatible metrics endpoint
--context-shift, --no-context-shift     whether to use context shift
--slot-save-path PATH                   path to save slot kv cache
";

/// The saved-conversations folder the tests' loads are given.
const SLOTS: &str = "C:/home/.runvil/runtime/llama-slots";

/// The `[[local_model]]` entry written `lines` (after its name and
/// source), read as the settings file reads it.
fn entry(lines: &str) -> LocalModel {
    toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap()
}

/// The load options of the entry `lines` with [`HELP`] and [`SLOTS`].
fn options(lines: &str) -> LoadOptions {
    of(
        &entry(lines).spec(),
        Hold::default(),
        &Help::parse(HELP),
        Some(Path::new(SLOTS)),
        (Path::new(r"C:\Users\someone"), Path::new("C:/templates")),
    )
}

fn texts(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

/// [`options`]' command line options, as text.
fn args(lines: &str) -> Vec<String> {
    texts(&options(lines).args)
}

/// [`options`]' environment, as text.
fn env(lines: &str) -> Vec<(String, String)> {
    options(lines)
        .env
        .iter()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

/// How often `word` is in `args`.
fn count(args: &[String], word: &str) -> usize {
    args.iter().filter(|arg| *arg == word).count()
}

#[test]
fn s11_3_s1_7_extra_args_come_last_after_the_start_up_defaults() {
    let model = entry(
        "context = 8192\nextra_args = [\"--threads\", \"3\", \"--top-k\", \"5\", \"--rope-scaling\", \"linear\"]\n",
    );
    let options = of(
        &model.spec(),
        Hold::default(),
        &Help::parse(HELP),
        Some(Path::new(SLOTS)),
        (Path::new("C:/home"), Path::new("C:/templates")),
    );
    let file = Path::new("C:/models/m.gguf");
    assert_eq!(
        texts(&arguments("m", file, 8123, &options.args)),
        [
            "-m",
            "C:/models/m.gguf",
            "--host",
            "127.0.0.1",
            "--port",
            "8123",
            "--alias",
            "m",
            "--jinja",
            "--no-webui",
            "-c",
            "8192",
            "--fit",
            "on",
            "--flash-attn",
            "on",
            "--metrics",
            "--no-context-shift",
            "--slot-save-path",
            SLOTS,
            "--threads",
            "3",
            "--top-k",
            "5",
            "--rope-scaling",
            "linear",
        ]
    );
    assert_eq!(
        options.extra_args,
        ["--threads", "3", "--top-k", "5", "--rope-scaling", "linear"]
    );
    // Items are passed exactly as written, spaces and all.
    let words = args("extra_args = [\"--alias-like value\", \" -x \", \"\"]\n");
    assert_eq!(words[words.len() - 3..], ["--alias-like value", " -x ", ""]);
}

#[test]
fn s11_4_a_context_in_extra_args_leaves_out_the_gateways() {
    for extra in [
        "[\"-c\", \"4096\"]",
        "[\"--ctx-size\", \"4096\"]",
        "[\"--ctx_size\", \"4096\"]",
        "[\" -c \", \"4096\"]",
    ] {
        let words = args(&format!("context = 8192\nextra_args = {extra}\n"));
        assert!(!words.contains(&"8192".to_owned()), "{extra}: {words:?}");
        assert_eq!(words[words.len() - 1], "4096", "{extra}: {words:?}");
    }
    // A value that looks like `-c` is not the option.
    let words = args("context = 8192\nextra_args = [\"--override-kv\", \"-1\"]\n");
    assert_eq!(words[..2], ["-c", "8192"], "{words:?}");
}

#[test]
fn s11_6_layers_in_extra_args_leave_out_the_gateways_layer_options() {
    // Ruling 1 of PLAN-12.md: they are layers chosen by hand, so the
    // Gateway gives none of its own layer or `--fit` options. The entry's
    // 0 layers still hide NVIDIA cards (S-11.6, the conductor's ruling on
    // 19.3's review).
    for extra in [
        "[\"-ngl\", \"12\"]",
        "[\"--gpu-layers\", \"12\"]",
        "[\"--n-gpu-layers\", \"12\"]",
        "[\"--n_gpu_layers\", \"12\"]",
        "[\"--fit\", \"off\"]",
        "[\"-fit\", \"off\"]",
    ] {
        for layers in [
            "",
            "gpu_layers = \"auto\"\n",
            "gpu_layers = 7\n",
            "gpu_layers = 0\n",
            "gpu_layers = -1\n",
        ] {
            let lines = format!("{layers}extra_args = {extra}\n");
            let told = options(&lines);
            let words = texts(&told.args);
            let given = &words[..words.len() - 2];
            assert!(
                !given
                    .iter()
                    .any(|word| word == "--fit" || word == "--n-gpu-layers"),
                "{lines}: {words:?}"
            );
            let hidden = [(OsString::from("CUDA_VISIBLE_DEVICES"), OsString::from("-1"))];
            if layers
                == "gpu_layers = 0
"
            {
                assert_eq!(told.env, hidden, "{lines}");
            } else {
                assert!(told.env.is_empty(), "{lines}: {:?}", told.env);
            }
        }
    }
}

#[test]
fn s11_6_s11_23_an_env_setting_cuda_visible_devices_wins() {
    assert_eq!(
        env("gpu_layers = 0\nenv = { CUDA_VISIBLE_DEVICES = \"1\" }\n"),
        [("CUDA_VISIBLE_DEVICES".to_owned(), "1".to_owned())]
    );
    if cfg!(windows) {
        // Windows reads variable names in any letter case.
        assert_eq!(
            env("gpu_layers = 0\nenv = { cuda_visible_devices = \"\" }\n"),
            [("cuda_visible_devices".to_owned(), String::new())]
        );
    }
    // The layers are still the processor's.
    let words = args("gpu_layers = 0\nenv = { CUDA_VISIBLE_DEVICES = \"1\" }\n");
    assert_eq!(words[..4], ["--n-gpu-layers", "0", "--fit", "off"]);
}

#[test]
fn s11_23_env_comes_after_the_gateways_own_variables() {
    assert_eq!(
        env(
            "gpu_layers = 0\nenv = { RGW_B = \"two\", RGW_A = \"one\", LLAMA_API_KEY = \"own\" }\n"
        ),
        [
            ("CUDA_VISIBLE_DEVICES".to_owned(), "-1".to_owned()),
            ("LLAMA_API_KEY".to_owned(), "own".to_owned()),
            ("RGW_A".to_owned(), "one".to_owned()),
            ("RGW_B".to_owned(), "two".to_owned()),
        ]
    );
    // No `env`: only what the Gateway itself sets, and nothing on the
    // command line.
    assert!(env("").is_empty());
    let words = args("env = { RGW_A = \"sk-not-on-the-command-line\" }\n");
    assert!(
        !words.iter().any(|word| word.contains("sk-not-on")),
        "{words:?}"
    );
}

#[test]
fn s11_8_s11_25_flash_attention_in_extra_args_leaves_out_the_gateways() {
    for extra in ["[\"-fa\", \"on\"]", "[\"--flash-attn\", \"on\"]"] {
        for wanted in ["", "flash_attention = false\n"] {
            let lines = format!("{wanted}cache_type_v = \"q8_0\"\nextra_args = {extra}\n");
            let words = args(&lines);
            assert_eq!(
                count(&words, "-fa") + count(&words, "--flash-attn"),
                1,
                "{lines}: {words:?}"
            );
            // Turned on by `extra_args`: the value format as written.
            assert!(
                words
                    .windows(2)
                    .any(|pair| pair == ["--cache-type-v", "q8_0"]),
                "{lines}: {words:?}"
            );
        }
    }
    // Turned off by `extra_args`: a quantized value format is given as
    // `f16`, the key format as written.
    for off in ["off", "OFF", "0", "disabled"] {
        let lines = format!(
            "cache_type_k = \"q8_0\"\ncache_type_v = \"q8_0\"\nextra_args = [\"-fa\", \"{off}\"]\n"
        );
        let words = args(&lines);
        assert_eq!(count(&words, "--flash-attn"), 0, "{lines}: {words:?}");
        assert!(
            words
                .windows(2)
                .any(|pair| pair == ["--cache-type-v", "f16"]),
            "{lines}: {words:?}"
        );
        assert!(
            words
                .windows(2)
                .any(|pair| pair == ["--cache-type-k", "q8_0"]),
            "{lines}: {words:?}"
        );
    }
}

#[test]
fn s11_8_a_memory_format_in_extra_args_leaves_out_the_gateways() {
    let both = "cache_type_k = \"q8_0\"\ncache_type_v = \"q4_0\"\n";
    for (extra, key, value) in [
        ("[\"-ctk\", \"f16\"]", false, true),
        ("[\"--cache-type-k\", \"f16\"]", false, true),
        ("[\"-ctv\", \"f16\"]", true, false),
        ("[\"--cache-type-v\", \"f16\"]", true, false),
        ("[\"-ctk\", \"f16\", \"-ctv\", \"f16\"]", false, false),
    ] {
        let words = args(&format!("{both}extra_args = {extra}\n"));
        let given = &words[..words.len() - 2];
        assert_eq!(
            given.contains(&"--cache-type-k".to_owned()),
            key,
            "{extra}: {words:?}"
        );
        assert_eq!(
            given.contains(&"--cache-type-v".to_owned()),
            value,
            "{extra}: {words:?}"
        );
    }
}

#[test]
fn s11_11_start_up_defaults_give_way_to_extra_args() {
    for extra in ["--metrics", "--no-metrics"] {
        let words = args(&format!("extra_args = [\"{extra}\"]\n"));
        assert_eq!(
            count(&words, "--metrics") + count(&words, "--no-metrics"),
            1,
            "{words:?}"
        );
        assert_eq!(words.last().map(String::as_str), Some(extra));
        assert!(
            words.contains(&"--no-context-shift".to_owned()),
            "{words:?}"
        );
    }
    for extra in ["--context-shift", "--no-context-shift"] {
        let words = args(&format!("extra_args = [\"{extra}\"]\n"));
        assert_eq!(
            count(&words, "--context-shift") + count(&words, "--no-context-shift"),
            1,
            "{words:?}"
        );
        assert_eq!(words.last().map(String::as_str), Some(extra));
        assert!(words.contains(&"--metrics".to_owned()), "{words:?}");
    }
    // The saved-conversations folder is always the Gateway's.
    let words = args("extra_args = [\"--no-metrics\", \"--context-shift\"]\n");
    assert!(
        words
            .windows(2)
            .any(|pair| pair == ["--slot-save-path", SLOTS]),
        "{words:?}"
    );
}

#[test]
fn s11_19_a_template_in_extra_args_wins_over_chat_template_file() {
    for extra in [
        "[\"--chat-template\", \"chatml\"]",
        "[\"--chat-template-file\", \"C:/t/other.jinja\"]",
    ] {
        let lines = format!("chat_template_file = \"C:/t/mine.jinja\"\nextra_args = {extra}\n");
        let words = args(&lines);
        assert!(
            !words.contains(&"C:/t/mine.jinja".to_owned()),
            "{lines}: {words:?}"
        );
    }
    let words =
        args("chat_template_file = \"C:/t/mine.jinja\"\nextra_args = [\"--top-k\", \"5\"]\n");
    assert!(words.contains(&"C:/t/mine.jinja".to_owned()), "{words:?}");
}

#[test]
fn s11_26_kv_unified_is_never_passed() {
    // On the "later" list: not even with several request slots on a build
    // that lists it.
    for lines in [
        "",
        "parallel = 4\n",
        "parallel = 1\n",
        "parallel = 64\ngpu_layers = 0\n",
    ] {
        let words = args(lines);
        assert!(
            !words
                .iter()
                .any(|word| word == "--kv-unified" || word == "-kvu"),
            "{lines}: {words:?}"
        );
    }
}

#[test]
fn s11_23_load_environment_values_never_show_in_debug_output() {
    // A value of the model's `env` may be a key (D-146): the load's debug
    // output, and so a launch's, names the variables only.
    let told = options(
        "gpu_layers = 0
env = { RGW_SECRET = \"sk-do-not-print-1234\" }
",
    );
    let shown = format!("{told:?}");
    assert!(shown.contains("RGW_SECRET"), "{shown}");
    assert!(shown.contains("CUDA_VISIBLE_DEVICES"), "{shown}");
    assert!(!shown.contains("sk-do-not-print-1234"), "{shown}");
    assert!(!shown.contains("\"-1\""), "{shown}");
}

#[test]
fn s11_23_a_launchs_debug_output_never_shows_env_values() {
    use std::time::Duration;

    use super::LoadOptions;
    use crate::server::{LaunchSpec as Launch, Limits};
    let options = LoadOptions {
        env: vec![(
            OsString::from("RGW_SECRET"),
            OsString::from("sk-hidden-5678"),
        )],
        ..LoadOptions::default()
    };
    let (ports, progress) = (
        crate::server::Ports::default(),
        gateway_platform::Progress::new(),
    );
    let task = progress.begin("Starting m");
    let limit = Duration::from_secs(1);
    let launch = Launch {
        program: Path::new("llama-server"),
        name: "m",
        file: Path::new("m.gguf"),
        options: &options,
        gpu_layers: None,
        logs_dir: Path::new("logs"),
        secrets: &gateway_platform::Secrets::default(),
        ports: &ports,
        limits: Limits {
            stall: limit,
            max: limit,
        },
        bytes_total: 0,
        task: &task,
        record: &crate::children::Record::default(),
        card: None,
        copy: None,
    };
    let shown = format!("{launch:?}");
    assert!(
        shown.contains("RGW_SECRET") && !shown.contains("sk-hidden"),
        "{shown}"
    );
}
