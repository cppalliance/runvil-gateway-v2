//! The release notes, `GET /admin/llama/release-notes` (S-13.9, S-13.28 to
//! S-13.30), checked from outside: the built Gateway with its own install
//! of release `b12503`, and the fake GitHub listing newer releases.

use gateway_conformance::discovery::{Discovery, start_live};
use gateway_conformance::http::{RawResponse, request};
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome};
use gateway_fakes::FakeServer;
use gateway_fakes::github::{Asset, GithubConfig, Release};
use gateway_fakes::llama;
use gateway_fakes::rule::Rule;
use serde_json::{Value, json};

use super::tests::{
    LIST_PATH, TAG, configure, finish, installed_in, launch, own, requests_for, wait_for_log,
    with_github,
};

/// The newest build release the fake lists.
const NEWEST: &str = "b12506";

/// A release tagged `tag` with notes `body`, published before `NEWEST`.
fn release(tag: &str, body: &str) -> Release {
    Release {
        tag_name: tag.to_owned(),
        body: body.to_owned(),
        ..Release::default()
    }
}

/// The same with a processor build file listed (none on disk), so it can
/// be the latest release (S-13.4).
fn build(tag: &str, body: &str, published_at: &str) -> Release {
    Release {
        assets: vec![Asset {
            name: llama::asset_name(tag, "cpu"),
            ..Asset::default()
        }],
        published_at: published_at.to_owned(),
        ..release(tag, body)
    }
}

/// The fake's releases, newest first: `NEWEST`, a draft, a `v1.0`,
/// `b12504`, the installed `TAG` and an older one; and `rules`.
fn config(rules: Vec<Rule>) -> GithubConfig {
    GithubConfig {
        releases: vec![
            build(
                NEWEST,
                "**server**: add `--x` [PR](https://github.com/ggml-org/llama.cpp/pull/6) <script>alert(1)</script> [elsewhere](https://evil.example/)\n\nmore text",
                "2026-11-20T12:00:00Z",
            ),
            Release {
                draft: true,
                ..release("b12505", "a draft")
            },
            release("v1.0", "not a build release"),
            release("b12504", "vulkan : faster"),
            build(TAG, "the installed one", "2026-11-01T12:00:00Z"),
            release("b12502", "older"),
        ],
        rules,
        ..GithubConfig::default()
    }
}

/// A Gateway with its own install of `TAG`, finding GitHub at the fake
/// serving `github`.
fn start(test: &str, github: &GithubConfig) -> (TestHome, FakeServer, RunningGateway, Discovery) {
    let (home, server, _) = with_github(test, |_, _| {});
    installed_in(&home, &own(&home).join("llama.cpp"));
    configure(&home, github);
    let (gateway, found) = launch(&home, &server);
    wait_for_log(&home, "using llama-server at");
    (home, server, gateway, found)
}

/// `GET /admin/llama/release-notes<query>`.
fn notes(found: &Discovery, query: &str) -> RawResponse {
    request(
        found.port,
        "GET",
        &format!("/admin/llama/release-notes{query}"),
        &[&found.bearer()],
    )
    .unwrap()
}

/// The answer to `query`, checked to be 200 JSON.
fn notes_ok(found: &Discovery, query: &str) -> Value {
    let answer = notes(found, query);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.header("content-type"), Some("application/json"));
    answer.json().unwrap()
}

/// The page of release `tag`.
fn page(tag: &str) -> String {
    format!("https://github.com/ggml-org/llama.cpp/releases/tag/{tag}")
}

#[test]
fn s13_28_s13_29_s13_30_lists_the_changes_since_the_installed_release() {
    let (home, server, gateway, found) = start("s13_28_lists_the_changes", &config(Vec::new()));
    let answer = notes_ok(&found, "");
    assert_eq!(
        answer,
        json!({
            "matched": true,
            "installed_tag": TAG,
            "latest_tag": NEWEST,
            "changes": [
                {
                    // Markup removed; the script stays text; only the
                    // GitHub link is a link (S-13.30).
                    "summary": "server: add --x PR <script>alert(1)</script> elsewhere",
                    "links": [
                        {"label": NEWEST, "url": page(NEWEST)},
                        {"label": "PR", "url": "https://github.com/ggml-org/llama.cpp/pull/6"},
                    ],
                },
                {
                    "summary": "vulkan : faster",
                    "links": [{"label": "b12504", "url": page("b12504")}],
                },
            ],
            "total_changes": 2,
            "truncated": false,
            "release_url": page(NEWEST),
            "error": null,
        })
    );
    // The latest release's lookup and one read of the releases between.
    assert_eq!(requests_for(&home, LIST_PATH).len(), 2);
    // Kept: asked again, and forced at once (at most every 30 seconds),
    // GitHub is not asked.
    assert_eq!(notes_ok(&found, ""), answer);
    assert_eq!(notes_ok(&found, "?force_refresh=TRUE"), answer);
    assert_eq!(requests_for(&home, LIST_PATH).len(), 2);
    finish(home, server, gateway);
}

#[test]
fn s13_28_query_checks_and_defaults() {
    let (home, server, gateway, found) = start("s13_28_query_checks", &config(Vec::new()));
    let refused = |query: &str, message: &str, param: &str| {
        let answer = notes(&found, query);
        assert_eq!(answer.status, 400, "{}", answer.text());
        assert_eq!(
            answer.json().unwrap(),
            json!({"error": {
                "message": message,
                "type": "invalid_request_error",
                "code": "malformed_request",
                "param": param,
            }})
        );
    };
    for bad in ["maybe", "", "2", "truee"] {
        refused(
            &format!("?force_refresh={bad}"),
            "force_refresh: must be true or false",
            "force_refresh",
        );
    }
    let long = "a".repeat(201);
    for name in ["installed_tag", "latest_tag"] {
        refused(
            &format!("?{name}={long}"),
            &format!("{name}: must be at most 200 characters"),
            name,
        );
    }
    // Both tags, the installed one right: the query's newest is used.
    let answer = notes_ok(
        &found,
        &format!("?force_refresh=Y&installed_tag={TAG}&latest_tag=b12504"),
    );
    assert_eq!(answer["latest_tag"], "b12504", "{answer}");
    assert_eq!(answer["total_changes"], 1);
    assert_eq!(answer["release_url"], page("b12504"));
    // The installed tag wrong: the latest release is used.
    let answer = notes_ok(
        &found,
        "?installed_tag=b1&latest_tag=b12504&force_refresh=off",
    );
    assert_eq!(answer["latest_tag"], NEWEST, "{answer}");
    finish(home, server, gateway);

    // A llama-server the Gateway does not manage: the defaults.
    let home = TestHome::new("s13_28_defaults").unwrap();
    let folder = home.root().join("bin");
    installed_in(&home, &folder);
    let command = GatewayCommand::new(&home).env("RUNVIL_LLAMA_SERVER", &folder);
    let (gateway, found) = start_live(&home, command).unwrap();
    wait_for_log(&home, "using llama-server at");
    let defaults = json!({
        "matched": false, "installed_tag": null, "latest_tag": null, "changes": [],
        "total_changes": 0, "truncated": false, "release_url": null, "error": null,
    });
    assert_eq!(notes_ok(&found, ""), defaults);
    assert_eq!(
        notes_ok(&found, &format!("?installed_tag={TAG}&latest_tag=b12504")),
        defaults
    );
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s13_28_up_to_date_answers_the_two_tags_only() {
    let mut github = config(Vec::new());
    github.releases.drain(..4);
    let (home, server, gateway, found) = start("s13_28_up_to_date", &github);
    let answer = notes_ok(&found, "");
    assert_eq!(
        answer,
        json!({
            "matched": false, "installed_tag": TAG, "latest_tag": TAG, "changes": [],
            "total_changes": 0, "truncated": false, "release_url": null, "error": null,
        })
    );
    // Only the latest release's lookup; the releases are not read.
    assert_eq!(requests_for(&home, LIST_PATH).len(), 1);
    finish(home, server, gateway);
}

#[test]
fn s13_28_s13_9_a_rate_limit_hold_answers_without_asking_github() {
    let limit = Rule::new(LIST_PATH, 403, "{}")
        .header("X-RateLimit-Remaining", "0")
        .times(1);
    let (home, server, gateway, found) = start("s13_28_rate_limit_hold", &config(vec![limit]));
    let query = format!("?installed_tag={TAG}&latest_tag=b12504");
    let unavailable = json!({
        "matched": false, "installed_tag": TAG, "latest_tag": "b12504", "changes": [],
        "total_changes": 0, "truncated": false, "release_url": page("b12504"),
        "error": "release_notes_unavailable",
    });
    assert_eq!(notes_ok(&found, &query), unavailable);
    // During the hold, forced or not, GitHub is not asked (S-13.9), by the
    // release notes or the update check.
    assert_eq!(
        notes_ok(&found, &format!("{query}&force_refresh=1")),
        unavailable
    );
    let update = request(found.port, "GET", "/admin/llama/update", &[&found.bearer()]).unwrap();
    let error = update.json().unwrap()["error"].clone();
    assert!(
        error
            .as_str()
            .unwrap_or_default()
            .starts_with("GitHub is rate limiting the Gateway's requests"),
        "{error}"
    );
    assert_eq!(requests_for(&home, LIST_PATH).len(), 1);
    finish(home, server, gateway);
}

#[test]
fn s13_28_a_release_list_over_4_mib_counts_as_no_release() {
    let mut github = config(Vec::new());
    github.releases[3].body = "x".repeat(4 * 1024 * 1024 + 1);
    let (home, server, gateway, found) = start("s13_28_over_4_mib", &github);
    let answer = notes_ok(&found, &format!("?installed_tag={TAG}&latest_tag=b12504"));
    assert_eq!(answer["matched"], false, "{answer}");
    assert_eq!(answer["error"], "release_notes_unavailable");
    assert_eq!(answer["changes"], json!([]));
    finish(home, server, gateway);
}

#[test]
fn s13_28_s3_2_without_the_key_is_refused() {
    // Another computer's 403 is tested inside the Gateway, as for feature
    // 7's other routes: no test listens where another computer could reach.
    let (home, server, gateway, found) = start("s13_28_without_the_key", &config(Vec::new()));
    let answer = request(found.port, "GET", "/admin/llama/release-notes", &[]).unwrap();
    assert_eq!(answer.status, 401, "{}", answer.text());
    assert_eq!(answer.header("www-authenticate"), Some("Bearer"));
    assert_eq!(
        answer.json().unwrap()["error"]["message"],
        "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray."
    );
    assert!(requests_for(&home, LIST_PATH).is_empty());
    finish(home, server, gateway);
}

#[test]
fn s13_28_large_releases_are_read_in_pages_under_4_mib() {
    // Releases with many build files each, as llama.cpp's real ones (about
    // 73 KB each): 100 to a page would be over 4 MiB.
    let release_with_files = |number: u32| {
        let tag = format!("b{number}");
        let assets = (0..150)
            .map(|file| Asset {
                name: format!("llama-{tag}-bin-win-cpu-x64-part-{file:03}-of-many-build-files.zip"),
                ..Asset::default()
            })
            .collect();
        Release {
            tag_name: tag.clone(),
            body: format!("change {number}"),
            assets,
            published_at: if number == 12610 {
                "2026-11-20T12:00:00Z".to_owned()
            } else {
                "2026-11-01T12:00:00Z".to_owned()
            },
            ..Release::default()
        }
    };
    let releases = (12502..=12610).rev().map(release_with_files).collect();
    let github = GithubConfig {
        releases,
        ..GithubConfig::default()
    };
    let (home, server, gateway, found) = start("s13_28_large_releases", &github);
    let answer = notes_ok(&found, "");
    assert_eq!(answer["matched"], true, "{}", answer["error"]);
    assert_eq!(answer["latest_tag"], "b12610");
    assert_eq!(answer["total_changes"], 107);
    assert_eq!(answer["truncated"], true);
    assert_eq!(answer["changes"].as_array().unwrap().len(), 50);
    assert_eq!(answer["changes"][0]["summary"], "change 12610");
    // The latest release's lookup reads 100 to a page, the notes 25.
    let targets: Vec<String> = requests_for(&home, LIST_PATH)
        .iter()
        .map(|request| request.target.clone())
        .collect();
    let notes_pages: Vec<&String> = targets
        .iter()
        .filter(|target| target.contains("per_page=25"))
        .collect();
    assert_eq!(notes_pages.len(), 5, "{targets:?}");
    finish(home, server, gateway);
}
