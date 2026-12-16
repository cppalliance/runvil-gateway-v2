//! The build list and the install route (S-13.1, S-13.10, S-13.22,
//! S-13.26, S-13.31, S-13.42), checked from outside.

use std::ffi::OsString;
use std::fs;
use std::time::{Duration, Instant};

use gateway_conformance::discovery::{Discovery, start_live};
use gateway_conformance::http::{RawResponse, post, request};
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, gateway_environment};
use gateway_fakes::FakeServer;
use gateway_fakes::llama;
use serde_json::{Value, json};

use super::tests::{
    BACKGROUND, TAG, asset_name, downloads, finish, installed_in, launch, own, wait_for_log,
    with_github,
};

/// The build list's answer.
fn builds(found: &Discovery) -> Value {
    let answer = request(
        found.port,
        "GET",
        "/admin/llama/backend",
        &[&found.bearer()],
    )
    .unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json().unwrap()
}

/// `POST /admin/llama/install` with `body`.
fn install(found: &Discovery, body: &str) -> RawResponse {
    post(found.port, "/admin/llama/install", &[&found.bearer()], body).unwrap()
}

/// Checks `answer` is the refusal `status` with `code` (and `message`).
fn refused(answer: &RawResponse, status: u16, code: &str, message: Option<&str>) {
    assert_eq!(answer.status, status, "{}", answer.text());
    let body = answer.json().unwrap();
    assert_eq!(body["error"]["type"], "invalid_request_error", "{body}");
    assert_eq!(body["error"]["code"], code, "{body}");
    if let Some(message) = message {
        assert_eq!(body["error"]["message"], message, "{body}");
    }
}

/// Waits until the llama.cpp job no longer runs; the job then.
fn ended(found: &Discovery) -> Value {
    let started = Instant::now();
    loop {
        let job = builds(found)["job"].clone();
        if job["state"] != "running" {
            return job;
        }
        assert!(started.elapsed() < BACKGROUND, "{job}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A Gateway whose `PATH` starts with a folder holding the fake
/// llama-server, finding GitHub at the fake.
fn launch_with_path(home: &TestHome, server: &FakeServer) -> (RunningGateway, Discovery) {
    let folder = home.root().join("on-path");
    installed_in(home, &folder);
    let system = gateway_environment(home)
        .into_iter()
        .find(|(name, _)| name == "PATH")
        .map_or_else(OsString::new, |(_, value)| value);
    let path = std::env::join_paths(std::iter::once(folder).chain(std::env::split_paths(&system)))
        .unwrap();
    let command = GatewayCommand::new(home)
        .env("RUNVIL_GITHUB_API_URL", server.url())
        .env("PATH", path);
    let gateway = start_live(home, command).unwrap();
    wait_for_log(home, "using llama-server at");
    gateway
}

#[test]
fn s13_31_s13_22_s13_26_one_option_per_backend_in_order() {
    let (home, server, zip) = with_github("s13_31_one_option_per_backend", |_, _| {});
    installed_in(&home, &own(&home).join("llama.cpp"));
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    let answer = builds(&found);
    assert_eq!(answer["supported"], true, "{answer}");
    assert_eq!(answer["reason"], Value::Null);
    assert_eq!(answer["source"], "own");
    assert_eq!(answer["backend"], "vulkan");
    assert_eq!(answer["installed_tag"], TAG);
    assert_eq!(answer["backend_choice"], "auto");
    assert_eq!(answer["error"], Value::Null);
    assert_eq!(answer["job"]["state"], "idle");
    // This computer's graphics decide the automatic choice; no NVIDIA or
    // AMD tool runs in the tests.
    let automatic = answer["automatic"].as_str().unwrap();
    assert!(["vulkan", "cpu"].contains(&automatic), "{answer}");
    assert_eq!(answer["backend_choice_applied"], automatic == "vulkan");
    let options = answer["options"].as_array().unwrap();
    let backends: Vec<_> = options
        .iter()
        .map(|option| option["backend"].clone())
        .collect();
    assert_eq!(backends, ["cpu", "cuda", "rocm", "vulkan", "metal"]);
    for option in options {
        assert_eq!(option["release_tag"], TAG, "{option}");
        let backend = option["backend"].as_str().unwrap();
        if ["cpu", "vulkan"].contains(&backend) {
            assert_eq!(option["available"], true, "{option}");
            assert_eq!(option["unavailable_reason"], Value::Null);
            assert_eq!(option["asset"], asset_name(backend));
            assert_eq!(option["download_size_bytes"], zip.len());
        } else {
            assert_eq!(option["available"], false, "{option}");
            assert!(option["unavailable_reason"].is_string(), "{option}");
            assert_eq!(option["asset"], Value::Null);
            assert_eq!(option["download_size_bytes"], Value::Null);
        }
    }
    finish(home, server, gateway);
}

#[test]
fn s13_42_s13_1_s13_26_installs_when_source_is_path_and_picks_the_program_again() {
    // About three seconds of download, to catch the job running.
    let (home, server, _) = with_github("s13_42_installs_from_path", |asset, size| {
        asset.bytes_per_second = Some((size / 3).max(1));
    });
    let (gateway, found) = launch_with_path(&home, &server);
    let before = builds(&found);
    assert_eq!(before["source"], "path", "{before}");
    // The Install button's choice of build.
    let backends: Vec<_> = before["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|option| option["backend"].clone())
        .collect();
    assert_eq!(
        backends,
        ["cpu", "cuda", "rocm", "vulkan", "metal"],
        "{before}"
    );
    let answer = install(&found, r#"{"backend": "cpu"}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json().unwrap();
    assert_eq!(body["started"], true, "{body}");
    assert_eq!(body["job"]["state"], "running");
    assert_eq!(body["job"]["operation"], "install");
    assert_eq!(body["job"]["requested_backend"], "cpu");
    // One job at a time (S-13.26).
    refused(
        &install(&found, ""),
        409,
        "llama_update_running",
        Some("llama.cpp is already being installed or updated"),
    );
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(job["to_tag"], TAG);
    assert_eq!(job["reload_required"], false);
    assert_eq!(job["message"], format!("Installed llama.cpp {TAG} (cpu)."));
    assert!(job["finished_at"].is_string(), "{job}");
    // Picked again (S-13.1): the Gateway's own install comes before PATH.
    let program = own(&home).join("llama.cpp").join(llama::program_name());
    wait_for_log(
        &home,
        &format!("using llama-server at {}", program.display()),
    );
    let after = builds(&found);
    assert_eq!(after["source"], "own", "{after}");
    assert_eq!(after["backend"], "cpu");
    assert_eq!(after["backend_choice"], "cpu");
    assert_eq!(after["backend_choice_applied"], true);
    refused(
        &install(&found, "{}"),
        409,
        "llama_already_installed",
        Some("llama.cpp is already installed; update it or switch its build instead"),
    );
    finish(home, server, gateway);
}

#[test]
fn s13_42_refusals_in_order() {
    let (home, server, _) = with_github("s13_42_refusals_in_order", |_, _| {});
    let folder = home.root().join("bin");
    installed_in(&home, &folder);
    let command = GatewayCommand::new(&home)
        .env("RUNVIL_GITHUB_API_URL", server.url())
        .env("RUNVIL_LLAMA_SERVER", &folder);
    let (gateway, found) = start_live(&home, command).unwrap();
    wait_for_log(&home, "using llama-server at");
    // The body's refusals come first, another key before an unknown
    // backend.
    refused(
        &install(&found, r#"{"other": 1}"#),
        400,
        "malformed_request",
        None,
    );
    refused(
        &install(&found, r#"{"backend": "gpu", "other": 1}"#),
        400,
        "malformed_request",
        None,
    );
    let other = install(&found, r#"{"backend": "gpu", "other": 1}"#);
    assert!(
        !other.text().contains("unknown llama.cpp backend"),
        "{}",
        other.text()
    );
    for wrong in [
        r#"{"confirm_large": "yes"}"#,
        r#"{"replace": 1}"#,
        r#"{"backend": 5}"#,
        "[]",
        "{",
    ] {
        refused(&install(&found, wrong), 400, "malformed_request", None);
    }
    refused(
        &install(&found, r#"{"backend": "gpu"}"#),
        400,
        "malformed_request",
        Some(
            "unknown llama.cpp backend \"gpu\"; choose one of auto, cpu, cuda, rocm, vulkan, metal",
        ),
    );
    // Then the source (S-13.22).
    refused(
        &install(&found, r#"{"backend": "cpu"}"#),
        409,
        "llama_update_unsupported",
        Some(
            "RUNVIL_LLAMA_SERVER names the llama-server to use; the Gateway only updates its own install",
        ),
    );
    assert!(downloads(&home).is_empty());
    assert!(!own(&home).join("llama.cpp").exists());
    finish(home, server, gateway);
}

#[test]
fn s13_42_s13_41_a_folder_of_other_files_is_replaced_only_with_replace() {
    let (home, server, _) = with_github("s13_42_folder_not_empty", |_, _| {});
    let install_dir = own(&home).join("llama.cpp");
    fs::create_dir_all(&install_dir).unwrap();
    fs::write(install_dir.join("other.txt"), b"not ours").unwrap();
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "not installing llama.cpp automatically");
    assert_eq!(builds(&found)["source"], "none");
    refused(
        &install(&found, r#"{"replace": false}"#),
        409,
        "llama_folder_not_empty",
        Some(&format!(
            "{} holds files that are not the Gateway's own llama.cpp install; install again with replace to replace them",
            install_dir.display()
        )),
    );
    assert_eq!(
        fs::read(install_dir.join("other.txt")).unwrap(),
        b"not ours"
    );
    let answer = install(&found, r#"{"replace": true}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json().unwrap()["job"]["requested_backend"], "auto");
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert!(!install_dir.join("other.txt").exists());
    assert!(install_dir.join("runvil-llama.json").is_file());
    assert_eq!(builds(&found)["source"], "own");
    finish(home, server, gateway);
}

#[test]
fn s13_42_s13_10_large_build_without_confirm_ends_job_with_limit_message() {
    let (home, server, _) = with_github("s13_42_large_build", |asset, _| {
        asset.size = Some(2_000_000_000);
    });
    let (gateway, found) = launch_with_path(&home, &server);
    let answer = install(&found, r#"{"backend": "cpu"}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let job = ended(&found);
    let limit =
        "the cpu build is 2.0 GB, over the 1 GB limit; ask again with confirm_large to download it";
    assert_eq!(job["state"], "error", "{job}");
    assert_eq!(job["message"], limit);
    assert_eq!(job["error"], limit);
    assert!(job["finished_at"].is_string(), "{job}");
    assert!(downloads(&home).is_empty());
    assert!(!own(&home).join("llama.cpp").exists());
    assert_eq!(builds(&found)["source"], "path");
    // With `confirm_large` the size is not refused: it downloads and installs.
    let answer = install(&found, r#"{"backend": "cpu", "confirm_large": true}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(job["message"], format!("Installed llama.cpp {TAG} (cpu)."));
    assert_eq!(downloads(&home).len(), 1);
    assert_eq!(builds(&found)["source"], "own");
    finish(home, server, gateway);
}

#[test]
fn s13_42_nothing_is_unloaded() {
    let (home, server, _) = with_github("s13_42_nothing_is_unloaded", |_, _| {});
    super::job::settings_with_a_model(&home, "");
    let (gateway, found) = launch_with_path(&home, &server);
    let loaded = post(
        found.port,
        "/admin/load-model",
        &[&found.bearer()],
        &json!({"model": "tiny"}).to_string(),
    )
    .unwrap();
    assert_eq!(loaded.status, 200, "{}", loaded.text());
    let answer = install(&found, "");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(job["reload_required"], true);
    let progress = request(
        found.port,
        "GET",
        "/admin/load-progress?model=tiny",
        &[&found.bearer()],
    )
    .unwrap();
    assert_eq!(
        progress.json().unwrap()["phase"],
        "ready",
        "{}",
        progress.text()
    );
    finish(home, server, gateway);
}

#[test]
fn s13_42_s13_11_a_failed_install_with_replace_leaves_the_folder_as_it_was() {
    let (home, server, _) = with_github("s13_42_failed_install", |asset, _| {
        asset.digest = Some("wrong".to_owned());
    });
    let install_dir = own(&home).join("llama.cpp");
    fs::create_dir_all(&install_dir).unwrap();
    fs::write(install_dir.join("other.txt"), b"not ours").unwrap();
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "not installing llama.cpp automatically");
    let answer = install(&found, r#"{"backend": "cpu", "replace": true}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let job = ended(&found);
    assert_eq!(job["state"], "error", "{job}");
    assert_eq!(
        job["message"],
        "The install failed; the llama.cpp folder was left as it was."
    );
    assert!(
        job["error"].as_str().is_some_and(|error| !error.is_empty()),
        "{job}"
    );
    let names: Vec<_> = fs::read_dir(&install_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["other.txt"]);
    assert_eq!(builds(&found)["source"], "none");
    finish(home, server, gateway);
}

#[test]
fn s13_42_reload_required_when_a_model_was_loaded_when_the_install_started() {
    // OVERNIGHT-DECISIONS.md 194: unloaded while it runs, still true.
    let (home, server, _) = with_github("s13_42_reload_required", |asset, size| {
        asset.bytes_per_second = Some((size / 3).max(1));
    });
    super::job::settings_with_a_model(&home, "");
    let (gateway, found) = launch_with_path(&home, &server);
    let model = json!({"model": "tiny"}).to_string();
    let loaded = post(found.port, "/admin/load-model", &[&found.bearer()], &model).unwrap();
    assert_eq!(loaded.status, 200, "{}", loaded.text());
    let answer = install(&found, r#"{"backend": "cpu"}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let unloaded = post(
        found.port,
        "/admin/unload-model",
        &[&found.bearer()],
        &model,
    )
    .unwrap();
    assert_eq!(unloaded.status, 200, "{}", unloaded.text());
    assert_eq!(builds(&found)["job"]["state"], "running");
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(job["reload_required"], true, "{job}");
    finish(home, server, gateway);
}
