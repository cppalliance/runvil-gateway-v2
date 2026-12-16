use super::SettingsError;
use super::Speech;
use super::first_run_text;
use super::load_or_create;
use super::new_key;
use super::parse;
use super::unsaved_key;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
/// A folder for one test inside the temporary folder, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rgw-unit-settings-{test}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
            assert!(!self.0.exists());
        }
    }
}

fn problems(text: &str) -> String {
    parse(Path::new("s.toml"), text).unwrap_err().to_string()
}

#[test]
fn s2_15_new_keys_are_64_lower_case_hex_digits_and_differ() {
    let first = new_key().unwrap();
    let second = new_key().unwrap();
    for key in [&first, &second] {
        assert_eq!(key.len(), 64, "{key}");
        assert!(
            key.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{key}"
        );
    }
    assert_ne!(first, second);
}

#[test]
fn the_first_run_file_reads_back() {
    let key = "ab".repeat(32);
    let text = first_run_text(&key, Speech::Included);
    assert!(text.starts_with("config-version = 0\n"), "{text}");
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    assert_eq!(settings.bind.to_string(), "127.0.0.1:0");
    assert_eq!(settings.api_key.as_str(), key);
    assert!(text.contains("[[profile]]\nname = \"default\"\n"), "{text}");
}

#[test]
fn first_run_writes_the_file_and_later_runs_keep_it() {
    let scratch = Scratch::new("first-run");
    let path = scratch.0.join("gateway-v2").join("settings.toml");
    let (settings, created) = load_or_create(
        &path,
        &path.with_extension("toml.rv-tmp"),
        true,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    )
    .unwrap();
    assert!(created);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains(settings.api_key.as_str()));
    let (again, created) = load_or_create(
        &path,
        &path.with_extension("toml.rv-tmp"),
        true,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    )
    .unwrap();
    assert!(!created);
    assert_eq!(again, settings);
    assert_eq!(fs::read_to_string(&path).unwrap(), written);
}

#[test]
fn an_existing_file_is_used_and_never_replaced() {
    let scratch = Scratch::new("existing");
    let path = scratch.0.join("settings.toml");
    let text = "config-version = 0\n[server]\napi_key = \"mine\"\nbind = \"127.0.0.1:0\"\n";
    fs::write(&path, text).unwrap();
    let (settings, created) = load_or_create(
        &path,
        &path.with_extension("toml.rv-tmp"),
        true,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    )
    .unwrap();
    assert!(!created);
    assert_eq!(settings.api_key.as_str(), "mine");
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn bind_defaults_to_any_loopback_port() {
    let settings = parse(
        Path::new("s.toml"),
        "config-version = 0\n[server]\napi_key = \"k\"\n",
    )
    .unwrap();
    assert_eq!(settings.bind.to_string(), "127.0.0.1:0");
}

#[test]
fn every_problem_is_reported_with_the_file() {
    let text = problems("config-version = 0\n[server]\nbind = \"nowhere\"\napi_key = \"\"\n");
    assert!(
        text.starts_with("in config file s.toml: 2 problem(s): "),
        "{text}"
    );
    assert!(text.contains("server.bind"), "{text}");
    assert!(text.contains("server.api_key must not be empty"), "{text}");
    assert!(problems("config-version = 0\n[server]\napi_key = \"a\\nb\"\n").contains("line break"));
}

#[test]
fn toml_errors_name_the_line() {
    let error = parse(
        Path::new("s.toml"),
        "config-version = 0\n[server]\nbind = = 5\n",
    )
    .unwrap_err();
    assert!(matches!(error, SettingsError::Parse { .. }));
    let text = error.to_string();
    assert!(
        text.starts_with("in config file s.toml: line 3: "),
        "{text}"
    );
}

#[test]
fn the_key_never_shows_in_debug_output() {
    let settings = parse(
        Path::new("s.toml"),
        "config-version = 0\n[server]\napi_key = \"hidden-key\"\n",
    )
    .unwrap();
    assert!(!format!("{settings:?}").contains("hidden-key"));
}

#[test]
fn s3_15_settings_errors_never_quote_the_key() {
    for (text, key) in [
        (
            "config-version = 0\n[server]\napi_key = 918273645546372819\n",
            "918273645546372819",
        ),
        (
            "config-version = 0\n[server]\napi_key = 9182736455.4637\n",
            "9182736455.4637",
        ),
        (
            "config-version = 0\n[server]\n  api_key=[\"secret-in-a-list\"]\n",
            "secret-in-a-list",
        ),
        (
            "config-version = 0\n[server]\napi_key = true\nbind = 7\n",
            "true",
        ),
        (
            "config-version = 0\n[server]\n\"api_key\" = 918273645546372819\n",
            "918273645546372819",
        ),
    ] {
        let error = parse(Path::new("s.toml"), text).unwrap_err().to_string();
        assert!(!error.contains(key), "{key} is in {error:?}");
        assert!(error.starts_with("in config file s.toml: "), "{error}");
        assert!(!error.contains("missing"), "{error}");
    }
}

#[test]
fn a_leftover_half_written_first_run_file_does_not_break_the_first_run() {
    let scratch = Scratch::new("leftover-temp");
    let folder = scratch.0.join("gateway-v2");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("settings.toml");
    let temp = folder.join("settings.toml.4242.rv-tmp");
    fs::write(&temp, "config-version = 0\n[server]\napi_k").unwrap();
    let (settings, created) = load_or_create(
        &path,
        &temp,
        true,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    )
    .unwrap();
    assert!(created);
    assert_eq!(settings.api_key.as_str().len(), 64);
    assert!(!temp.exists(), "the new file was left behind");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
}

#[test]
fn the_first_run_file_never_replaces_one_that_appears_meanwhile() {
    let scratch = Scratch::new("appears");
    let path = scratch.0.join("settings.toml");
    let temp = scratch.0.join("settings.toml.1.rv-tmp");
    fs::write(
        &path,
        "config-version = 0\n[server]\napi_key = \"theirs\"\n",
    )
    .unwrap();
    assert!(!super::first_run::create_first_run(&path, &temp, &|| Speech::Included).unwrap());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "config-version = 0\n[server]\napi_key = \"theirs\"\n"
    );
    assert!(!temp.exists());
}

#[test]
fn the_llama_server_path_is_read_and_an_empty_one_is_left_out() {
    let key = "api_key = \"k\"\n";
    let read = |local: &str| {
        parse(
            Path::new("s.toml"),
            &format!("config-version = 0\n[server]\n{key}{local}"),
        )
        .unwrap()
        .llama_server_path
    };
    assert_eq!(read(""), None);
    assert_eq!(read("[local]\nllama_server_path = \" \"\n"), None);
    assert_eq!(
        read(
            r"[local]
llama_server_path = 'C:\llama\llama-server.exe'
"
        ),
        Some(PathBuf::from(r"C:\llama\llama-server.exe"))
    );
}

#[cfg(windows)]
#[test]
fn a_network_or_device_llama_server_path_is_a_problem() {
    for path in [
        r"\\server\share\llama-server.exe",
        "//server/x",
        r" \/x",
        r"\??\C:\x",
    ] {
        let text = format!(
            "config-version = 0\n[server]\napi_key = \"k\"\n[local]\nllama_server_path = '{path}'\n"
        );
        let message = problems(&text);
        assert!(
            message.contains("local.llama_server_path (")
                && message.contains(
                    "is a network or device path; only files and folders on this computer's drives may be named (Windows would contact the computer it names)"
                ),
            "{path}: {message}"
        );
    }
    assert!(!gateway_platform::PathPolicy::is_network_path(
        r"C:\llama\llama-server.exe"
    ));
    assert!(!gateway_platform::PathPolicy::is_network_path(r"\llama\x"));
}

#[test]
fn the_first_run_profile_loads_the_mvp_model() {
    let settings = parse(
        Path::new("s.toml"),
        &first_run_text(&"ab".repeat(32), Speech::Included),
    )
    .unwrap();
    assert_eq!(
        settings.start_up_models(Some("default")),
        ["Qwen/Qwen3-4B-GGUF:Q4_K_M"]
    );
    assert_eq!(settings.local_models.len(), 1);
    let model = &settings.local_models[0];
    assert_eq!(model.name, "Qwen/Qwen3-4B-GGUF:Q4_K_M");
    assert_eq!(model.source, "Qwen/Qwen3-4B-GGUF:Q4_K_M");
    assert_eq!(model.context, Some(32_768));
    assert_eq!(model.key_format(), Some("q8_0"));
    assert_eq!(model.value_format(), Some("q8_0"));
    assert_eq!(settings.hf_base_url, "https://huggingface.co");
    assert_eq!(settings.hf_token, None);
}

#[test]
fn s2_25_hf_settings_are_read_with_the_trailing_slash_removed() {
    let text = "config-version = 0\n[server]\napi_key = \"k\"\n[hf]\nbase_url = \"http://127.0.0.1:9/mirror/\"\ntoken = \"hf_x\"\n\
                [[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\n\
                [[profile]]\nname = \"other\"\nmodels = [\"m\"]\n";
    let settings = parse(Path::new("s.toml"), text).unwrap();
    assert_eq!(settings.hf_base_url, "http://127.0.0.1:9/mirror");
    assert_eq!(settings.hf_token.as_deref(), Some("hf_x"));
    // Only the profile chosen at start loads its models (S-1.2).
    assert!(settings.start_up_models(Some("default")).is_empty());
    assert!(settings.start_up_models(None).is_empty());
    assert_eq!(settings.start_up_models(Some("other")), ["m"]);
}

#[test]
fn s3_15_a_broken_hf_token_is_never_quoted() {
    let message =
        problems("config-version = 0\n[server]\napi_key = \"k\"\n[hf]\ntoken = hf_secret_value\n");
    assert!(!message.contains("hf_secret_value"), "{message}");
}

const MINIMAL: &str = "config-version = 0\n[server]\napi_key = \"k\"\n";

#[test]
fn s1_11_the_load_limits_default_and_must_be_at_least_one() {
    let settings = parse(Path::new("s.toml"), MINIMAL).unwrap();
    assert_eq!(settings.load_stall_seconds, 600);
    assert_eq!(settings.load_max_seconds, 3600);
    let text = format!("{MINIMAL}[timeouts]\nload_stall_seconds = 2\nload_max_seconds = 9\n");
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    assert_eq!(settings.load_stall_seconds, 2);
    assert_eq!(settings.load_max_seconds, 9);
    let text = format!("{MINIMAL}[timeouts]\nload_stall_seconds = 0\nload_max_seconds = -3\n");
    let found = problems(&text);
    assert!(
        found.contains("timeouts.load_stall_seconds must be at least 1"),
        "{found}"
    );
    assert!(
        found.contains("timeouts.load_max_seconds must be at least 1"),
        "{found}"
    );
}

#[test]
fn s8_1_the_keepalive_interval_defaults_to_5_and_must_be_at_least_one() {
    let settings = parse(Path::new("s.toml"), MINIMAL).unwrap();
    assert_eq!(settings.keepalive_seconds, 5);
    let text = format!("{MINIMAL}[timeouts]\nkeepalive_seconds = 2\n");
    assert_eq!(
        parse(Path::new("s.toml"), &text).unwrap().keepalive_seconds,
        2
    );
    let found = problems(&format!("{MINIMAL}[timeouts]\nkeepalive_seconds = 0\n"));
    assert!(
        found.contains("timeouts.keepalive_seconds must be at least 1"),
        "{found}"
    );
}

#[test]
fn s8_5_the_first_word_limit_defaults_to_20_minutes_and_takes_0_for_no_limit() {
    let settings = parse(Path::new("s.toml"), MINIMAL).unwrap();
    assert_eq!(settings.first_token_seconds, 1200);
    for value in [0, 3] {
        let text = format!("{MINIMAL}[timeouts]\nfirst_token_seconds = {value}\n");
        assert_eq!(
            parse(Path::new("s.toml"), &text)
                .unwrap()
                .first_token_seconds,
            value
        );
    }
    let found = problems(&format!("{MINIMAL}[timeouts]\nfirst_token_seconds = -1\n"));
    assert!(
        found.contains("timeouts.first_token_seconds: a whole number, 0 or more"),
        "{found}"
    );
}

#[test]
fn s8_6_the_stall_limit_defaults_to_2_minutes_and_must_be_at_least_one() {
    let settings = parse(Path::new("s.toml"), MINIMAL).unwrap();
    assert_eq!(settings.stream_stall_seconds, 120);
    let text = format!("{MINIMAL}[timeouts]\nstream_stall_seconds = 7\n");
    assert_eq!(
        parse(Path::new("s.toml"), &text)
            .unwrap()
            .stream_stall_seconds,
        7
    );
    let found = problems(&format!("{MINIMAL}[timeouts]\nstream_stall_seconds = 0\n"));
    assert!(
        found.contains("timeouts.stream_stall_seconds must be at least 1"),
        "{found}"
    );
}

#[test]
fn s6_21_a_models_thinking_must_be_never_always_or_switchable() {
    let entry = |thinking: &str| {
        format!("{MINIMAL}[[local_model]]\nname = \"m\"\nsource = \"C:/m.gguf\"\n{thinking}")
    };
    for value in ["never", "always", "switchable"] {
        let settings = parse(
            Path::new("s.toml"),
            &entry(&format!("thinking = \"{value}\"\n")),
        )
        .unwrap();
        assert_eq!(settings.local_models[0].thinking.as_deref(), Some(value));
    }
    let settings = parse(Path::new("s.toml"), &entry("")).unwrap();
    assert_eq!(settings.local_models[0].thinking, None);
    let found = problems(&entry("thinking = \"sometimes\"\n"));
    assert!(
        found.contains("local_model \"m\".thinking: one of never, always, switchable"),
        "{found}"
    );
}

#[test]
fn s11_2_s11_8_memory_formats_are_read_and_text_is_required() {
    let entry = |lines: &str| {
        format!("{MINIMAL}[[local_model]]\nname = \"m\"\nsource = \"C:/m.gguf\"\n{lines}")
    };
    let read = |lines: &str| {
        let settings = parse(Path::new("s.toml"), &entry(lines)).unwrap();
        let model = &settings.local_models[0];
        (model.key_format(), model.value_format())
    };
    assert_eq!(read(""), (None, None));
    for format in super::model::MEMORY_FORMATS {
        let upper = format.to_ascii_uppercase();
        assert_eq!(
            read(&format!(
                "cache_type_k = \" {upper} \"\ncache_type_v = \"{format}\"\n"
            )),
            (Some(format), Some(format))
        );
    }
    // Text that is no format is accepted but not passed (S-11.2).
    assert_eq!(
        read("cache_type_k = \"q3_k\"\ncache_type_v = \"\"\n"),
        (None, None)
    );
    let found = problems(&entry("cache_type_k = 8\ncache_type_v = [\"q8_0\"]\n"));
    assert!(found.contains("2 problem(s)"), "{found}");
    for key in ["cache_type_k", "cache_type_v"] {
        assert!(
            found.contains(&format!("local_model \"m\": `{key}` must be a string")),
            "{found}"
        );
    }
}

#[test]
#[cfg(windows)]
fn s2_18_a_settings_file_on_a_letter_with_no_device_is_never_touched() {
    use gateway_platform::test_support::FakeDrives;
    let fake = FakeDrives::here();
    let path = PathBuf::from(format!(
        r"{}:\gateway-v2\gateway.toml",
        fake.no_device_letter()
    ));
    let _stand_in = fake.install();
    let refused = load_or_create(
        &path,
        &path.with_extension("toml.rv-tmp"),
        true,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    );
    // Answered from the table: not created, not read.
    match refused {
        Err(SettingsError::Read { path: read, source }) => {
            assert_eq!(read, path);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("{:?}", other.map(|(_, created)| created)),
    }
}
