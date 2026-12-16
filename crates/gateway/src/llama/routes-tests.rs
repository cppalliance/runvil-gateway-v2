use super::Options;
use super::llama_options;
use super::managed_only;
use crate::llama::extra_args::MANAGED;
use crate::llama::help::Help;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
/// A help in llama-server's layout, without `--kv-unified`.
const HELP: &str = "\
-c,    --ctx-size N                     size of the prompt context
--metrics                               enable the metrics endpoint
--old N                                 argument has been removed
";

fn answer_of(help: &Help) -> Value {
    serde_json::to_value(Options::of(help)).unwrap()
}

fn sorted_managed() -> Vec<&'static str> {
    let mut managed = MANAGED.to_vec();
    managed.sort_unstable();
    managed
}

#[test]
fn s11_14_the_answer_lists_what_the_help_gives() {
    let answer = answer_of(&Help::parse(HELP));
    let (max_bytes, budget) = if cfg!(windows) {
        (24_576, 24_575)
    } else {
        (32_768, 0)
    };
    assert_eq!(
        answer,
        json!({
            "flags": {
                "-c": "size of the prompt context",
                "--ctx-size": "size of the prompt context",
                "--metrics": "enable the metrics endpoint",
            },
            "managed": sorted_managed(),
            "switch_flags": ["--metrics"],
            "max_bytes": max_bytes,
            "windows_command_budget": budget,
            "default_parallel_slots": 1,
            "parallel_slots_clamped": true,
            "probe_ok": true,
        })
    );
    let with_unified = answer_of(&Help::parse("--kv-unified    one buffer\n"));
    assert_eq!(with_unified["default_parallel_slots"], 4);
    assert_eq!(with_unified["parallel_slots_clamped"], false);
}

#[test]
fn s11_14_an_unread_help_answers_unverified() {
    let answer = answer_of(&Help::unread());
    assert_eq!(answer["flags"], json!({}));
    assert_eq!(answer["switch_flags"], json!([]));
    assert_eq!(answer["managed"], json!(sorted_managed()));
    assert_eq!(answer["default_parallel_slots"], 4);
    assert_eq!(answer["parallel_slots_clamped"], false);
    assert_eq!(answer["probe_ok"], false);
}

#[test]
fn s11_14_managed_only_takes_only_its_words() {
    for (query, expected) in [
        ("", false),
        ("other=1", false),
        ("managed_only=true", true),
        ("managed_only=1", true),
        ("managed_only=yes", true),
        ("managed_only=on", true),
        ("managed_only=false", false),
        ("managed_only=0", false),
        ("managed_only=no", false),
        ("managed_only=off", false),
        ("x=1&managed_only=%74rue", true),
    ] {
        assert_eq!(managed_only(query).unwrap(), expected, "{query}");
    }
    for query in [
        "managed_only",
        "managed_only=",
        "managed_only=maybe",
        "managed_only=t",
        "managed_only=TRUE",
        "managed_only=%FF",
    ] {
        let error = managed_only(query).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(error.object()["code"], "malformed_request", "{query}");
        assert_eq!(error.object()["param"], "managed_only", "{query}");
    }
}

/// `GET /admin/llama/options` with `query`, through the route, as JSON.
async fn asked(gate: &Arc<crate::http::AppState>, query: &str) -> (StatusCode, Value) {
    let request = Request::get(format!("/admin/llama/options{query}"))
        .body(Body::empty())
        .unwrap();
    let answer = llama_options(Arc::clone(gate), request).await;
    let status = answer.status();
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn s11_14_the_route_never_fails_because_of_the_model_server() {
    let gate = Arc::new(crate::http::tests::gate(false));
    // Start-up has not looked for the program yet, found none, or found
    // one that cannot be started.
    let (status, answer) = asked(&gate, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["probe_ok"], false);
    gate.loads.program_found(Err("no llama-server".to_owned()));
    let (status, answer) = asked(&gate, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["probe_ok"], false);
    let missing = std::env::temp_dir().join("rgw-no-such-dir-s11-14/llama-server.exe");
    gate.loads.program_found(Ok(PathBuf::from(&missing)));
    let (status, answer) = asked(&gate, "?managed_only=false").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["probe_ok"], false);
    assert_eq!(answer["flags"], json!({}));
    let (status, answer) = asked(&gate, "?managed_only=yes").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["probe_ok"], false);
    assert_eq!(answer["managed"], json!(sorted_managed()));
    let (status, answer) = asked(&gate, "?managed_only=maybe").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"]["code"], "malformed_request");
}
