//! Updating llama.cpp while the Gateway runs (S-13.10, S-13.19, S-13.20,
//! S-13.23, S-13.25, S-13.27, S-13.41), checked from outside.

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use gateway_conformance::discovery::{Discovery, start_live};
use gateway_conformance::http::{RawResponse, post, request};
use gateway_conformance::{GatewayCommand, TestHome};
use gateway_fakes::github::{Asset, GithubConfig, Release};
use gateway_fakes::llama::{self, Control, Hold, Reply, Start};
use serde_json::{Value, json};

use super::job::settings_with_a_model;
use super::tests::{
    BACKGROUND, SERVED, TAG, configure, downloads, finish, installed_in, launch, log, own, state,
    wait_for_log, with_github,
};

/// The newer release the fake GitHub also serves.
pub(super) const NEWER: &str = "b12600";

/// Has the fake GitHub serve release `TAG` and the newer `NEWER`, both with
/// the Vulkan and processor builds of the fake llama-server; `asset`
/// adjusts each of `NEWER`'s files.
pub(super) fn with_newer(home: &TestHome, asset: impl Fn(&mut Asset)) {
    let files = |tag: &str, adjust: bool| {
        SERVED
            .iter()
            .map(|backend| {
                let name = llama::asset_name(tag, backend);
                let mut file = Asset::new(&name, "build.zip");
                if adjust {
                    asset(&mut file);
                }
                file
            })
            .collect()
    };
    configure(
        home,
        &GithubConfig {
            releases: vec![
                Release {
                    tag_name: NEWER.to_owned(),
                    published_at: "2026-11-20T12:00:00Z".to_owned(),
                    assets: files(NEWER, true),
                    ..Release::default()
                },
                Release {
                    tag_name: TAG.to_owned(),
                    assets: files(TAG, false),
                    ..Release::default()
                },
            ],
            ..GithubConfig::default()
        },
    );
}

/// `POST /admin/llama/update` with `body`.
pub(super) fn update(found: &Discovery, body: &str) -> RawResponse {
    post(found.port, "/admin/llama/update", &[&found.bearer()], body).unwrap()
}

/// `POST /admin/load-model` for `tiny`.
pub(super) fn load(found: &Discovery) -> RawResponse {
    let body = json!({"model": "tiny"}).to_string();
    post(found.port, "/admin/load-model", &[&found.bearer()], &body).unwrap()
}

/// `tiny`'s load phase (S-10.22).
pub(super) fn phase(found: &Discovery) -> Value {
    let answer = request(
        found.port,
        "GET",
        "/admin/load-progress?model=tiny",
        &[&found.bearer()],
    )
    .unwrap();
    answer.json().unwrap()["phase"].clone()
}

/// The job, from the update check.
pub(super) fn job(found: &Discovery) -> Value {
    let answer = request(found.port, "GET", "/admin/llama/update", &[&found.bearer()]).unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json().unwrap()["job"].clone()
}

/// Waits until the llama.cpp job no longer runs; the job then.
pub(super) fn ended(found: &Discovery) -> Value {
    let started = Instant::now();
    loop {
        let job = job(found);
        if job["state"] != "running" {
            return job;
        }
        assert!(started.elapsed() < BACKGROUND, "{job}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// The install record of the Gateway's own llama.cpp.
pub(super) fn record(home: &TestHome) -> Value {
    let path = own(home).join("llama.cpp").join("runvil-llama.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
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

#[test]
fn s13_25_s13_1_s13_19_s13_20_s13_23_update_unloads_installs_and_says_reload() {
    let (home, server, _) = with_github("s13_25_update_unloads_installs", |_, _| {});
    with_newer(&home, |_| {});
    settings_with_a_model(&home, "");
    let folder = own(&home).join("llama.cpp");
    installed_in(&home, &folder);
    // An old record, without a remembered choice, of the processor build:
    // it counts as a choice of that build (S-13.20).
    let old = json!({
        "tag": TAG, "backend": "cpu", "asset": llama::asset_name(TAG, "cpu"),
        "sha256": "0".repeat(64), "size_bytes": 1, "binary": llama::program_name(),
        "installed_at": "2026-11-18T08:28:45Z",
    });
    fs::write(folder.join("runvil-llama.json"), old.to_string()).unwrap();
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    let loaded = load(&found);
    assert_eq!(loaded.status, 200, "{}", loaded.text());
    let answer = update(&found, "");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json().unwrap();
    assert_eq!(body["started"], true, "{body}");
    assert_eq!(body["job"]["operation"], "update");
    assert_eq!(body["job"]["requested_backend"], Value::Null);
    assert_eq!(body["job"]["from_tag"], TAG);
    // Answered once every local model was unloaded.
    assert_eq!(phase(&found), "unloaded");
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(job["to_tag"], NEWER);
    assert_eq!(job["reload_required"], true);
    assert_eq!(job["progress"], 1.0);
    assert_eq!(
        job["message"],
        format!("Updated llama.cpp from {TAG} to {NEWER} (cpu). Reload your model to use it.")
    );
    assert!(job["finished_at"].is_string(), "{job}");
    let installed = record(&home);
    assert_eq!(installed["tag"], NEWER, "{installed}");
    assert_eq!(installed["backend"], "cpu");
    assert_eq!(installed["backend_choice"], "cpu");
    assert_eq!(downloads(&home).len(), 1);
    // The program was looked for again (S-13.1).
    let program = own(&home).join("llama.cpp").join(llama::program_name());
    let using = format!("using llama-server at {}", program.display());
    assert_eq!(log(&home).matches(&using).count(), 2, "{}", log(&home));
    // Models load with the new build the next time they are needed.
    let again = load(&found);
    assert_eq!(again.status, 200, "{}", again.text());
    // The kept latest release was dropped and asked again: up to date.
    let check = request(found.port, "GET", "/admin/llama/update", &[&found.bearer()])
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(check["installed_tag"], NEWER, "{check}");
    assert_eq!(check["latest_tag"], NEWER, "{check}");
    assert_eq!(check["update_available"], false, "{check}");
    finish(home, server, gateway);
}

#[test]
fn s13_25_refusals_in_order() {
    let (home, server, _) = with_github("s13_25_refusals_in_order", |_, _| {});
    let folder = home.root().join("bin");
    installed_in(&home, &folder);
    let command = GatewayCommand::new(&home)
        .env("RUNVIL_GITHUB_API_URL", server.url())
        .env("RUNVIL_LLAMA_SERVER", &folder);
    let (gateway, found) = start_live(&home, command).unwrap();
    wait_for_log(&home, "using llama-server at");
    // The body's refusals come first, another key before an unknown
    // backend.
    for wrong in [
        r#"{"replace": true}"#,
        r#"{"backend": "gpu", "other": 1}"#,
        r#"{"force": "yes"}"#,
        r#"{"confirm_large": 1}"#,
        r#"{"backend": 5}"#,
        "[]",
        "{",
    ] {
        let answer = update(&found, wrong);
        refused(&answer, 400, "malformed_request", None);
        assert!(
            !answer.text().contains("unknown llama.cpp backend"),
            "{wrong}"
        );
    }
    refused(
        &update(&found, r#"{"backend": "gpu"}"#),
        400,
        "malformed_request",
        Some(
            "unknown llama.cpp backend \"gpu\"; choose one of auto, cpu, cuda, rocm, vulkan, metal",
        ),
    );
    // Then the source (S-13.22).
    refused(
        &update(&found, r#"{"force": true}"#),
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
fn s13_25_s13_27_force_cuts_replies_off_and_loads_wait_for_the_update() {
    // About three seconds of download, to catch the update running.
    let (home, server, zip) = with_github("s13_25_force_cuts_replies_off", |_, _| {});
    let size = u64::try_from(zip.len()).unwrap();
    with_newer(&home, |asset| {
        asset.bytes_per_second = Some((size / 3).max(1));
    });
    settings_with_a_model(&home, "");
    installed_in(&home, &own(&home).join("llama.cpp"));
    let control = Control::every_start(Start {
        reply: Reply {
            hold: Some(Hold::BeforeHeaders),
            ..Reply::default()
        },
        ..Start::default()
    });
    llama::write_control(&state(&home), &control).unwrap();
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    assert_eq!(load(&found).status, 200);
    let caller = found.clone();
    let chat = thread::spawn(move || {
        let body = json!({"model": "tiny", "messages": [{"role": "user", "content": "hi"}]});
        post(
            caller.port,
            "/v1/chat/completions",
            &[&caller.bearer()],
            &body.to_string(),
        )
        .map(|answer| answer.status)
    });
    let started = Instant::now();
    while !llama::requests(&state(&home))
        .unwrap_or_default()
        .iter()
        .any(|request| request.path() == "/v1/chat/completions")
    {
        assert!(started.elapsed() < BACKGROUND, "the chat never arrived");
        thread::sleep(Duration::from_millis(50));
    }
    // A reply in progress: refused without force, and nothing starts.
    refused(
        &update(&found, "{}"),
        409,
        "model_busy",
        Some("1 request(s) are being answered; wait, or update with force (which cuts them off)"),
    );
    assert_eq!(job(&found)["state"], "idle");
    // With force the reply is cut off.
    let answer = update(&found, r#"{"force": true, "backend": "cpu"}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json().unwrap()["job"]["requested_backend"], "cpu");
    let cut = chat.join().unwrap();
    assert!(!matches!(cut, Ok(200)), "{cut:?}");
    // While it runs: loads are refused (S-13.27), as are an update and a
    // switch (one job at a time).
    let refusal = load(&found);
    assert_eq!(refusal.status, 503, "{}", refusal.text());
    assert_eq!(refusal.header("retry-after"), Some("5"));
    let error = refusal.json().unwrap()["error"].clone();
    assert_eq!(
        error,
        json!({"message": "llama.cpp is being updated; try again shortly", "type": "server_error", "code": "model_busy"})
    );
    refused(
        &update(&found, r#"{"force": true}"#),
        409,
        "llama_update_running",
        Some("llama.cpp is already being updated"),
    );
    let switch = post(
        found.port,
        "/admin/llama/backend",
        &[&found.bearer()],
        r#"{"backend": "cpu"}"#,
    )
    .unwrap();
    assert_eq!(switch.status, 200, "{}", switch.text());
    let switch = switch.json().unwrap();
    assert_eq!(switch["started"], false, "{switch}");
    assert_eq!(switch["reason"], "llama_switch_running");
    assert_eq!(switch["job"]["operation"], "update");
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    // Allowed again once it ended.
    let again = load(&found);
    assert_eq!(again.status, 200, "{}", again.text());
    finish(home, server, gateway);
}

#[test]
fn s13_25_s13_10_failed_update_keeps_build_and_allows_loads() {
    let (home, server, _) = with_github("s13_25_failed_update_keeps_build", |_, _| {});
    with_newer(&home, |asset| asset.size = Some(2_000_000_000));
    settings_with_a_model(&home, "");
    installed_in(&home, &own(&home).join("llama.cpp"));
    let before = record(&home);
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    let answer = update(&found, r#"{"backend": "cpu"}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let job = ended(&found);
    assert_eq!(job["state"], "error", "{job}");
    assert_eq!(
        job["message"],
        "The update failed; the installed build was kept."
    );
    assert_eq!(
        job["error"],
        "the cpu build is 2.0 GB, over the 1 GB limit; ask again with confirm_large to download it"
    );
    assert!(job["finished_at"].is_string(), "{job}");
    assert!(downloads(&home).is_empty());
    assert_eq!(record(&home), before);
    // Loads are allowed again, with the build that was kept.
    let loaded = load(&found);
    assert_eq!(loaded.status, 200, "{}", loaded.text());
    // With `confirm_large` it downloads and installs.
    let answer = update(
        &found,
        r#"{"backend": "cpu", "confirm_large": true, "force": true}"#,
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let job = ended(&found);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(record(&home)["tag"], NEWER);
    finish(home, server, gateway);
}
