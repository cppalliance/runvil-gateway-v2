use super::LoadOptions;
use super::of as of_at;
use crate::llama::fallback::processor_options;
use crate::llama::help::Help;
use crate::llama::server::arguments;
use crate::settings::Hold;
use crate::settings::LocalModel;
use std::ffi::OsString;
use std::path::Path;
/// A help in llama-server's layout listing the options the load uses.
const HELP: &str = "\
-ngl,  --gpu-layers, --n-gpu-layers N   max. number of layers to store in VRAM
--fit [on|off]                          fit unset arguments to the device memory
-fa,   --flash-attn [on|off|auto]       set Flash Attention use
-ctk,  --cache-type-k TYPE              KV cache data type for K
-ctv,  --cache-type-v TYPE              KV cache data type for V
--context-shift, --no-context-shift     whether to use context shift
--slot-save-path PATH                   path to save slot kv cache
";

/// An older build's help: `--flash-attn` takes no value.
const BARE_HELP: &str = "\
-fa,   --flash-attn                     enable Flash Attention (default: disabled)
-ctk,  --cache-type-k TYPE              KV cache data type for K
-ctv,  --cache-type-v TYPE              KV cache data type for V
";

/// The home folder the tests' loads are given.
const HOME: &str = r"C:\Users\someone";

/// The chat templates folder the tests' loads are given (S-11.18).
const TEMPLATES: &str = r"C:\Users\someone\.runvil\runtime\chat-templates";

/// [`super::of`] with the home folder [`HOME`] and [`TEMPLATES`].
fn of(model: &LocalModel, help: &Help, slots: Option<&Path>) -> LoadOptions {
    of_at(
        model,
        Hold::default(),
        help,
        slots,
        (Path::new(HOME), Path::new(TEMPLATES)),
    )
}

/// The `[[local_model]]` entry written `lines` (after its name and
/// source), read as the settings file reads it.
fn entry(lines: &str) -> LocalModel {
    toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap()
}

fn texts(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

/// The load options of the entry `lines` with the help `help` and no
/// saved-conversations folder.
fn options(lines: &str, help: &str) -> LoadOptions {
    of(&entry(lines), &Help::parse(help), None)
}

/// [`options`]' command line options, as text.
fn args(lines: &str, help: &str) -> Vec<String> {
    texts(&options(lines, help).args)
}

/// Whether `args` holds `pair` side by side.
fn has(args: &[String], pair: [&str; 2]) -> bool {
    args.windows(2).any(|window| window == pair)
}

#[test]
fn s11_5_parallel_gives_parallel_and_left_out_gives_none() {
    let told = args("parallel = 3\n", HELP);
    assert!(has(&told, ["--parallel", "3"]), "{told:?}");
    let plain = args("", HELP);
    assert!(!plain.contains(&"--parallel".to_owned()), "{plain:?}");
}

#[test]
fn s11_6_layers_by_hand_give_n_gpu_layers_and_fit_off() {
    let told = options("gpu_layers = 99\n", HELP);
    let words = texts(&told.args);
    assert_eq!(words[..4], ["--n-gpu-layers", "99", "--fit", "off"]);
    assert!(!has(&words, ["--fit", "on"]), "{words:?}");
    // Layers on the card: the environment is left as it is.
    assert!(told.env.is_empty(), "{:?}", told.env);
}

#[test]
fn s11_6_zero_layers_hide_nvidia_cards_from_the_model_server() {
    let told = options("gpu_layers = 0\n", HELP);
    assert_eq!(
        texts(&told.args)[..4],
        ["--n-gpu-layers", "0", "--fit", "off"]
    );
    assert_eq!(
        told.env,
        [(OsString::from("CUDA_VISIBLE_DEVICES"), OsString::from("-1"))]
    );
}

#[test]
fn s11_6_auto_or_left_out_gives_fit_on() {
    for lines in ["", "gpu_layers = \"auto\"\n"] {
        let told = options(lines, HELP);
        let words = texts(&told.args);
        assert_eq!(words[..2], ["--fit", "on"], "{lines:?}");
        assert!(
            !words
                .iter()
                .any(|word| word.contains("gpu-layers") || word == "-ngl"),
            "{words:?}"
        );
        assert!(told.env.is_empty());
    }
}

#[test]
fn s10_29_minus_one_leaves_placement_to_llama_cpp() {
    // llama.cpp's own fitting, with no layer count and no hidden cards
    // (OVERNIGHT-DECISIONS.md 332).
    let told = options("gpu_layers = -1\n", HELP);
    let words = texts(&told.args);
    assert_eq!(words[..2], ["--fit", "on"]);
    assert!(
        !words.iter().any(|word| word.contains("gpu-layers")),
        "{words:?}"
    );
    assert!(told.env.is_empty());
}

#[test]
fn s11_25_flash_attention_false_gives_off_and_an_f16_value_format() {
    let words = args(
        "flash_attention = false\ncache_type_k = \"q8_0\"\ncache_type_v = \"q8_0\"\n",
        HELP,
    );
    assert!(has(&words, ["--flash-attn", "off"]), "{words:?}");
    assert!(!has(&words, ["--flash-attn", "on"]), "{words:?}");
    // The key format as written; a quantized value format as `f16`.
    assert!(has(&words, ["--cache-type-k", "q8_0"]), "{words:?}");
    assert!(has(&words, ["--cache-type-v", "f16"]), "{words:?}");
    // `true` is the same as leaving it out.
    for lines in ["", "flash_attention = true\n"] {
        let words = args(&format!("{lines}cache_type_v = \"q8_0\"\n"), HELP);
        assert!(has(&words, ["--flash-attn", "on"]), "{words:?}");
        assert!(has(&words, ["--cache-type-v", "q8_0"]), "{words:?}");
    }
    // A help that could not be read: `off`, as if the build had it
    // (S-11.13, OVERNIGHT-DECISIONS.md 338).
    let unread = of(&entry("flash_attention = false\n"), &Help::unread(), None);
    assert!(has(&texts(&unread.args), ["--flash-attn", "off"]));
}

#[test]
fn s11_25_flash_attention_false_on_a_bare_flag_build_is_left_out() {
    // Off is such a build's own default (OVERNIGHT-DECISIONS.md 331); the
    // value format is still given as `f16`.
    let words = args(
        "flash_attention = false\ncache_type_v = \"q4_0\"\n",
        BARE_HELP,
    );
    assert!(
        !words.iter().any(|word| word == "--flash-attn"),
        "{words:?}"
    );
    assert!(has(&words, ["--cache-type-v", "f16"]), "{words:?}");
    // Left out, such a build still gets the bare option (S-11.8).
    let words = args("cache_type_v = \"q4_0\"\n", BARE_HELP);
    assert!(words.contains(&"--flash-attn".to_owned()), "{words:?}");
    assert!(has(&words, ["--cache-type-v", "q4_0"]), "{words:?}");
}

#[test]
fn s11_25_n_predict_minus_one_is_not_passed() {
    let told = args("n_predict = 512\n", HELP);
    assert!(has(&told, ["--n-predict", "512"]), "{told:?}");
    for lines in ["n_predict = -1\n", ""] {
        let words = args(lines, HELP);
        assert!(!words.iter().any(|word| word == "--n-predict"), "{words:?}");
    }
}

#[test]
fn s11_25_the_two_memory_formats_each_on_its_own() {
    let both = args("cache_type_k = \"q8_0\"\ncache_type_v = \"q4_0\"\n", HELP);
    assert!(has(&both, ["--cache-type-k", "q8_0"]), "{both:?}");
    assert!(has(&both, ["--cache-type-v", "q4_0"]), "{both:?}");
    let key = args("cache_type_k = \"q4_0\"\n", HELP);
    assert!(has(&key, ["--cache-type-k", "q4_0"]), "{key:?}");
    assert!(!key.contains(&"--cache-type-v".to_owned()), "{key:?}");
    let value = args("cache_type_v = \"bf16\"\n", HELP);
    assert!(has(&value, ["--cache-type-v", "bf16"]), "{value:?}");
    assert!(!value.contains(&"--cache-type-k".to_owned()), "{value:?}");
    // Neither: the model server's own (`f16`).
    let neither = args("", HELP);
    assert!(
        !neither.iter().any(|word| word.starts_with("--cache-type")),
        "{neither:?}"
    );
}

#[test]
fn s11_3_s1_7_load_options_in_order_after_the_fixed_start() {
    let model = entry(
        "context = 8192\nparallel = 2\ngpu_layers = 99\nflash_attention = false\n\
         cache_type_k = \"q8_0\"\ncache_type_v = \"q4_0\"\nn_predict = 512\n",
    );
    let slots = Path::new("C:/home/.runvil/runtime/llama-slots");
    let help = Help::parse(&format!("{HELP}--metrics  metrics\n"));
    let options = of(&model, &help, Some(slots));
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
            "--parallel",
            "2",
            "--n-gpu-layers",
            "99",
            "--fit",
            "off",
            "--flash-attn",
            "off",
            "--cache-type-k",
            "q8_0",
            "--cache-type-v",
            "f16",
            "--n-predict",
            "512",
            "--metrics",
            "--no-context-shift",
            "--slot-save-path",
            "C:/home/.runvil/runtime/llama-slots",
        ]
    );
}

#[test]
fn s13_38_a_processor_replay_drops_hand_chosen_layers() {
    let options = options("gpu_layers = 7\nparallel = 2\n", HELP);
    let args = arguments("m", Path::new("m.gguf"), 9, &options.args);
    let replay = texts(&processor_options(true, args));
    assert!(!replay.contains(&"7".to_owned()), "{replay:?}");
    // Only the replay's own placement is left: one layer count, one `--fit`.
    assert_eq!(
        replay.iter().filter(|word| *word == "--fit").count(),
        1,
        "{replay:?}"
    );
    assert_eq!(
        replay[replay.len() - 6..],
        ["--gpu-layers", "0", "--fit", "off", "--device", "none"]
    );
    assert_eq!(
        replay
            .iter()
            .filter(|word| word.contains("gpu-layers"))
            .count(),
        1,
        "{replay:?}"
    );
    assert!(has(&replay, ["--parallel", "2"]), "{replay:?}");
}

#[test]
fn s11_3_s11_6_s11_13_fit_is_given_only_when_the_build_has_it() {
    // A build whose help does not list `--fit`: no `--fit` at all; layers
    // chosen by hand still give their count.
    let without = "-fa,   --flash-attn [on|off|auto]       set Flash Attention use\n";
    let auto = args("", without);
    assert!(!auto.iter().any(|word| word == "--fit"), "{auto:?}");
    let by_hand = args("gpu_layers = 5\n", without);
    assert_eq!(by_hand[..2], ["--n-gpu-layers", "5"], "{by_hand:?}");
    assert!(!by_hand.iter().any(|word| word == "--fit"), "{by_hand:?}");
    // A help that could not be read: as if the build had it, as for the
    // options of S-11.8 (S-11.13).
    let unread = of(&entry(""), &Help::unread(), None);
    assert_eq!(texts(&unread.args)[..2], ["--fit", "on"]);
    let unread = of(&entry("gpu_layers = 5\n"), &Help::unread(), None);
    assert_eq!(
        texts(&unread.args)[..4],
        ["--n-gpu-layers", "5", "--fit", "off"]
    );
}

#[test]
fn s11_19_s11_3_a_template_file_is_passed_as_written() {
    // Exactly as written (no folder joined; a leading `~` is the next
    // test's), after the longest reply and before the start-up defaults
    // (S-11.3, S-1.7).
    for path in [r"C:\templates\Chat Model.jinja", "rel/t.jinja"] {
        let help = Help::parse(&format!("{HELP}--metrics  metrics\n"));
        let model = entry(&format!("n_predict = 512\nchat_template_file = '{path}'\n"));
        let words = texts(&of(&model, &help, None).args);
        let at = words
            .iter()
            .position(|word| word == "--chat-template-file")
            .unwrap_or_else(|| panic!("{path}: {words:?}"));
        assert_eq!(words[at + 1], path);
        assert_eq!(words[at - 2..at], ["--n-predict", "512"], "{words:?}");
        assert_eq!(words[at + 2], "--metrics", "{words:?}");
    }
    // Blank, a `builtin:` name and left out pass nothing.
    for lines in [
        "chat_template_file = \"\"\n",
        "chat_template_file = \" \"\n",
        "chat_template_file = \"builtin:chatml\"\n",
        "",
    ] {
        let words = args(lines, HELP);
        assert!(
            !words.contains(&"--chat-template-file".to_owned()),
            "{lines:?}: {words:?}"
        );
    }
}

#[test]
fn s11_19_a_leading_tilde_is_the_home_folder() {
    // D-143: a leading `~` or `~/...` is the home folder, as S-2.18 reads
    // it; nothing else in the path changes.
    let home = Path::new(HOME);
    for (written, given) in [
        ("~/t.jinja", home.join("t.jinja")),
        (
            "~/Chat Templates/a b.jinja ",
            home.join("Chat Templates/a b.jinja "),
        ),
        (r"~\t\x.jinja", home.join(r"t\x.jinja")),
        ("~", home.to_path_buf()),
        // Not a leading `~` before a separator: as written.
        ("~other/t.jinja", "~other/t.jinja".into()),
        ("t/~/x.jinja", "t/~/x.jinja".into()),
        (" ~/t.jinja", " ~/t.jinja".into()),
    ] {
        let lines = format!("chat_template_file = '{written}'\n");
        let words = args(&lines, HELP);
        let at = words
            .iter()
            .position(|word| word == "--chat-template-file")
            .unwrap_or_else(|| panic!("{written}: {words:?}"));
        assert_eq!(words[at + 1], given.display().to_string(), "{written:?}");
    }
}

#[test]
fn s11_18_s11_19_a_chat_template_takes_the_place_of_chat_template_file() {
    let help = Help::parse(&format!("{HELP}--metrics  metrics\n"));
    let model = entry(
        "n_predict = 512\nchat_template = '''{{ messages }}'''\n\
         chat_template_file = \"C:/t/mine.jinja\"\n",
    );
    let options = of(&model, &help, None);
    let words = texts(&options.args);
    // The file is written when the model server starts; until then no
    // option, and never `chat_template_file`'s.
    assert!(
        !words
            .iter()
            .any(|word| word == "--chat-template-file" || word == "C:/t/mine.jinja"),
        "{words:?}"
    );
    let template = options.template.unwrap();
    assert_eq!(
        template.path,
        Path::new(TEMPLATES).join("override-m-62c66a7a.jinja")
    );
    assert_eq!(template.text, "{{ messages }}");
    // Its place: after the longest reply, before the start-up defaults.
    assert_eq!(words[template.at - 2..template.at], ["--n-predict", "512"]);
    assert_eq!(words[template.at], "--metrics", "{words:?}");
    // Blank is not set: `chat_template_file` is passed.
    let blank = of(
        &entry("chat_template = \"  \"\nchat_template_file = \"C:/t/mine.jinja\"\n"),
        &help,
        None,
    );
    assert_eq!(blank.template, None);
    assert!(texts(&blank.args).contains(&"C:/t/mine.jinja".to_owned()));
    // A template in `extra_args` wins: nothing of the Gateway's.
    for extra in [
        "--chat-template",
        "--chat-template-file",
        "--chat_template_file=x",
    ] {
        let lines = format!("chat_template = 'x'\nextra_args = [\"{extra}\", \"y\"]\n");
        assert_eq!(of(&entry(&lines), &help, None).template, None, "{extra}");
    }
}

#[test]
fn s11_18_the_template_file_is_named_from_the_model_name() {
    use crate::llama::server::path_for;
    let folder = Path::new(TEMPLATES);
    assert_eq!(
        path_for(folder, "m"),
        folder.join("override-m-62c66a7a.jinja")
    );
    // Letters, digits, `-` and `.` kept; every other character `_`;
    // the hash is of the name as it is.
    assert_eq!(
        path_for(folder, "org/M:Q4 \u{e9}-1.5"),
        folder.join("override-org_M_Q4__-1.5-15f8c643.jinja")
    );
}
