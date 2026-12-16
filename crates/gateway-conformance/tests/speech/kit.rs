//! What the speech load tests share: a test home whose settings name two
//! speech models, the fake Hugging Face serving the speech files (the
//! runtime zip at its release path, the voice-activity model and the two
//! models' scripts) and standing in for every link's host through the
//! test-only `RUNVIL_GATEWAY_TEST_LINK_ORIGIN`, and the test-only stand-in
//! speech runtime (`RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN`), so nothing reaches
//! the internet and no real runtime runs.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gateway_conformance::discovery::{
    Discovery, LOCK_RELEASE_TIMEOUT, lock_file_within, log_path, run_dir, settings_path, start_live,
};
use gateway_conformance::http::request;
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe, select_profile};
use gateway_fakes::hf::{self, HfConfig};
use gateway_fakes::record::{self, RequestRecord};
use gateway_fakes::{FakeServer, sha256_hex};
use serde_json::Value;

/// The Gateway's key.
pub(super) const KEY: &str = "speech-load-gateway-key-0123456789";
/// How long the speech load may take.
pub(super) const BACKGROUND: Duration = Duration::from_secs(60);
/// The runtime's repo on the release page.
pub(super) const RUNTIME_REPO: &str = "cppalliance/runvil-gateway";
/// The speech models' repo, and their files.
const MODELS_REPO: &str = "ggerganov/whisper.cpp";
pub(super) const FAST_FILE: &str = "ggml-base.en.bin";
pub(super) const ACCURATE_FILE: &str = "ggml-small.en.bin";
/// The voice-activity model's repo and file (S-23.4).
pub(super) const VAD_REPO: &str = "ggml-org/whisper-vad";
pub(super) const VAD_FILE: &str = "ggml-silero-v6.2.0.bin";
/// Every build's name (S-23.4).
const BUILDS: [&str; 7] = [
    "windows-x86_64",
    "windows-x86_64-cuda",
    "macos-aarch64-metal",
    "macos-x86_64",
    "linux-x86_64",
    "linux-x86_64-cuda",
    "linux-aarch64",
];

/// The build `cpu` or `auto` without a card takes on this computer.
pub(super) fn cpu_build() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => "windows-x86_64",
        ("macos", "aarch64") => "macos-aarch64-metal",
        ("macos", _) => "macos-x86_64",
        (_, "aarch64") => "linux-aarch64",
        _ => "linux-x86_64",
    }
}

/// The runtime zip's file name for `build`.
pub(super) fn zip_name(build: &str) -> String {
    format!("whisper-b4938-{build}.zip")
}

/// The fake's key (and repo path) of `build`'s zip.
pub(super) fn zip_key(build: &str) -> String {
    format!(
        "{RUNTIME_REPO}/releases/download/whisper-lib-b4938/{}",
        zip_name(build)
    )
}

/// The fake's key of the voice-activity model.
pub(super) fn vad_key() -> String {
    format!("{VAD_REPO}/{VAD_FILE}")
}

/// The fake's key of a speech model's file.
pub(super) fn model_key(file: &str) -> String {
    format!("{MODELS_REPO}/{file}")
}

/// A speech model's script for the stand-in.
pub(super) fn script(words: &[&str]) -> Vec<u8> {
    serde_json::json!({ "words": words })
        .to_string()
        .into_bytes()
}

/// The stand-in runtime zip.
pub(super) fn runtime_zip() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        ("whisper.dll", &b"stand-in library"[..]),
        ("libwhisper.dylib", b"stand-in library"),
        ("libwhisper.so", b"stand-in library"),
        ("ggml.dll", b"stand-in ggml"),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// The stand-in voice-activity file.
pub(super) const VAD: &[u8] = b"stand-in voice-activity model";

/// A speech model's `[[stt_model]]` table, pinned to `bytes`.
pub(super) fn pinned(name: &str, role: &str, file: &str, bytes: &[u8]) -> String {
    format!(
        "[[stt_model]]\nname = \"{name}\"\nrole = \"{role}\"\n\
         source = \"https://huggingface.co/{MODELS_REPO}/resolve/main/{file}\"\n\
         sha256 = \"{}\"\n\n",
        sha256_hex(bytes)
    )
}

/// What a test's home holds.
pub(super) struct Plan {
    /// Lines of `[stt]`.
    pub(super) stt: String,
    /// The fast model's script, served by the fake.
    pub(super) fast: Vec<u8>,
    /// The accurate model's script, served by the fake.
    pub(super) accurate: Vec<u8>,
    /// The `[[stt_model]]` tables, all named in profile `speech`; the two
    /// pinned models when `None`.
    pub(super) models: Option<String>,
    /// More tables (local models), and their names first in profile
    /// `speech`.
    pub(super) local: (String, Vec<String>),
    /// The fake's settings.
    pub(super) hf: HfConfig,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            stt: String::new(),
            fast: script(&["ask", "not"]),
            accurate: accurate(),
            models: None,
            local: (String::new(), Vec::new()),
            hf: HfConfig::default(),
        }
    }
}

/// A test's home and the fake. The fake stops before the home is removed.
pub(super) struct Kit {
    pub(super) hf: FakeServer,
    pub(super) home: TestHome,
}

/// The accurate model's script.
pub(super) fn accurate() -> Vec<u8> {
    script(&["ask", "not", "what"])
}

pub(super) fn hf_root(home: &TestHome) -> PathBuf {
    home.root().join("hf")
}

/// A home as `plan` says, its profile `profile` chosen, and the fake
/// serving the speech files.
pub(super) fn kit(test: &str, plan: &Plan, profile: &str) -> Kit {
    let home = TestHome::new(test).unwrap();
    let root = hf_root(&home);
    for build in BUILDS {
        let key = zip_key(build);
        let (repo, path) = key.split_at(RUNTIME_REPO.len());
        hf::add_file(&root, repo, &path[1..], &runtime_zip()).unwrap();
    }
    hf::add_file(&root, MODELS_REPO, FAST_FILE, &plan.fast).unwrap();
    hf::add_file(&root, MODELS_REPO, ACCURATE_FILE, &plan.accurate).unwrap();
    hf::add_file(&root, VAD_REPO, VAD_FILE, VAD).unwrap();
    hf::write_config(&root, &plan.hf).unwrap();
    let hf = FakeServer::start(&fake_exe("fake-hf").unwrap(), &root).unwrap();
    let models = plan.models.clone().unwrap_or_else(|| {
        pinned("fast-ears", "interim", FAST_FILE, &plan.fast)
            + &pinned("slow-ears", "final", ACCURATE_FILE, &plan.accurate)
    });
    let (local, local_names) = &plan.local;
    let names: Vec<String> = local_names
        .iter()
        .map(String::as_str)
        .chain(
            models
                .lines()
                .filter_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"')),
        )
        .map(|name| format!("\"{name}\""))
        .collect();
    let settings = settings_path(&home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(
        &settings,
        format!(
            "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"{KEY}\"\n\n\
             [hf]\nbase_url = \"{}\"\n\n[stt]\n{}\n\n{models}{local}\n\
             [[profile]]\nname = \"speech\"\nmodels = [{}]\n\n\
             [[profile]]\nname = \"quiet\"\nmodels = []\n",
            hf.url(),
            plan.stt,
            names.join(", ")
        ),
    )
    .unwrap();
    select_profile(&settings, profile).unwrap();
    Kit { hf, home }
}

/// The stand-in switch for the files the fake serves.
pub(super) fn stand_in() -> String {
    format!("{},{}", sha256_hex(&runtime_zip()), sha256_hex(VAD))
}

/// The command for a Gateway in `kit`'s home with the link stand-in and
/// the stand-in speech runtime.
pub(super) fn command(kit: &Kit) -> GatewayCommand<'_> {
    GatewayCommand::new(&kit.home)
        .env("RUNVIL_GATEWAY_TEST_LINK_ORIGIN", kit.hf.url())
        .env("RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN", stand_in())
}

pub(super) fn launch(kit: &Kit) -> (RunningGateway, Discovery) {
    start_live(&kit.home, command(kit)).unwrap()
}

/// Stops `gateway` and waits until its instance lock is free, so another
/// Gateway can start in the same home; its log is removed.
pub(super) fn stop_for_restart(kit: &Kit, gateway: RunningGateway) {
    gateway.kill().unwrap();
    let lock = run_dir(&kit.home).join("gateway.instance.lock");
    drop(
        lock_file_within(&lock, LOCK_RELEASE_TIMEOUT)
            .unwrap()
            .unwrap(),
    );
    fs::remove_file(log_path(&kit.home)).unwrap();
}

pub(super) fn finish(kit: Kit, gateway: RunningGateway) {
    gateway.kill().unwrap();
    kit.hf.stop().unwrap();
    kit.home.remove().unwrap();
}

/// `GET path`'s JSON, with the key.
pub(super) fn read(found: &Discovery, path: &str) -> Value {
    let answer = request(found.port, "GET", path, &[&found.bearer()]).unwrap();
    assert_eq!(answer.status, 200, "{path}: {}", answer.text());
    answer.json().unwrap()
}

/// Waits until `/admin/status` passes `done`; the status then.
pub(super) fn wait_for_status(
    found: &Discovery,
    what: &str,
    done: impl Fn(&Value) -> bool,
) -> Value {
    let started = Instant::now();
    loop {
        let status = read(found, "/admin/status");
        if done(&status) {
            return status;
        }
        assert!(started.elapsed() < BACKGROUND, "never {what}: {status}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Waits until speech is ready.
pub(super) fn wait_for_ready(found: &Discovery) -> Value {
    wait_for_status(found, "ready", |status| status["speech"]["ready"] == true)
}

pub(super) fn log(home: &TestHome) -> String {
    fs::read_to_string(log_path(home)).unwrap_or_default()
}

/// Waits until the log holds `text`; the log then.
pub(super) fn wait_for_log(home: &TestHome, text: &str) -> String {
    let started = Instant::now();
    loop {
        let log = log(home);
        if log.contains(text) {
            return log;
        }
        assert!(
            started.elapsed() < BACKGROUND,
            "no {text:?} in the log:\n{log}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The fake's `GET`s whose path ends with `end`.
pub(super) fn gets_ending(home: &TestHome, end: &str) -> Vec<RequestRecord> {
    record::requests(&hf_root(home))
        .unwrap()
        .into_iter()
        .filter(|request| request.method == "GET" && request.path().ends_with(end))
        .collect()
}

/// Waits until the fake has been asked for a file ending with `end`.
pub(super) fn wait_for_get(home: &TestHome, end: &str) {
    let started = Instant::now();
    while gets_ending(home, end).is_empty() {
        assert!(started.elapsed() < BACKGROUND, "{end} was never asked for");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// The program's folder in the test home.
pub(super) fn runvil(home: &TestHome) -> PathBuf {
    home.home().join(".runvil")
}

/// Where a link's file goes under `base`.
pub(super) fn link_place(base: &std::path::Path, link: &str, file: &str) -> PathBuf {
    base.join(".runvil-links")
        .join(&sha256_hex(link.as_bytes())[..16])
        .join(file)
}

/// Where `build`'s zip is kept.
pub(super) fn zip_place(home: &TestHome, build: &str) -> PathBuf {
    let link = format!("https://github.com/{}", zip_key(build));
    link_place(&runvil(home).join("whisper.cpp"), &link, &zip_name(build))
}

/// Where `build` is unpacked.
pub(super) fn unpacked(home: &TestHome, build: &str) -> PathBuf {
    runvil(home)
        .join("whisper.cpp")
        .join(format!("b4938-{build}"))
}

/// Where a speech model's file goes in the models folder.
pub(super) fn model_place(home: &TestHome, file: &str) -> PathBuf {
    let link = format!("https://huggingface.co/{MODELS_REPO}/resolve/main/{file}");
    link_place(&runvil(home).join("models"), &link, file)
}
