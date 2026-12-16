//! The install command, `runvil-gateway --install-llama-cpp` (S-1.6,
//! S-13.16), checked from outside: the built Gateway run to its end in a
//! test home, the fake GitHub serving the fake llama-server as Vulkan and
//! processor builds, and what it prints, installs and records. It prints
//! on standard output only and never serves or writes `gateway.log`.
//! The remembered choice is S-13.19
//! and S-13.20; the large-download confirmation S-13.10.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use gateway_conformance::discovery::{discovery_path, log_path, settings_path};
use gateway_conformance::{Finished, GatewayCommand, NO_HF, TestHome, test_settings_text};
use gateway_fakes::github::{Asset, GithubConfig, Release};
use gateway_fakes::{FakeServer, llama};
use serde_json::{Value, json};

use super::tests::{
    DOWNLOADS, LIST_PATH, SERVED, TAG, asset_name, chosen_for, configure, downloads, installed_in,
    own, requests_for, with_github,
};

/// How long one install command may take.
pub(super) const RUN: Duration = Duration::from_secs(90);

/// Runs `runvil-gateway --install-llama-cpp` with `args` in `home`,
/// finding GitHub at `server` (else nowhere).
pub(super) fn install(home: &TestHome, server: Option<&FakeServer>, args: &[&str]) -> Finished {
    let mut command = GatewayCommand::new(home).arg("--install-llama-cpp");
    if let Some(server) = server {
        command = command.env("RUNVIL_GITHUB_API_URL", server.url());
    }
    for arg in args {
        command = command.arg(arg);
    }
    command.run(RUN).unwrap()
}

/// The install folder.
pub(super) fn folder(home: &TestHome) -> PathBuf {
    own(home).join("llama.cpp")
}

/// The install record.
fn record(home: &TestHome) -> Value {
    let text = fs::read(folder(home).join("runvil-llama.json")).unwrap();
    serde_json::from_slice(&text).unwrap()
}

/// An install of the fake llama-server whose record is `record`.
fn installed_with(home: &TestHome, record: &Value) {
    installed_in(home, &folder(home));
    fs::write(folder(home).join("runvil-llama.json"), record.to_string()).unwrap();
}

/// A record of a `backend` build, remembering `choice` when given.
fn old_record(backend: &str, choice: Option<&str>) -> Value {
    let mut record = json!({
        "tag": "b100", "backend": backend, "asset": "a.zip", "sha256": "0".repeat(64),
        "size_bytes": 1, "binary": llama::program_name(),
        "installed_at": "2026-11-01T00:00:00Z",
    });
    if let Some(choice) = choice {
        record["backend_choice"] = json!(choice);
    }
    record
}

/// The paths of the release files the fake GitHub sent.
fn fetched(home: &TestHome) -> Vec<String> {
    downloads(home)
        .iter()
        .map(|request| request.path().to_owned())
        .collect()
}

/// Bytes as the Gateway prints megabytes.
fn megabytes(bytes: usize) -> String {
    let tenths = (bytes + 50_000) / 100_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Checks no working folder is left beside the install folder.
fn no_working_folders(home: &TestHome) {
    for work in ["download", "staging", "rollback"] {
        let path = own(home).join(format!("llama.cpp.{work}"));
        assert!(!path.exists(), "{} is left", path.display());
    }
}

#[test]
fn s1_6_s13_16_install_command_prints_its_steps_and_exits_0() {
    let (home, server, zip) = with_github("s1_6_install_command", |_, _| {});
    let settings = written_settings(&home, "");
    let finished = install(&home, Some(&server), &[]);
    let out = &finished.stdout;
    assert_eq!(
        finished.status.code(),
        Some(0),
        "{out}\n{}",
        finished.stderr
    );
    let backend = chosen_for(out, TAG);
    let asset = asset_name(&backend);
    let program = folder(&home).join(llama::program_name());
    // S-13.16's lines, in order, as plain lines; the progress lines
    // (every 10%) are checked apart.
    let size = megabytes(zip.len());
    let expected = [
        "looking at this computer's graphics hardware...".to_owned(),
        format!(
            "llama.cpp {TAG} ({backend} build, {asset}, {size} MB) into {}",
            folder(&home).display()
        ),
        format!("downloading {asset} ({size} MB)"),
        "unpacking".to_owned(),
        "trying the new llama-server".to_owned(),
        "switching to the new build".to_owned(),
        format!("installed llama.cpp {TAG} ({backend})"),
        format!("installed: {}", program.display()),
    ];
    let lines: Vec<&str> = out
        .lines()
        .filter(|line| !line.starts_with("downloading: "))
        .collect();
    assert_eq!(lines, expected, "{out}");
    assert!(out.lines().any(|line| line == "downloading: 100%"), "{out}");
    assert!(finished.stderr.is_empty(), "{}", finished.stderr);
    assert!(program.is_file());
    let record = record(&home);
    assert_eq!(record["tag"], TAG);
    assert_eq!(record["backend"], backend.as_str());
    assert_eq!(record["backend_choice"], "auto");
    no_working_folders(&home);
    // It never serves: no gateway.json and no log (decision 169).
    assert!(!discovery_path(&home).exists());
    assert!(!log_path(&home).exists());
    // The settings file is read but never written.
    assert_eq!(fs::read_to_string(settings_path(&home)).unwrap(), settings);
    server.stop().unwrap();
    home.remove().unwrap();
}

/// Writes the default settings file with `local` as its `[local]`
/// lines (none when empty); its text.
pub(super) fn written_settings(home: &TestHome, local: &str) -> String {
    let text = test_settings_text(NO_HF);
    let text = if local.is_empty() {
        text
    } else {
        text.replace("[hf]\n", &format!("[local]\n{local}\n\n[hf]\n"))
    };
    fs::create_dir_all(own(home)).unwrap();
    fs::write(settings_path(home), &text).unwrap();
    text
}

/// Release `tag`, published at `published`, with the Vulkan and processor
/// builds.
fn release(tag: &str, published: &str) -> Release {
    Release {
        tag_name: tag.to_owned(),
        published_at: published.to_owned(),
        assets: SERVED
            .iter()
            .map(|backend| {
                Asset::new(
                    &format!("llama-{tag}-bin-win-{backend}-x64.zip"),
                    "build.zip",
                )
            })
            .collect(),
        ..Release::default()
    }
}

#[test]
fn s1_6_backend_and_tag_options_are_used() {
    let (home, server, _) = with_github("s1_6_backend_and_tag", |_, _| {});
    configure(
        &home,
        &GithubConfig {
            releases: vec![
                release("b12600", "2026-11-10T00:00:00Z"),
                release(TAG, "2026-11-01T00:00:00Z"),
            ],
            ..GithubConfig::default()
        },
    );
    let args = ["--backend", "cpu", "--llama-tag", TAG];
    let finished = install(&home, Some(&server), &args);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    assert!(
        finished
            .stdout
            .contains(&format!("installed llama.cpp {TAG} (cpu)")),
        "{}",
        finished.stdout
    );
    assert_eq!(
        fetched(&home),
        [format!("{DOWNLOADS}{TAG}/{}", asset_name("cpu"))]
    );
    let first = record(&home);
    assert_eq!(first["tag"], TAG);
    assert_eq!(first["backend"], "cpu");
    assert_eq!(first["backend_choice"], "cpu");
    // `--backend auto` asks for the automatic choice, from the latest
    // release, and replaces the install (S-13.16, decision 170).
    let finished = install(&home, Some(&server), &["--backend", "auto"]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    let second = record(&home);
    assert_eq!(second["tag"], "b12600");
    assert_eq!(second["backend_choice"], "auto");
    assert_eq!(
        second["backend"],
        chosen_for(&finished.stdout, "b12600").as_str()
    );
    no_working_folders(&home);
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn s1_6_missing_value_or_unknown_backend_prints_usage_non_zero() {
    let home = TestHome::new("s1_6_usage_errors").unwrap();
    for args in [
        &["--backend"][..],
        &["--llama-tag"],
        &["--backend", "sycl"],
        &["--backend", "Vulkan"],
    ] {
        let finished = install(&home, None, args);
        assert!(!finished.status.success(), "{args:?}");
        assert!(
            finished.stderr.contains("Usage: runvil-gateway"),
            "{args:?}: {}",
            finished.stderr
        );
    }
    let finished = install(&home, None, &["--backend", "sycl"]);
    assert!(
        finished.stderr.contains(
            "unknown llama.cpp backend \"sycl\"; choose one of auto, cpu, cuda, rocm, vulkan, metal"
        ),
        "{}",
        finished.stderr
    );
    // The install options need --install-llama-cpp.
    let finished = GatewayCommand::new(&home)
        .arg("--backend")
        .arg("cpu")
        .run(RUN)
        .unwrap();
    assert!(!finished.status.success());
    assert!(
        finished.stderr.contains("Usage: runvil-gateway"),
        "{}",
        finished.stderr
    );
    assert!(!folder(&home).exists());
    assert!(!log_path(&home).exists());
    home.remove().unwrap();
}

#[test]
fn s13_10_large_build_refused_without_confirm_and_nothing_downloaded() {
    let (home, server, _) = with_github("s13_10_large_build", |asset, _| {
        asset.size = Some(1_000_000_001);
    });
    // Another install's working folders are left alone by a refusal
    let working = ["download", "staging"].map(|work| own(&home).join(format!("llama.cpp.{work}")));
    for folder in &working {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("marker"), "another install's").unwrap();
    }
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(1), "{}", finished.stdout);
    let backend = chosen_for(&finished.stdout, TAG);
    assert!(
        finished.stdout.contains(&format!(
            "the {backend} build is 1.0 GB, over the 1 GB limit; ask again with --confirm-large to download it"
        )),
        "{}",
        finished.stdout
    );
    assert!(fetched(&home).is_empty());
    assert!(!folder(&home).exists());
    for folder in &working {
        assert!(folder.join("marker").is_file(), "{}", folder.display());
        fs::remove_dir_all(folder).unwrap();
    }
    // Confirmed, it is downloaded and installed.
    let finished = install(&home, Some(&server), &["--confirm-large"]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    assert_eq!(fetched(&home).len(), 1);
    assert_eq!(record(&home)["size_bytes"], 1_000_000_001_u64);
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_16_failure_prints_reason_exits_1_old_install_kept() {
    let (home, server, _) = with_github("s13_16_failure", |asset, _| {
        asset.digest = Some("wrong".to_owned());
    });
    let program = installed_in(&home, &folder(&home));
    let before = fs::read(folder(&home).join("runvil-llama.json")).unwrap();
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(1), "{}", finished.stdout);
    assert!(
        finished
            .stdout
            .contains("checksum mismatch after retry: expected="),
        "{}",
        finished.stdout
    );
    assert_eq!(
        fs::read(folder(&home).join("runvil-llama.json")).unwrap(),
        before
    );
    assert!(program.is_file());
    no_working_folders(&home);
    assert!(!log_path(&home).exists());
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_19_remembered_choice_kept_unavailable_one_marked() {
    let (home, server, _) = with_github("s13_19_remembered", |_, _| {});
    // A remembered processor build is installed again and kept.
    installed_with(&home, &old_record("cpu", Some("cpu")));
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    let kept = record(&home);
    assert_eq!(kept["backend"], "cpu");
    assert_eq!(kept["backend_choice"], "cpu");
    assert_eq!(kept.get("backend_choice_unavailable"), None);
    // No NVIDIA card: a remembered cuda gives the automatic build, and the
    // record keeps cuda, marked unavailable.
    installed_with(&home, &old_record("cuda", Some("cuda")));
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    assert!(
        finished.stdout.contains(
            "the cuda backend chosen earlier isn't available here; installing the automatic choice"
        ),
        "{}",
        finished.stdout
    );
    let marked = record(&home);
    assert_eq!(
        marked["backend"],
        chosen_for(&finished.stdout, TAG).as_str()
    );
    assert_eq!(marked["backend_choice"], "cuda");
    assert_eq!(marked["backend_choice_unavailable"], true);
    // A release without the remembered build: the automatic one, marked.
    configure(
        &home,
        &GithubConfig {
            releases: vec![Release {
                tag_name: TAG.to_owned(),
                assets: vec![Asset::new(&asset_name("cpu"), "build.zip")],
                ..Release::default()
            }],
            ..GithubConfig::default()
        },
    );
    installed_with(&home, &old_record("vulkan", Some("vulkan")));
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    let out = &finished.stdout;
    assert!(
        out.contains(&format!(
            "no vulkan build of llama.cpp is published for this computer (windows x86_64) in release {TAG}"
        )),
        "{out}"
    );
    assert!(
        out.contains(
            "the vulkan backend chosen earlier isn't available here; installing the automatic choice"
        ),
        "{out}"
    );
    let marked = record(&home);
    assert_eq!(marked["backend"], "cpu");
    assert_eq!(marked["backend_choice"], "vulkan");
    assert_eq!(marked["backend_choice_unavailable"], true);
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_19_unsupported_remembered_choice_refused() {
    let (home, server, _) = with_github("s13_19_unsupported", |_, _| {});
    installed_with(&home, &old_record("vulkan", Some("cuda-blackwell")));
    let before = fs::read(folder(&home).join("runvil-llama.json")).unwrap();
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(1), "{}", finished.stdout);
    assert!(
        finished.stdout.contains(
            "this install records an unsupported llama.cpp backend choice (\"cuda-blackwell\"); install with --backend to replace it"
        ),
        "{}",
        finished.stdout
    );
    // Refused before GitHub is asked.
    assert!(requests_for(&home, LIST_PATH).is_empty());
    assert!(fetched(&home).is_empty());
    assert_eq!(
        fs::read(folder(&home).join("runvil-llama.json")).unwrap(),
        before
    );
    // Naming a backend replaces it.
    let finished = install(&home, Some(&server), &["--backend", "cpu"]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    assert_eq!(record(&home)["backend_choice"], "cpu");
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_20_old_record_without_choice_keeps_its_backend() {
    let (home, server, _) = with_github("s13_20_old_record", |_, _| {});
    installed_with(&home, &old_record("cpu", None));
    let finished = install(&home, Some(&server), &[]);
    assert_eq!(finished.status.code(), Some(0), "{}", finished.stdout);
    assert_eq!(
        fetched(&home),
        [format!("{DOWNLOADS}{TAG}/{}", asset_name("cpu"))]
    );
    let record = record(&home);
    assert_eq!(record["backend"], "cpu");
    assert_eq!(record["backend_choice"], "cpu");
    server.stop().unwrap();
    home.remove().unwrap();
}

// Building from source (S-13.18), split off to keep this file short.
#[cfg(test)]
#[path = "command_not_built.rs"]
mod not_built;
