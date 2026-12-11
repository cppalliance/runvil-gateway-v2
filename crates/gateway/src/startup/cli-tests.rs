//! The command line's tests (C-3.6, S-1.5, S-1.6, S-1.27), split from
//! `cli.rs` to keep it under 500 lines.

use super::Asked;
use super::Install;
use super::Launch;
use super::read;
use std::ffi::OsString;
use std::process::ExitCode;
fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

#[test]
fn no_arguments_serve() {
    assert_eq!(
        read(args(&["runvil-gateway.exe"])),
        Asked::Serve(Launch::default())
    );
}

#[test]
fn print_url_browser_and_login_are_read() {
    assert_eq!(
        read(args(&["x", "--print-url"])),
        Asked::Serve(Launch {
            print_url: true,
            ..Launch::default()
        })
    );
    assert_eq!(
        read(args(&["x", "--browser", "--login"])),
        Asked::Serve(Launch {
            browser: true,
            login: true,
            ..Launch::default()
        })
    );
}

#[test]
fn version_and_help_exit_with_success() {
    assert_eq!(
        read(args(&["x", "--version"])),
        Asked::Exit(ExitCode::SUCCESS)
    );
    assert_eq!(read(args(&["x", "--help"])), Asked::Exit(ExitCode::SUCCESS));
}

#[test]
fn c12_1_config_names_the_settings_file() {
    let parsed = super::parse(args(&["x", "--config", "my.toml", "--browser"]));
    assert_eq!(parsed.config(), Some(std::path::PathBuf::from("my.toml")));
    assert_eq!(
        parsed.answer(),
        Asked::Serve(Launch {
            browser: true,
            ..Launch::default()
        })
    );
    assert_eq!(super::parse(args(&["x"])).config(), None);
    assert_eq!(
        read(args(&["x", "--config"])),
        Asked::Exit(ExitCode::from(2))
    );
}

#[test]
fn c12_2_s1_2_profile_names_the_profile_for_this_run() {
    let parsed = super::parse(args(&["x", "--profile", "work"]));
    assert_eq!(parsed.profile().as_deref(), Some("work"));
    assert_eq!(parsed.answer(), Asked::Serve(Launch::default()));
    assert_eq!(super::parse(args(&["x"])).profile(), None);
    assert_eq!(
        read(args(&["x", "--profile"])),
        Asked::Exit(ExitCode::from(2))
    );
}

#[test]
fn c3_6_no_tray_is_read() {
    assert_eq!(
        read(args(&["x", "--no-tray", "--login"])),
        Asked::Serve(Launch {
            no_tray: true,
            login: true,
            ..Launch::default()
        })
    );
}

#[test]
fn s1_27_diagnostics_is_a_subcommand_taking_config_before_or_after() {
    for list in [
        &["x", "diagnostics"][..],
        &["x", "diagnostics", "--config", "my.toml"],
        &["x", "--config", "my.toml", "diagnostics"],
    ] {
        let parsed = super::parse(args(list));
        let config = parsed.config();
        assert_eq!(parsed.answer(), Asked::Diagnostics, "{list:?}");
        if list.len() > 2 {
            assert_eq!(config, Some(std::path::PathBuf::from("my.toml")));
        }
    }
    assert_eq!(
        read(args(&["x", "diagnostics", "--nope"])),
        Asked::Exit(ExitCode::from(2))
    );
}

/// C-3.6 lists no `help` subcommand, so it is an unknown argument and
/// `--help` does not offer it.
#[test]
fn c3_6_there_is_no_help_subcommand() {
    assert_eq!(read(args(&["x", "help"])), Asked::Exit(ExitCode::from(2)));
    assert_eq!(
        read(args(&["x", "help", "diagnostics"])),
        Asked::Exit(ExitCode::from(2))
    );
    let usage = super::command().render_help().to_string();
    assert!(
        !usage
            .lines()
            .any(|line| line.trim_start().starts_with("help")),
        "{usage}"
    );
}

#[test]
fn s1_6_install_options_are_read() {
    assert_eq!(
        read(args(&["x", "--install-llama-cpp"])),
        Asked::InstallLlama(Install::default())
    );
    assert_eq!(
        read(args(&[
            "x",
            "--install-llama-cpp",
            "--backend",
            "cuda",
            "--llama-tag",
            "b12503",
            "--confirm-large",
        ])),
        Asked::InstallLlama(Install {
            backend: Some("cuda".to_owned()),
            tag: Some("b12503".to_owned()),
            confirm_large: true,
        })
    );
    // `auto` is accepted (OVERNIGHT-DECISIONS.md 170).
    assert_eq!(
        read(args(&["x", "--install-llama-cpp", "--backend", "auto"])),
        Asked::InstallLlama(Install {
            backend: Some("auto".to_owned()),
            ..Install::default()
        })
    );
}

#[test]
fn s1_6_missing_value_unknown_backend_or_no_install_is_a_usage_error() {
    for list in [
        &["x", "--install-llama-cpp", "--backend"][..],
        &["x", "--install-llama-cpp", "--llama-tag"],
        &["x", "--install-llama-cpp", "--backend", "sycl"],
        &["x", "--install-llama-cpp", "--backend", "CPU"],
        &["x", "--backend", "cpu"],
        &["x", "--llama-tag", "b1"],
        &["x", "--confirm-large"],
    ] {
        assert_eq!(read(args(list)), Asked::Exit(ExitCode::from(2)), "{list:?}");
    }
}

#[test]
fn unknown_arguments_are_a_usage_error() {
    assert_eq!(read(args(&["x", "--nope"])), Asked::Exit(ExitCode::from(2)));
    assert_eq!(
        read(args(&["x", "--browser=yes"])),
        Asked::Exit(ExitCode::from(2))
    );
}

#[test]
fn s1_5_scan_dir_is_repeatable_and_split_on_the_path_separator() {
    let joined = if cfg!(windows) { "A;;B" } else { "A::B" };
    let parsed = super::parse(args(&["x", "--scan-dir", joined, "--scan-dir", "C"]));
    assert_eq!(parsed.scan_dirs(), ["A", "B", "C"]);
    assert_eq!(parsed.answer(), Asked::Serve(Launch::default()));
    assert!(super::parse(args(&["x"])).scan_dirs().is_empty());
}

#[test]
fn s1_5_scan_dir_without_a_value_is_a_usage_error() {
    assert_eq!(
        read(args(&["x", "--scan-dir"])),
        Asked::Exit(ExitCode::from(2))
    );
    assert_eq!(
        read(args(&["x", "--scan-dir", "--print-url"])),
        Asked::Exit(ExitCode::from(2))
    );
}

#[test]
fn s1_5_only_a_missing_scan_dir_value_gets_its_own_words() {
    use clap::Parser as _;
    let error = |list: &[&str]| super::Cli::try_parse_from(args(list)).unwrap_err();
    assert!(super::is_scan_dir_without_value(&error(&[
        "x",
        "--scan-dir"
    ])));
    assert!(!super::is_scan_dir_without_value(&error(&[
        "x", "--config"
    ])));
    assert!(!super::is_scan_dir_without_value(&error(&["x", "--nope"])));
}
