//! An old `[[local_model]]` entry's `chat_template_file` (C-12.3, S-11.19):
//! passed to the model server as written (a leading `~` read as the home
//! folder, D-143), a `builtin:` name only noted in
//! the log (S-2.5), and a path on another computer or in another app's
//! private folder refused from its text before any file call (S-2.18,
//! S-2.19), so no other computer is ever contacted.

use std::fs;
use std::time::Duration;

use gateway_conformance::discovery::{discovery_path, log_path, settings_path};
use gateway_conformance::{GatewayCommand, TestHome};
use gateway_fakes::llama::Control;

use super::tests::{Setup, finish, launch, runs, setup, toml_path, wait_for_list};

/// For a Gateway expected to stop by itself.
const EXIT_TIMEOUT: Duration = Duration::from_secs(30);

/// Stands for the template file's path in an entry until the test's folder
/// is known.
const PLACEHOLDER: &str = "TEMPLATE-PATH";

/// A setup whose entries `models` may write [`PLACEHOLDER`] for a path,
/// and that path, made by `path` from the test's home.
fn setup_with_path(
    test_name: &str,
    models: &[(&str, &str)],
    path: impl Fn(&TestHome) -> String,
) -> (Setup, String) {
    let setup = setup(test_name, &Control::default(), models, "");
    let written = path(&setup.home);
    let settings = settings_path(&setup.home);
    let text = fs::read_to_string(&settings).unwrap();
    fs::write(&settings, text.replace(PLACEHOLDER, &written)).unwrap();
    (setup, written)
}

/// The template file of the end-to-end test, in the test's folder: its
/// path holds a space, a `%` and a part starting with `-`.
fn template_in(home: &TestHome) -> std::path::PathBuf {
    home.root()
        .join("templates")
        .join("Chat 100% -x")
        .join("-y")
        .join("chat.jinja")
}

#[test]
fn c12_3_s11_19_an_old_template_file_reaches_the_model_server() {
    let entry = format!("chat_template_file = \"{PLACEHOLDER}\"\n");
    let (setup, written) = setup_with_path(
        "old_template_file",
        &[
            ("file", &entry),
            ("bundled", "chat_template_file = \"builtin:chatml\"\n"),
            ("blank", "chat_template_file = \"\"\n"),
        ],
        |home| toml_path(&template_in(home)),
    );
    let template = template_in(&setup.home);
    let text = "{{ messages }}";
    fs::create_dir_all(template.parent().unwrap()).unwrap();
    fs::write(&template, text).unwrap();
    let before = fs::metadata(&template).unwrap().modified().unwrap();
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["file", "bundled", "blank"]);
    let runs = runs(&setup);
    // Exactly as written, after the load's other options (S-11.3).
    assert_eq!(
        runs[0].args.chat_template_file.as_deref(),
        Some(written.as_str())
    );
    let argv = &runs[0].args.argv;
    let at = argv
        .iter()
        .position(|arg| arg == "--chat-template-file")
        .unwrap();
    assert_eq!(argv[at - 2..at], ["--flash-attn", "on"], "{argv:?}");
    // One argument, spaces, `%` and a part starting with `-` included.
    assert_eq!(argv[at + 1], written, "{argv:?}");
    // A `builtin:` name and a blank value pass nothing.
    for run in &runs[1..] {
        assert_eq!(run.args.chat_template_file, None);
        assert!(
            !run.args
                .argv
                .iter()
                .any(|arg| arg == "--chat-template-file")
        );
    }
    // The Gateway never writes the template file.
    assert_eq!(fs::read_to_string(&template).unwrap(), text);
    assert_eq!(fs::metadata(&template).unwrap().modified().unwrap(), before);
    // S-2.5's line, once, for the `builtin:` name only.
    let log = fs::read_to_string(log_path(&setup.home)).unwrap();
    let line =
        "local_model \"bundled\".chat_template_file is accepted but has no effect in this Gateway";
    assert_eq!(log.matches(line).count(), 1, "{log}");
    assert!(
        !log.contains("local_model \"blank\".chat_template_file"),
        "{log}"
    );
    finish(setup, gateway);
}

#[test]
fn s11_19_c12_3_a_leading_tilde_is_the_home_folder() {
    // D-143: `~/...` is read as the home folder, as the Gateway's other
    // folder and file settings are; nothing else in the path changes.
    let setup = setup(
        "tilde_template_file",
        &Control::default(),
        &[(
            "m",
            "chat_template_file = \"~/templates/Chat 1.jinja\"
",
        )],
        "",
    );
    let template = setup.home.home().join("templates").join("Chat 1.jinja");
    fs::create_dir_all(template.parent().unwrap()).unwrap();
    fs::write(&template, "{{ messages }}").unwrap();
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["m"]);
    let runs = runs(&setup);
    let given = runs[0].args.chat_template_file.clone().unwrap();
    assert_eq!(std::path::Path::new(&given), template, "{given}");
    finish(setup, gateway);
}

/// Starts a Gateway whose entry `m` names, as its template file, the path
/// `path` makes from the test's home, and expects start-up to stop with
/// the problem `problem` makes from that path in the log, no model server
/// started.
fn stops_start_up(
    test_name: &str,
    path: impl Fn(&TestHome) -> String,
    problem: impl Fn(&str) -> String,
) {
    let entry = format!("chat_template_file = \"{PLACEHOLDER}\"\n");
    let (setup, written) = setup_with_path(test_name, &[("m", &entry)], path);
    let finished = GatewayCommand::new(&setup.home)
        .env("RUNVIL_LLAMA_SERVER", &setup.program)
        .run(EXIT_TIMEOUT)
        .unwrap();
    assert!(!finished.status.success(), "it started");
    let log = fs::read_to_string(log_path(&setup.home)).unwrap_or_default();
    let problem = problem(&written);
    assert!(log.contains(&problem), "{problem} not in:\n{log}");
    assert!(!discovery_path(&setup.home).exists());
    assert!(runs(&setup).is_empty());
    setup.home.remove().unwrap();
}

#[cfg(windows)]
#[test]
fn s11_19_s2_18_a_network_template_file_stops_start_up() {
    // Only ever text: refused before any file call, as the scan folder
    // test does, so no computer named `server` is contacted.
    stops_start_up(
        "network_template_file",
        |_| "//server/share/t.jinja".to_owned(),
        |path| {
            format!(
                "model \"m\": chat_template_file ({path}) is a network or device path; only files and folders on this computer's drives may be named (Windows would contact the computer it names)"
            )
        },
    );
}

#[test]
fn s11_19_s2_19_a_template_file_in_a_private_folder_stops_start_up() {
    // Named inside the test's own home only: no such folder is made.
    stops_start_up(
        "private_template_file",
        |home| toml_path(&home.home().join(".unsloth").join("t.jinja")),
        |path| {
            format!(
                "model \"m\": chat_template_file ({path}) is inside another app's private folder, which the Gateway never reads or writes."
            )
        },
    );
}
