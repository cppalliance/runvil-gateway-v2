//! The first-run settings file's model (PLAN.md, first-run settings: the
//! owner's decision of 2026-11-19), checked from outside: its context is the
//! one Workshop's chat agent needs, and a settings file deleted on its own
//! is written afresh without anything downloaded again (S-1.2, S-18.6).
//!
//! The harness never lets a Gateway reach the real Hugging Face, and the
//! first-run file names none, so each first run here is started with no
//! model server program it could find (it then downloads nothing, S-1.4);
//! afterwards the test adds `[hf] base_url` with the fake's address to the
//! file the Gateway wrote, a line a user could write, and starts it again.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::request;
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe, rename_folder};
use gateway_fakes::github::{self, Asset, GithubConfig, Release};
use gateway_fakes::hf::{self, HfConfig};
use gateway_fakes::{FakeServer, llama, record, sha256_hex};
use serde_json::Value;

use super::tests::{
    FILE, MODEL, REPO, Setup, assert_downloaded, finish, hf_root, launch, model_bytes, ready_line,
    repo_dir, requests_ending, stop_for_restart, wait_for_log,
};

/// The smallest context Workshop's built-in chat agent accepts for its
/// model: `cppalliance/runvil-workshop`,
/// `crates/workshop/agents/agents/chat.md` declares `models: default:
/// min_context: 32768`, and Workshop checks it against the `context` the
/// Gateway lists in `/v1/models` (C-5.1). Below it, a chat fails with "role
/// 'default': requires a context of at least 32768 tokens".
const WORKSHOP_CHAT_MIN_CONTEXT: u64 = 32_768;

/// A home with the fake Hugging Face serving the first-run model's repo
/// (its Q4_K_M file of `len` bytes, another quant and a README).
fn hf_setup(test: &str, len: usize) -> Setup {
    let home = TestHome::new(test).unwrap();
    let root = hf_root(&home);
    let bytes = model_bytes(len);
    hf::add_file(&root, REPO, FILE, &bytes).unwrap();
    hf::add_file(&root, REPO, "Qwen3-4B-Q8_0.gguf", b"another quant").unwrap();
    hf::add_file(&root, REPO, "README.md", b"# Qwen3-4B").unwrap();
    hf::write_config(&root, &HfConfig::default()).unwrap();
    let hf = FakeServer::start(&fake_exe("fake-hf").unwrap(), &root).unwrap();
    Setup { hf, bytes, home }
}

/// Starts a true first run in `home`, stops it once its load has failed
/// for want of a model server program, and adds `[hf] base_url = hf` to
/// the settings file it wrote. The file as the Gateway wrote it, and the key
/// it published.
fn first_run(home: &TestHome, hf: &str) -> (String, String) {
    let (gateway, found) = start_live(home, GatewayCommand::new(home).first_run()).unwrap();
    // The automatic install failed: its reason (S-13.41).
    wait_for_log(
        home,
        &format!(
            "model \"{MODEL}\": llama.cpp could not be installed automatically (cannot reach GitHub"
        ),
    );
    stop_for_restart(home, gateway);
    let path = settings_path(home);
    let written = fs::read_to_string(&path).unwrap();
    assert!(
        written.contains(&format!("api_key = \"{}\"", found.api_key)),
        "{written}"
    );
    fs::write(&path, format!("{written}\n[hf]\nbase_url = \"{hf}\"\n")).unwrap();
    (written, found.api_key)
}

/// Checks the first-run file `written` holds the profile model with a
/// 32,768-token context and 8-bit conversation memory (the owner's
/// decision, 2026-11-19).
fn assert_first_run_model(written: &str) {
    let model = format!(
        "[[local_model]]\nname = \"{MODEL}\"\nsource = \"{MODEL}\"\ncontext = 32768\n\
         cache_type_k = \"q8_0\"\ncache_type_v = \"q8_0\"\n"
    );
    assert!(written.contains(&model), "{written}");
    // Beside the recommended speech models: test builds never read the
    // real registry, so the installer's choice is "absent" (C-3.11).
    assert!(
        written.contains(&format!(
            "models = [\"{MODEL}\", \"whisper-base-en\", \"whisper-small-en\"]"
        )),
        "{written}"
    );
}

/// Waits until `/v1/models` lists the first-run model; its entry.
fn wait_for_entry(home: &TestHome, found: &Discovery) -> Value {
    wait_for_log(home, &ready_line(home));
    let started = std::time::Instant::now();
    loop {
        let list: Value = request(found.port, "GET", "/v1/models", &[&found.bearer()])
            .unwrap()
            .json()
            .unwrap();
        if let Some(entry) = list["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == MODEL)
        {
            return entry.clone();
        }
        assert!(
            started.elapsed() < super::tests::BACKGROUND,
            "never listed: {list}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn s1_2_s11_4_c5_1_the_first_run_model_is_listed_with_the_context_workshops_chat_agent_needs() {
    // Old bug https://github.com/cppalliance/runvil/issues/171: on a fresh
    // install the first model was started with 4,096 tokens, so Workshop
    // refused it.
    let setup = hf_setup("s1_2_first_run_model_context", 1000);
    let home = &setup.home;
    let (written, _) = first_run(home, &setup.hf.url());
    let (gateway, found) = launch(home);
    let entry = wait_for_entry(home, &found);
    let context = entry["context"].as_u64().unwrap();
    assert!(
        context >= WORKSHOP_CHAT_MIN_CONTEXT,
        "the first-run model is listed with a {context}-token context; Workshop's chat agent needs {WORKSHOP_CHAT_MIN_CONTEXT}: {entry}"
    );
    assert_first_run_model(&written);
    assert_downloaded(home, &setup.bytes);
    // `/admin/status` agrees (S-10.24, S-10.25): the starter model is the
    // profile's, ready, and the one `loaded` names.
    let status: Value = request(found.port, "GET", "/admin/status", &[&found.bearer()])
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(status["profile"], "default", "{status}");
    assert!(
        status["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == MODEL),
        "{status}"
    );
    assert_eq!(status["loaded"], serde_json::json!([MODEL]), "{status}");
    let row = &status["local_models"][0];
    assert_eq!(row["name"], MODEL, "{status}");
    assert_eq!(row["state"], "ready", "{status}");
    assert_eq!(row["context"], entry["context"], "{status}");
    finish(setup, gateway);
}

/// The fake GitHub's folder.
fn github_root(home: &TestHome) -> PathBuf {
    home.root().join("github")
}

/// The fake GitHub serving release `b12503`, whose Vulkan and processor
/// build files hold the fake llama-server (state in `<root>/llama-state`);
/// the automatic choice takes either.
fn start_github(home: &TestHome) -> FakeServer {
    let state = home.root().join("llama-state");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(github_root(home)).unwrap();
    let archive = llama::llama_archive(&fake_exe("fake-llama-server").unwrap(), &state).unwrap();
    let build_file = if cfg!(windows) {
        "build.zip"
    } else {
        "build.tar.gz"
    };
    fs::write(github_root(home).join(build_file), &archive).unwrap();
    let build = |backend: &str| {
        if cfg!(windows) {
            format!("llama-b12503-bin-win-{backend}-x64.zip")
        } else {
            let part = if backend == "cpu" {
                "ubuntu-x64".to_owned()
            } else {
                format!("ubuntu-{backend}-x64")
            };
            format!("llama-b12503-bin-{part}.tar.gz")
        }
    };
    let config = GithubConfig {
        releases: vec![Release {
            tag_name: "b12503".to_owned(),
            assets: vec![
                Asset::new(&build("vulkan"), build_file),
                Asset::new(&build("cpu"), build_file),
            ],
            ..Release::default()
        }],
        ..GithubConfig::default()
    };
    github::write_config(&github_root(home), &config).unwrap();
    FakeServer::start(&fake_exe("fake-github").unwrap(), &github_root(home)).unwrap()
}

/// A Gateway in `home` that finds GitHub at `github`.
fn launch_with_github(home: &TestHome, github: &FakeServer) -> (RunningGateway, Discovery) {
    let command = GatewayCommand::new(home).env("RUNVIL_GITHUB_API_URL", github.url());
    start_live(home, command).unwrap()
}

/// Every file under `folder`, in order, with its SHA-256 and, when `times`, its
/// change time.
fn snapshot(folder: &Path, times: bool) -> Vec<(PathBuf, String, Option<SystemTime>)> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let changed = times.then(|| fs::metadata(&path).unwrap().modified().unwrap());
                files.push((path.clone(), sha256_hex(&fs::read(&path).unwrap()), changed));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// The owner deletes only `gateway.toml`; models and llama.cpp stay. This
/// takes two starts where the owner's takes one: the first writes the fresh
/// file, the second loads the model. One start cannot do both here, because
/// the fresh file names no Hugging Face address, so a start that loads from
/// it would reach the real Hugging Face, which the harness never allows;
/// the test adds the fake's address between the two starts. What decides
/// whether anything is downloaded again (the model file, its download
/// record and the install) is the same either way.
#[test]
fn s1_2_s2_15_s18_6_a_deleted_settings_file_is_written_afresh_and_nothing_is_downloaded_again() {
    let setup = hf_setup("s1_2_deleted_settings_file", 1000);
    let home = &setup.home;
    let own = settings_path(home).parent().unwrap().to_path_buf();
    let install = own.join("llama.cpp");
    let github = start_github(home);
    // The owner's case: a first run, then the Gateway installs llama.cpp
    // and downloads the model.
    let (first, first_key) = first_run(home, &setup.hf.url());
    assert_first_run_model(&first);
    let (gateway, found) = launch_with_github(home, &github);
    assert!(wait_for_entry(home, &found)["context"].as_u64().unwrap() >= WORKSHOP_CHAT_MIN_CONTEXT);
    assert!(install.is_dir());
    stop_for_restart(home, gateway);
    let installed = snapshot(&install, true);
    // The download record is written again at each start (S-18.6), so only
    // the models folder's contents are compared, and the model file's time.
    let models = snapshot(&own.join("models"), false);
    let model_time = fs::metadata(repo_dir(home).join(FILE))
        .unwrap()
        .modified()
        .unwrap();
    assert!(repo_dir(home).join(".runvil-Q4_K_M.json").is_file());
    let github_requests = record::requests(&github_root(home)).unwrap().len();
    let fetched = requests_ending(home, &format!("/{FILE}")).len();
    assert_eq!(fetched, 1);
    // Only gateway.toml is deleted. The Gateway writes a fresh one at its
    // next start. (The harness allows that first run only while the
    // Gateway can find no model server program, so the install is moved
    // aside for it and put back, untouched, before the start that loads.)
    fs::remove_file(settings_path(home)).unwrap();
    let aside = home.root().join("llama.cpp-aside");
    rename_folder(&install, &aside).unwrap();
    let (fresh, fresh_key) = first_run(home, &setup.hf.url());
    assert!(
        !install.exists(),
        "the first run left {}",
        install.display()
    );
    rename_folder(&aside, &install).unwrap();
    assert_first_run_model(&fresh);
    assert_ne!(fresh_key, first_key, "the fresh file has a new key");
    assert!(
        fresh.contains(&format!("api_key = \"{fresh_key}\"")),
        "{fresh}"
    );
    // Started again with the fake GitHub to hand, it lists the repo again,
    // but downloads and installs nothing: the model file, its download
    // record and the llama.cpp install are used as they are.
    let (gateway, found) = launch_with_github(home, &github);
    assert!(wait_for_entry(home, &found)["context"].as_u64().unwrap() >= WORKSHOP_CHAT_MIN_CONTEXT);
    assert_eq!(requests_ending(home, &format!("/{FILE}")).len(), fetched);
    assert_eq!(
        record::requests(&github_root(home)).unwrap().len(),
        github_requests
    );
    assert_eq!(snapshot(&install, true), installed);
    assert_eq!(snapshot(&own.join("models"), false), models);
    assert_eq!(
        fs::metadata(repo_dir(home).join(FILE))
            .unwrap()
            .modified()
            .unwrap(),
        model_time
    );
    assert_downloaded(home, &setup.bytes);
    github.stop().unwrap();
    finish(setup, gateway);
}
