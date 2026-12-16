//! The llama.cpp job, the update check and loads while there is no program
//! (S-1.4, S-13.9, S-13.22 to S-13.26, S-13.41), checked from outside.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::{post, request};
use gateway_conformance::{GatewayCommand, NO_HF, TestHome};
use gateway_fakes::github::{Asset, GithubConfig, Release};
use gateway_fakes::llama;
use gateway_fakes::rule::Rule;
use serde_json::{Value, json};

use super::tests::{
    BACKGROUND, LIST_PATH, SERVED, TAG, chosen, configure, finish, installed_in, launch, own,
    requests_for, wait_for_log, with_github,
};

/// The update check's answer.
fn update(found: &Discovery, query: &str) -> Value {
    let answer = request(
        found.port,
        "GET",
        &format!("/admin/llama/update{query}"),
        &[&found.bearer()],
    )
    .unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json().unwrap()
}

/// A settings file with one local model, `tiny`, and `local` added to its
/// `[local]` section.
pub(crate) fn settings_with_a_model(home: &TestHome, local: &str) {
    let gguf = home.root().join("gguf").join("tiny.gguf");
    fs::create_dir_all(gguf.parent().unwrap()).unwrap();
    fs::write(&gguf, b"GGUF for the fake").unwrap();
    let settings = settings_path(home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(
        &settings,
        format!(
            "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"job-test-key\"\n\n\
             [hf]\nbase_url = \"{NO_HF}\"\n\n[local]\n{local}\n\n\
             [[local_model]]\nname = \"tiny\"\nsource = \"{}\"\n",
            slashes(&gguf)
        ),
    )
    .unwrap();
}

fn slashes(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

fn load(found: &Discovery) -> gateway_conformance::http::RawResponse {
    post(
        found.port,
        "/admin/load-model",
        &[&found.bearer()],
        &json!({"model": "tiny"}).to_string(),
    )
    .unwrap()
}

/// The job before any job (S-13.26).
fn idle() -> Value {
    json!({
        "state": "idle", "operation": null, "requested_backend": null, "message": null,
        "from_tag": null, "to_tag": null, "reload_required": null, "error": null,
        "progress": null, "phase": null, "started_at": null, "finished_at": null,
    })
}

#[test]
fn s13_26_s13_24_s13_22_s13_23_s13_7_reports_installed_latest_size_and_an_idle_job() {
    let (home, server, zip) = with_github("s13_24_reports_installed_latest", |_, _| {});
    installed_in(&home, &own(&home).join("llama.cpp"));
    let newer = "b12600";
    configure(
        &home,
        &GithubConfig {
            releases: vec![Release {
                tag_name: newer.to_owned(),
                assets: SERVED
                    .iter()
                    .map(|backend| Asset::new(&llama::asset_name(newer, backend), "build.zip"))
                    .collect(),
                ..Release::default()
            }],
            ..GithubConfig::default()
        },
    );
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    let answer = update(&found, "");
    assert_eq!(answer["supported"], true, "{answer}");
    assert_eq!(answer["reason"], Value::Null);
    assert_eq!(answer["source"], "own");
    assert_eq!(answer["release_repo"], "ggml-org/llama.cpp");
    assert_eq!(answer["installed_tag"], TAG);
    assert_eq!(answer["installed_at"], "2026-11-18T08:28:45Z");
    assert_eq!(answer["backend"], "vulkan");
    assert_eq!(answer["latest_tag"], newer);
    assert_eq!(answer["update_available"], true);
    // Installed on 2026-11-18: at least 3 days old, so stale.
    assert!(answer["age_days"].as_i64().unwrap() >= 3, "{answer}");
    assert_eq!(answer["stale"], true);
    assert_eq!(answer["update_size_bytes"], zip.len());
    assert_eq!(answer["error"], Value::Null);
    assert_eq!(answer["job"], idle());
    // Kept for a day: asked once (S-13.23); force_refresh asks again.
    update(&found, "");
    assert_eq!(requests_for(&home, LIST_PATH).len(), 1);
    update(&found, "?force_refresh=true");
    assert_eq!(requests_for(&home, LIST_PATH).len(), 2);
    let wrong = request(
        found.port,
        "GET",
        "/admin/llama/update?force_refresh=yes",
        &[&found.bearer()],
    )
    .unwrap();
    assert_eq!(wrong.status, 400, "{}", wrong.text());
    finish(home, server, gateway);
}

#[test]
fn s13_24_s13_22_unsupported_for_env_config_file_and_none_sources() {
    let home = TestHome::new("s13_24_unsupported_sources").unwrap();
    let folder = home.root().join("bin");
    let program = installed_in(&home, &folder);
    let command = GatewayCommand::new(&home).env("RUNVIL_LLAMA_SERVER", &folder);
    let (gateway, found) = start_live(&home, command).unwrap();
    wait_for_log(&home, "using llama-server at");
    let answer = update(&found, "?force_refresh=true");
    assert_eq!(answer["supported"], false, "{answer}");
    assert_eq!(answer["source"], "env");
    assert_eq!(
        answer["reason"],
        "RUNVIL_LLAMA_SERVER names the llama-server to use; the Gateway only updates its own install"
    );
    for field in ["installed_tag", "latest_tag", "update_size_bytes", "error"] {
        assert_eq!(answer[field], Value::Null, "{field}");
    }
    assert_eq!(answer["update_available"], false);
    assert_eq!(answer["job"], idle());
    gateway.kill().unwrap();

    settings_with_a_model(
        &home,
        &format!("llama_server_path = \"{}\"", slashes(&program)),
    );
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    wait_for_log(&home, "using llama-server at");
    let answer = update(&found, "");
    assert_eq!(answer["source"], "config_file", "{answer}");
    assert_eq!(
        answer["reason"],
        "llama_server_path in gateway.toml names the llama-server to use; the Gateway only updates its own install"
    );
    gateway.kill().unwrap();
    home.remove().unwrap();

    // Nothing found and the automatic install failing: `none`.
    let (home, server, _) = with_github("s13_24_unsupported_none", |asset, _| {
        asset.digest = Some("none".to_owned());
    });
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "the automatic llama.cpp install failed");
    let answer = update(&found, "");
    assert_eq!(answer["source"], "none", "{answer}");
    assert_eq!(answer["supported"], false);
    assert_eq!(
        answer["reason"],
        "the Gateway has no llama.cpp install of its own; install one from the Settings page or with runvil-gateway --install-llama-cpp"
    );
    finish(home, server, gateway);
}

#[test]
fn s13_9_rate_limit_hold_answers_without_asking_github() {
    let (home, server, _) = with_github("s13_9_rate_limit_hold", |_, _| {});
    installed_in(&home, &own(&home).join("llama.cpp"));
    configure(
        &home,
        &GithubConfig {
            rules: vec![Rule::new("/repos/", 403, "{}").header("X-RateLimit-Remaining", "0")],
            ..GithubConfig::default()
        },
    );
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    let first = update(&found, "");
    assert_eq!(
        first["error"],
        "GitHub refused the request (403); it may be rate limiting. Set GH_TOKEN to a GitHub token and try again"
    );
    assert_eq!(first["latest_tag"], Value::Null);
    assert_eq!(first["update_available"], false);
    assert_eq!(first["installed_tag"], TAG);
    let held = update(&found, "?force_refresh=true");
    let error = held["error"].as_str().unwrap();
    assert!(
        error.starts_with("GitHub is rate limiting the Gateway's requests; asking again in ")
            && error.ends_with(" s"),
        "{error}"
    );
    assert_eq!(requests_for(&home, LIST_PATH).len(), 1);
    finish(home, server, gateway);
}

#[test]
fn s13_41_s13_26_loads_during_automatic_install_get_503_model_provisioning() {
    // About six seconds of install download.
    let (home, server, _) = with_github("s13_41_loads_get_provisioning", |asset, size| {
        asset.bytes_per_second = Some((size / 6).max(1));
    });
    settings_with_a_model(&home, "");
    let (gateway, found) = launch(&home, &server);
    let answer = load(&found);
    assert_eq!(answer.status, 503, "{}", answer.text());
    assert_eq!(answer.header("retry-after"), Some("5"));
    assert_eq!(
        answer.json().unwrap(),
        json!({"error": {"message": "llama.cpp is being installed; try again shortly", "type": "server_error", "code": "model_provisioning"}})
    );
    // `phase` is null from the job's start until the install's first
    // step (S-13.26: it follows the install's steps), so wait for it.
    let started = Instant::now();
    let running = loop {
        let job = update(&found, "")["job"].clone();
        if !job["phase"].is_null() || job["state"] != "running" {
            break job;
        }
        assert!(started.elapsed() < BACKGROUND, "{job}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(running["state"], "running", "{running}");
    assert_eq!(running["operation"], "install");
    assert_eq!(running["requested_backend"], "auto");
    assert!(running["started_at"].is_string(), "{running}");
    assert!(running["phase"].is_string(), "{running}");
    let progress = running["progress"].as_f64().unwrap();
    assert!((0.0..1.0).contains(&progress), "{running}");
    let started = Instant::now();
    let job = loop {
        let job = update(&found, "")["job"].clone();
        if job["state"] != "running" {
            break job;
        }
        assert!(started.elapsed() < BACKGROUND, "{job}");
        std::thread::sleep(Duration::from_millis(100));
    };
    let log = wait_for_log(&home, "using llama-server at");
    let backend = chosen(&log);
    assert_eq!(job["state"], "success", "{job}");
    assert_eq!(job["to_tag"], TAG);
    assert_eq!(job["from_tag"], Value::Null);
    assert_eq!(job["reload_required"], false);
    assert_eq!(
        job["message"],
        format!("Installed llama.cpp {TAG} ({backend}).")
    );
    assert_eq!(job["progress"], 1.0);
    assert_eq!(job["error"], Value::Null);
    assert!(job["finished_at"].is_string(), "{job}");
    assert_eq!(update(&found, "")["source"], "own");
    finish(home, server, gateway);
}

#[test]
fn s13_41_s1_4_failed_automatic_install_fails_loads_with_reason() {
    let (home, server, _) = with_github("s13_41_failed_install_fails_loads", |asset, _| {
        asset.digest = Some("none".to_owned());
    });
    settings_with_a_model(&home, "");
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "the automatic llama.cpp install failed");
    let answer = load(&found);
    assert_eq!(answer.status, 502, "{}", answer.text());
    let body = answer.json().unwrap();
    assert_eq!(body["error"]["code"], "model_load_failed");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("model \"tiny\": llama.cpp could not be installed automatically (no published SHA-256 for ")
            && message.ends_with("); install it from the Settings page or with runvil-gateway --install-llama-cpp"),
        "{message}"
    );
    let job = update(&found, "")["job"].clone();
    assert_eq!(job["state"], "error", "{job}");
    assert_eq!(job["operation"], "install");
    assert_eq!(job["message"], "The automatic llama.cpp install failed.");
    assert!(
        job["error"]
            .as_str()
            .unwrap()
            .starts_with("no published SHA-256 for "),
        "{job}"
    );
    assert!(job["finished_at"].is_string(), "{job}");
    finish(home, server, gateway);
}

#[test]
fn s1_4_load_route_without_program_fails_with_reason() {
    let home = TestHome::new("s1_4_load_route_without_program").unwrap();
    settings_with_a_model(&home, "");
    let missing = home.root().join("missing");
    let command = GatewayCommand::new(&home).env("RUNVIL_LLAMA_SERVER", &missing);
    let (gateway, found) = start_live(&home, command).unwrap();
    wait_for_log(&home, "no llama-server found (");
    let answer = load(&found);
    assert_eq!(answer.status, 502, "{}", answer.text());
    let body = answer.json().unwrap();
    assert_eq!(body["error"]["code"], "model_load_failed");
    assert_eq!(
        body["error"]["message"],
        format!(
            "model \"tiny\": RUNVIL_LLAMA_SERVER is set to {} but no llama-server is there",
            missing.display()
        )
    );
    gateway.kill().unwrap();
    home.remove().unwrap();
}
