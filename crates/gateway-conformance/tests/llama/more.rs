//! The install's progress in the stream and status (C-7.4, S-13.41), and a
//! program named by `RUNVIL_LLAMA_SERVER` or found on `PATH` (S-1.4,
//! S-13.1), and the download trusting only GitHub (S-13.3, the owner's
//! decision 620).

use std::ffi::OsString;
use std::time::Instant;

use gateway_conformance::discovery::start_live;
use gateway_conformance::events::EventStream;
use gateway_conformance::http::request;
use gateway_conformance::{GatewayCommand, TestHome, gateway_environment};
use gateway_fakes::github::{self, GithubConfig};
use gateway_fakes::rule::Rule;
use gateway_fakes::sha256_hex;
use serde_json::{Value, json};

use super::tests::{
    BACKGROUND, DOWNLOADS, LIST_PATH, SERVED, TAG, asset_name, configure, downloads, finish,
    github_root, installed_in, launch, own, wait_for_log, with_github,
};

/// The JSON of a `data:` block.
fn data(block: &str) -> Value {
    let json = block
        .strip_prefix("data: ")
        .unwrap_or_else(|| panic!("not a data block: {block:?}"));
    serde_json::from_str(json).unwrap()
}

/// The download percentage in `text`, if it is the downloading text.
fn downloading(text: &str) -> Option<u64> {
    let rest = text.strip_prefix(&format!("Installing llama.cpp {TAG} ("))?;
    let (backend, rest) = rest.split_once(" build): ")?;
    assert!(SERVED.contains(&backend), "{text}");
    rest.strip_suffix('%')?.parse().ok()
}

#[test]
fn c7_4_s13_41_the_download_progress_is_shown_in_the_stream_and_status() {
    // About four seconds of download, so changes come slower than they
    // are read.
    let (home, server, _) = with_github("c7_4_s13_41_download_progress", |asset, size| {
        asset.bytes_per_second = Some((size / 4).max(1));
    });
    let (gateway, found) = launch(&home, &server);
    let mut events = EventStream::open(found.port, "/admin/progress", &[&found.bearer()]).unwrap();
    let mut seen: Vec<Value> = Vec::new();
    let mut status_checked = false;
    let started = Instant::now();
    loop {
        assert!(started.elapsed() < BACKGROUND, "{seen:?}");
        let Some(block) = events.next_block(BACKGROUND).unwrap() else {
            panic!("the stream ended: {seen:?}");
        };
        if block.starts_with(':') {
            continue;
        }
        let event = data(&block);
        let text = event["text"].as_str().unwrap().to_owned();
        if !status_checked && downloading(&text).is_some_and(|percent| percent < 50) {
            let status = request(found.port, "GET", "/admin/status", &[&found.bearer()]).unwrap();
            let progress = &status.json().unwrap()["progress"];
            assert_eq!(progress["busy"], true, "{progress}");
            let now = progress["text"].as_str().unwrap();
            assert!(
                downloading(now).is_some() || now.starts_with("Installing llama.cpp"),
                "{now}"
            );
            status_checked = true;
        }
        let idle_after_busy = event == json!({"busy": false, "text": ""})
            && seen.iter().any(|earlier| earlier["busy"] == true);
        seen.push(event);
        if idle_after_busy {
            break;
        }
    }
    assert!(status_checked, "no early download event: {seen:?}");
    // One event per change: no event repeats the one before it.
    for pair in seen.windows(2) {
        assert_ne!(pair[0], pair[1], "{seen:?}");
    }
    let busy: Vec<&str> = seen
        .iter()
        .filter(|event| event["busy"] == true)
        .map(|event| event["text"].as_str().unwrap())
        .collect();
    let percents: Vec<u64> = busy.iter().filter_map(|text| downloading(text)).collect();
    assert!(percents.len() >= 3, "{busy:?}");
    assert!(
        percents.windows(2).all(|pair| pair[0] < pair[1]),
        "{busy:?}"
    );
    for text in busy.iter().filter(|text| downloading(text).is_none()) {
        let phase = text
            .strip_prefix(&format!("Installing llama.cpp {TAG}: "))
            .unwrap_or_else(|| panic!("{text}"));
        assert!(
            [
                "unpacking",
                "trying the new llama-server",
                "switching to the new build"
            ]
            .contains(&phase),
            "{text}"
        );
    }
    wait_for_log(&home, "using llama-server at");
    gateway.kill().unwrap();
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn s1_4_s13_1_a_program_named_by_the_variable_is_used_without_installing() {
    let home = TestHome::new("s1_4_s13_1_named_by_the_variable").unwrap();
    let folder = home.root().join("bin");
    let program = installed_in(&home, &folder);
    let command = GatewayCommand::new(&home).env("RUNVIL_LLAMA_SERVER", &folder);
    let (gateway, _) = start_live(&home, command).unwrap();
    let log = wait_for_log(&home, "using llama-server at");
    assert!(
        log.contains(&format!("using llama-server at {}", program.display())),
        "{log}"
    );
    assert!(!log.contains("installing llama.cpp"), "{log}");
    gateway.kill().unwrap();

    // Naming nothing is an error, with no fallback and no install.
    let missing = home.root().join("missing");
    let command = GatewayCommand::new(&home).env("RUNVIL_LLAMA_SERVER", &missing);
    let (gateway, found) = start_live(&home, command).unwrap();
    let log = wait_for_log(&home, "no llama-server found (");
    assert!(
        log.contains(&format!(
            "no llama-server found (RUNVIL_LLAMA_SERVER is set to {} but no llama-server is there); local models are unavailable",
            missing.display()
        )),
        "{log}"
    );
    assert!(!log.contains("installing llama.cpp"), "{log}");
    assert!(!own(&home).join("llama.cpp").exists());
    assert_eq!(
        request(found.port, "GET", "/health", &[]).unwrap().status,
        200
    );
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_1_a_program_on_path_is_used_without_installing() {
    let home = TestHome::new("s13_1_on_path").unwrap();
    let folder = home.root().join("on-path");
    let program = installed_in(&home, &folder);
    let system = gateway_environment(&home)
        .into_iter()
        .find(|(name, _)| name == "PATH")
        .map_or_else(OsString::new, |(_, value)| value);
    let path =
        std::env::join_paths(std::iter::once(folder.clone()).chain(std::env::split_paths(&system)))
            .unwrap();
    let command = GatewayCommand::new(&home).env("PATH", path);
    let (gateway, _) = start_live(&home, command).unwrap();
    let log = wait_for_log(&home, "using llama-server at");
    assert!(
        log.contains(&format!("using llama-server at {}", program.display())),
        "{log}"
    );
    assert!(!log.contains("installing llama.cpp"), "{log}");
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_12_a_download_longer_than_github_lists_is_stopped() {
    let (home, server, archive) = with_github("s13_12_longer_than_listed", |asset, size| {
        asset.size = Some(size / 2);
    });
    let listed = archive.len() / 2;
    let (gateway, _) = launch(&home, &server);
    let log = wait_for_log(&home, "the automatic llama.cpp install failed");
    assert!(
        log.contains(&format!("is longer than the {listed} bytes GitHub lists")),
        "{log}"
    );
    for folder in ["llama.cpp", "llama.cpp.download", "llama.cpp.staging"] {
        assert!(!own(&home).join(folder).exists(), "{folder}");
    }
    gateway.kill().unwrap();
    server.stop().unwrap();
    home.remove().unwrap();
}

#[test]
fn a_gateway_that_could_reach_a_github_off_this_computer_is_never_started() {
    let home = TestHome::new("github_off_this_computer").unwrap();
    for api in [
        "",
        "https://api.github.com",
        "http://192.168.1.20:8080",
        "http://example.com",
        "http://127.0.0.1.example.com",
    ] {
        let command = GatewayCommand::new(&home).env("RUNVIL_GITHUB_API_URL", api);
        let refused = command.spawn().map(|_| ()).unwrap_err();
        assert!(
            refused.to_string().contains("RUNVIL_GITHUB_API_URL"),
            "{api}: {refused}"
        );
    }
    assert!(!home.home().join(".runvil").exists(), "a Gateway started");
    for api in [
        "http://127.0.0.1:0",
        "http://localhost:5",
        "http://[::1]:5/x",
    ] {
        assert!(gateway_conformance::github_is_local(api), "{api}");
    }
    home.remove().unwrap();
}

/// A test Gateway never sends its requests to GitHub through a proxy, not
/// even one the environment names: tests never use the computer's proxy
/// settings (spec R-42). Here the proxy is a
/// listener on this computer that must see no connection.
#[test]
fn a_test_gateway_never_sends_github_requests_through_a_proxy() {
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    let (home, server, _) = with_github("never_through_a_proxy", |_, _| {});
    let mut command = GatewayCommand::new(&home).env("RUNVIL_GITHUB_API_URL", server.url());
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        command = command.env(name, &address);
    }
    let (gateway, _) = start_live(&home, command).unwrap();
    let log = wait_for_log(&home, &format!("installed llama.cpp {TAG} ("));
    assert!(
        proxy.accept().is_err(),
        "a request went to the proxy:\n{log}"
    );
    finish(home, server, gateway);
}

/// The fake GitHub's settings as [`with_github`] wrote them.
fn github_config(home: &TestHome) -> GithubConfig {
    let file = github_root(home).join(github::CONFIG_FILE);
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

/// Waits for the automatic install to fail; its log then. No install and
/// no working folder is left.
fn install_failed(home: &TestHome) -> String {
    let log = wait_for_log(home, "the automatic llama.cpp install failed");
    for folder in ["llama.cpp", "llama.cpp.download", "llama.cpp.staging"] {
        assert!(!own(home).join(folder).exists(), "{folder}");
    }
    log
}

/// S-13.3 (the owner's decision 620): a release listing its build files at
/// an address that is not GitHub's (here a look-alike name) gets nothing
/// downloaded from there and no install.
#[test]
fn s13_3_d620_a_build_file_listed_off_github_is_never_fetched() {
    let (home, server, zip) = with_github("s13_3_listed_off_github", |_, _| {});
    let assets: Vec<Value> = SERVED
        .iter()
        .map(|backend| {
            json!({
                "name": asset_name(backend),
                "size": zip.len(),
                "digest": format!("sha256:{}", sha256_hex(&zip)),
                "browser_download_url": format!("https://github.com.example/{}", asset_name(backend)),
            })
        })
        .collect();
    let list = json!([{
        "tag_name": TAG,
        "draft": false,
        "prerelease": true,
        "published_at": "2026-11-01T12:00:00Z",
        "assets": assets,
    }]);
    configure(
        &home,
        &GithubConfig {
            rules: vec![
                Rule::new(LIST_PATH, 200, &list.to_string())
                    .header("Content-Type", "application/json"),
            ],
            ..GithubConfig::default()
        },
    );
    let (gateway, _) = launch(&home, &server);
    let log = install_failed(&home);
    assert!(
        log.contains("at https://github.com.example/")
            && log.contains("which is not one of GitHub's addresses"),
        "{log}"
    );
    finish(home, server, gateway);
}

/// S-13.3 (decision 620): a build file sent on by a redirect to an address
/// that is not GitHub's is never fetched from there.
#[test]
fn s13_3_d620_a_redirect_away_from_github_is_not_followed() {
    let (home, server, _) = with_github("s13_3_redirect_away", |_, _| {});
    let mut config = github_config(&home);
    config.rules =
        vec![Rule::new(DOWNLOADS, 302, "").header("Location", "http://example.invalid/build.zip")];
    configure(&home, &config);
    let (gateway, _) = launch(&home, &server);
    let log = install_failed(&home);
    assert!(
        log.contains(
            "a redirect to http://example.invalid/build.zip, which is not one of GitHub's addresses"
        ),
        "{log}"
    );
    finish(home, server, gateway);
}

/// Decision 620: at most 5 redirects are followed for one request; a
/// loop of redirects ends the install.
#[test]
fn s13_3_d620_at_most_five_redirects_are_followed() {
    let (home, server, _) = with_github("s13_3_redirect_loop", |_, _| {});
    let mut config = github_config(&home);
    let again = format!("{}{DOWNLOADS}{TAG}/again.zip", server.url());
    config.rules = vec![Rule::new(DOWNLOADS, 302, "").header("Location", &again)];
    configure(&home, &config);
    let (gateway, _) = launch(&home, &server);
    let log = install_failed(&home);
    assert!(log.contains("too many redirects"), "{log}");
    // The first request and the 5 redirects followed.
    assert_eq!(downloads(&home).len(), 6, "{log}");
    finish(home, server, gateway);
}
