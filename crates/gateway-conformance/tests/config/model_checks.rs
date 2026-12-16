//! Part 26c, at start-up: a model's `extra_args` written by hand in
//! `gateway.toml` get only the check of file paths (S-11.16; S-11.15 step
//! 6), and `chat_template`'s own checks
//! (S-11.18), while a hand-written template that cannot be used never
//! stops start-up (S-11.21). Seen from outside: whether the Gateway starts,
//! and its log. Every path named is only text: nothing is made there and no
//! other computer is contacted.

use std::fmt::Write as _;
use std::fs;
use std::time::Duration;

use gateway_conformance::discovery::{
    LOCK_RELEASE_TIMEOUT, discovery_path, lock_file_within, log_path, run_dir, settings_path,
    start_live,
};
use gateway_conformance::{GatewayCommand, NO_HF, TestHome};

/// For a Gateway expected to stop by itself.
const EXIT_TIMEOUT: Duration = Duration::from_secs(30);

/// A home whose settings file has the `[[local_model]]` entries `models`
/// (name, more lines of the entry), each with a model file in the test's
/// folder that is never made.
fn home_with(test_name: &str, models: &[(&str, &str)]) -> TestHome {
    let home = TestHome::new(test_name).unwrap();
    write_models(&home, models);
    home
}

/// Writes the settings file of `home` with the entries `models` (as
/// [`home_with`]).
fn write_models(home: &TestHome, models: &[(&str, &str)]) {
    let mut text = format!(
        "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"model-checks-key\"\n\n[hf]\nbase_url = \"{NO_HF}\"\n"
    );
    for (name, lines) in models {
        let source = home.root().join(format!("{name}.gguf"));
        write!(
            text,
            "\n[[local_model]]\nname = \"{name}\"\nsource = '{}'\n{lines}",
            source.display()
        )
        .unwrap();
    }
    let path = settings_path(home);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// `path` as written in the settings file.
fn written(path: &std::path::Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Starts a Gateway in `home`, expecting start-up to stop with each of
/// `problems` in the log, then removes the home.
fn stops_with(home: TestHome, problems: &[String]) {
    let finished = GatewayCommand::new(&home).run(EXIT_TIMEOUT).unwrap();
    assert!(!finished.status.success(), "it started");
    let log = fs::read_to_string(log_path(&home)).unwrap_or_default();
    for problem in problems {
        assert!(log.contains(problem.as_str()), "{problem} not in:\n{log}");
    }
    assert!(!discovery_path(&home).exists());
    home.remove().unwrap();
}

#[test]
fn s11_16_s11_21_hand_written_options_and_template_are_the_owners() {
    // Options the Gateway manages, values attached and a template the
    // model server's engine cannot run: all written by hand, so the
    // Gateway starts.
    let home = home_with(
        "s11_16_s11_21_hand_written_options_and_template_are_the_owners",
        &[(
            "m",
            "extra_args = [\"--embeddings\", \"--port\", \"1\", \"--temp=1\"]\n\
             chat_template = \"{% include 'x' %}{% endif %}\"\n",
        )],
    );
    let (gateway, _found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    gateway.kill().unwrap();
    let lock = run_dir(&home).join("gateway.instance.lock");
    drop(
        lock_file_within(&lock, LOCK_RELEASE_TIMEOUT)
            .unwrap()
            .unwrap(),
    );
    home.remove().unwrap();
}

#[test]
fn s11_16_s2_19_a_private_folder_in_hand_written_options_stops_start_up() {
    let name = "s11_16_s2_19_a_private_folder_in_hand_written_options_stops_start_up";
    let home = TestHome::new(name).unwrap();
    // Named inside the test's own home only: no such folder is made.
    let private = written(&home.home().join(".unsloth").join("a.gguf"));
    write_models(
        &home,
        &[
            ("m", &format!("extra_args = [\"--lora\", '{private}']\n")),
            ("n", &format!("extra_args = ['--mmproj={private}']\n")),
        ],
    );
    let problem = |model: &str, option: &str| {
        format!(
            "local_model \"{model}\": llama-server flag '{option}' names a file inside another app's private folder, which the Gateway never reads or writes"
        )
    };
    stops_with(home, &[problem("m", "--lora"), problem("n", "--mmproj")]);
}

#[test]
#[cfg(windows)]
fn s11_16_s2_18_a_network_path_in_hand_written_options_stops_start_up() {
    // Only ever text: refused before any file call.
    let network = "//server/share/p.gguf";
    let home = home_with(
        "s11_16_s2_18_a_network_path_in_hand_written_options_stops_start_up",
        &[("m", &format!("extra_args = [\"-mm\", \"{network}\"]\n"))],
    );
    stops_with(
        home,
        &[format!(
            "local_model \"m\": llama-server flag '-mm' names a network or device path ('{network}'); only files on this computer's drives may be given (Windows would contact the computer it names)"
        )],
    );
}

#[test]
fn s11_18_a_template_over_the_limit_or_not_text_stops_start_up() {
    let over = "a".repeat(524_289);
    let home = home_with(
        "s11_18_a_template_over_the_limit_or_not_text_stops_start_up",
        &[
            ("big", &format!("chat_template = \"{over}\"\n")),
            ("number", "chat_template = 5\n"),
        ],
    );
    stops_with(
        home,
        &[
            "local_model \"big\": Chat template exceeds the 524288-byte limit.".to_owned(),
            "local_model \"number\": `chat_template` must be a string".to_owned(),
        ],
    );
}
