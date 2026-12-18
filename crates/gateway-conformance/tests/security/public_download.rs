//! Downloading `cloudflared` the first time the public address is turned
//! on, from outside (S-3.21, milestone 18.6): from the fake GitHub only,
//! standing in for Cloudflare's official releases, whose file is the
//! stand-in `fake-cloudflared`, checked against the checksum the release
//! notes publish. A failure is 500 `apply_reload_failed` and leaves
//! nothing written: no settings, no program.

// Windows and Linux only: macOS's `cloudflared` release is a `.tgz` archive
// the download does not pick or unpack yet (S-3.21's `not-yet-built.txt`).

#[cfg(any(windows, target_os = "linux"))]
use std::fs;

#[cfg(any(windows, target_os = "linux"))]
use gateway_conformance::discovery::{Discovery, settings_path, start_live};
#[cfg(any(windows, target_os = "linux"))]
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe};
#[cfg(any(windows, target_os = "linux"))]
use gateway_fakes::FakeServer;
#[cfg(any(windows, target_os = "linux"))]
use gateway_fakes::cloudflared::{self, DEFAULT_ADDRESS, TunnelConfig};
#[cfg(any(windows, target_os = "linux"))]
use gateway_fakes::github::{self, Asset, GithubConfig, Release};
#[cfg(any(windows, target_os = "linux"))]
use gateway_fakes::sha256_hex;
#[cfg(any(windows, target_os = "linux"))]
use serde_json::Value;

#[cfg(any(windows, target_os = "linux"))]
use super::public_address::{apply, entry, folder, gone, page, stage};
#[cfg(any(windows, target_os = "linux"))]
use super::tests::finish;

/// Cloudflare's repository.
#[cfg(any(windows, target_os = "linux"))]
const REPO: &str = "cloudflare/cloudflared";

/// The release file for this computer.
#[cfg(any(windows, target_os = "linux"))]
fn file_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64" | "aarch64") => "cloudflared-windows-amd64.exe",
        ("windows", "x86") => "cloudflared-windows-386.exe",
        ("linux", "x86_64") => "cloudflared-linux-amd64",
        ("linux", "aarch64") => "cloudflared-linux-arm64",
        (os, arch) => panic!("no cloudflared release file for {os} {arch}"),
    }
}

/// The program's file name in the Gateway's `cloudflared` folder.
#[cfg(any(windows, target_os = "linux"))]
fn program_name() -> String {
    format!("cloudflared{}", std::env::consts::EXE_SUFFIX)
}

/// The record's file name beside the program.
#[cfg(any(windows, target_os = "linux"))]
fn record_name() -> String {
    format!("{}.sha256", program_name())
}

/// A Gateway finding GitHub at a fake whose latest `cloudflared` release
/// holds the stand-in, its notes publishing `sum` for it (`None`: its
/// own checksum).
#[cfg(any(windows, target_os = "linux"))]
fn start_with(test: &str, sum: Option<&str>) -> (TestHome, RunningGateway, Discovery, FakeServer) {
    let home = TestHome::new(test).unwrap();
    let root = home.root().join("github");
    fs::create_dir_all(&root).unwrap();
    let file = file_name();
    let bytes = fs::read(fake_exe("fake-cloudflared").unwrap()).unwrap();
    fs::write(root.join(file), &bytes).unwrap();
    let sum = sum.map_or_else(|| sha256_hex(&bytes), str::to_owned);
    github::write_config(
        &root,
        &GithubConfig {
            repo: Some(REPO.to_owned()),
            releases: vec![Release {
                tag_name: "2026.11.2".to_owned(),
                prerelease: false,
                body: format!("SHA256 Checksums:\n```\n{file}: {sum}\n```\n"),
                assets: vec![Asset::new(file, file)],
                ..Release::default()
            }],
            ..GithubConfig::default()
        },
    )
    .unwrap();
    let server = FakeServer::start(&fake_exe("fake-github").unwrap(), &root).unwrap();
    let command = GatewayCommand::new(&home).env("RUNVIL_GITHUB_API_URL", server.url());
    let (gateway, found) = start_live(&home, command).unwrap();
    (home, gateway, found, server)
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn s3_21_the_first_turn_on_downloads_cloudflared_checked() {
    let (home, gateway, found, server) = start_with("s3_21_first_turn_on_downloads", None);
    let program_name = program_name();
    // Nothing is downloaded before it is turned on.
    assert!(!folder(&home).join(file_name()).exists());
    assert!(!folder(&home).join(&program_name).exists());
    let staged = stage(&found, &page(&found), true, "");
    assert_eq!(staged.status, 200, "{}", staged.text());
    assert!(!folder(&home).join(&program_name).exists());
    let applied = apply(&found, &page(&found));
    assert_eq!(applied.status, 200, "{}", applied.text());
    let now = entry(&found);
    assert_eq!(now["state"], "running", "{now}");
    assert_eq!(now["address"], DEFAULT_ADDRESS);
    let program = folder(&home).join(&program_name);
    assert_eq!(
        fs::read(&program).unwrap(),
        fs::read(fake_exe("fake-cloudflared").unwrap()).unwrap()
    );
    assert!(!folder(&home).join("download").exists());
    let runs = cloudflared::runs(&program).unwrap();
    assert_eq!(runs.len(), 1);
    // Turned off and on again: no second download.
    let downloads = || {
        gateway_fakes::record::requests(&home.root().join("github"))
            .unwrap()
            .iter()
            .filter(|request| request.path().ends_with(file_name()))
            .count()
    };
    assert_eq!(downloads(), 1);
    assert_eq!(stage(&found, &[found.bearer()], false, "").status, 200);
    assert_eq!(apply(&found, &[found.bearer()]).status, 200);
    assert!(gone(&runs[0]));
    assert_eq!(stage(&found, &page(&found), true, "").status, 200);
    assert_eq!(apply(&found, &page(&found)).status, 200);
    assert_eq!(downloads(), 1);
    drop(server);
    finish(home, gateway);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn s3_21_s2_9_a_download_that_fails_its_check_writes_nothing() {
    let wrong = "0".repeat(64);
    let (home, gateway, found, server) = start_with("s3_21_download_fails_check", Some(&wrong));
    let before = fs::read_to_string(settings_path(&home)).unwrap();
    assert_eq!(stage(&found, &page(&found), true, "").status, 200);
    let applied = apply(&found, &page(&found));
    assert_eq!(applied.status, 500, "{}", applied.text());
    let error = &applied.json().unwrap()["error"];
    assert_eq!(error["code"], "apply_reload_failed");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.starts_with("the public address could not start: ")
            && message.contains("checksum mismatch"),
        "{message}"
    );
    assert_eq!(fs::read_to_string(settings_path(&home)).unwrap(), before);
    assert!(!folder(&home).join(program_name()).exists());
    assert!(!folder(&home).join("download").exists());
    let now = entry(&found);
    assert_eq!(now["state"], "off");
    assert_eq!(now["error"], Value::Null);
    drop(server);
    finish(home, gateway);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn s3_21_a_kept_program_that_does_not_match_its_record_is_downloaded_again() {
    let (home, gateway, found, server) = start_with("s3_21_kept_program_mismatch", None);
    // A program kept from before, whose record does not match it.
    let exe = fake_exe("fake-cloudflared").unwrap();
    let kept = cloudflared::install(&exe, &folder(&home), &TunnelConfig::default()).unwrap();
    cloudflared::write_record(&kept, &"0".repeat(64)).unwrap();
    assert_eq!(stage(&found, &page(&found), true, "").status, 200);
    let applied = apply(&found, &page(&found));
    assert_eq!(applied.status, 200, "{}", applied.text());
    assert_eq!(entry(&found)["state"], "running");
    let downloads = gateway_fakes::record::requests(&home.root().join("github"))
        .unwrap()
        .iter()
        .filter(|request| request.path().ends_with(file_name()))
        .count();
    assert_eq!(downloads, 1);
    let record = fs::read_to_string(folder(&home).join(record_name())).unwrap();
    assert_eq!(record.trim(), sha256_hex(&fs::read(&exe).unwrap()));
    drop(server);
    finish(home, gateway);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn s3_21_a_kept_program_without_its_record_is_never_run() {
    let (home, gateway, found, tool) =
        super::public_address::start_with("s3_21_kept_program_no_record", &TunnelConfig::default());
    fs::remove_file(folder(&home).join(record_name())).unwrap();
    assert_eq!(stage(&found, &page(&found), true, "").status, 200);
    // Removed, and downloaded again: the tests' GitHub answers nothing.
    let applied = apply(&found, &page(&found));
    assert_eq!(applied.status, 500, "{}", applied.text());
    assert_eq!(
        applied.json().unwrap()["error"]["code"],
        "apply_reload_failed"
    );
    assert!(!tool.exists());
    assert!(cloudflared::runs(&tool).unwrap().is_empty());
    finish(home, gateway);
}
