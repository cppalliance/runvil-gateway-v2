//! Counting a chat's tokens through the real route table (S-4.5, S-5.8's
//! first check, S-6.13's counting part, S-9.11's row).

use super::fake_server::Answer;
use super::fake_server::Log;
use super::fake_server::asked;
use super::fake_server::closed_port;
use super::fake_server::error;
use super::fake_server::gate_with;
use super::fake_server::json_reply;
use super::fake_server::model_server;
use super::fake_server::slow_server;
use super::fake_server::text;
use crate::http::tests::call;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::fmt::Write as _;
use std::sync::Arc;
const ROUTE: &str = "/v1/chat/completions/count_tokens";

/// A model server as llama-server counts: `/apply-template` writes each
/// message as `<role>:<content>;` and fails without a user message;
/// `/tokenize` gives one token per character, plus one with
/// `add_special`.
fn tokenizer() -> Answer {
    Arc::new(|_, path, body| match path {
        "/apply-template" => {
            let messages = body["messages"].as_array().cloned().unwrap_or_default();
            if !messages.iter().any(|message| message["role"] == "user") {
                return json_reply(
                    500,
                    &json!({"error": {"code": 500, "message": "No user query found in messages.", "type": "server_error"}}),
                );
            }
            let mut prompt = String::new();
            for message in &messages {
                let role = message["role"].as_str().unwrap_or_default();
                let content = message["content"].as_str().unwrap_or_default();
                write!(prompt, "{role}:{content};").unwrap();
            }
            json_reply(200, &json!({"prompt": prompt}))
        }
        "/tokenize" => {
            let content = body["content"].as_str().unwrap_or_default();
            let special = usize::from(body["add_special"] == true);
            let tokens: Vec<usize> = (0..content.chars().count() + special).collect();
            json_reply(200, &json!({"tokens": tokens}))
        }
        _ => json_reply(404, &json!({"error": {"message": "File Not Found"}})),
    })
}

/// The bodies of the requests to `path`.
fn bodies(log: &Log, path: &str) -> Vec<Value> {
    log.lock()
        .unwrap()
        .iter()
        .filter(|seen| seen.target == path)
        .map(super::fake_server::Seen::json)
        .collect()
}

/// Counts `body` (with the key when `key`).
async fn count(
    gate: &Arc<crate::http::AppState>,
    body: &Value,
    key: bool,
) -> axum::response::Response {
    call(gate, asked("POST", ROUTE, Some(&body.to_string()), key)).await
}

#[tokio::test]
async fn s4_5_s6_13_a_chat_is_counted_by_its_template_then_its_tokenizer() {
    let (port, log) = model_server(tokenizer()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = json!({
        "model": "m",
        "messages": [
            {"role": "developer", "content": "Be brief."},
            {"role": "user", "content": "Hi"},
        ],
        "tools": [{"function": {"name": "f"}}, {"type": "function", "function": {"name": "g"}}],
        "tool_choice": "auto",
        "parallel_tool_calls": false,
        "response_format": null,
        "chat_template_kwargs": {"enable_thinking": false},
        "enable_thinking": true,
        "temperature": 0.5,
        "stream": true,
    });
    // Keyless from this computer too (S-3.2).
    let answer = count(&gate, &body, false).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let counted: Value = serde_json::from_str(&text(answer).await).unwrap();
    let prompt = "system:Be brief.;user:Hi;";
    assert_eq!(
        counted,
        json!({"input_tokens": prompt.chars().count() + 1, "model": "m"})
    );
    assert_eq!(
        bodies(&log, "/apply-template"),
        [json!({
            "messages": [
                {"role": "system", "content": "Be brief."},
                {"role": "user", "content": "Hi"},
            ],
            "tools": [
                {"function": {"name": "f"}, "type": "function"},
                {"type": "function", "function": {"name": "g"}},
            ],
            "tool_choice": "auto",
            "parallel_tool_calls": false,
            "chat_template_kwargs": {"enable_thinking": false},
        })]
    );
    assert_eq!(
        bodies(&log, "/tokenize"),
        [json!({"content": prompt, "add_special": true})]
    );
    let seen = log.lock().unwrap().clone();
    assert!(seen.iter().all(|one| one.cookie.is_none()));
    // Counting takes no request slot and is over once answered.
    assert_eq!(gate.models.answering(), 0);
    // Token counts are not recorded (S-21.14).
    assert!(gate.monitor.entries().is_empty());
}

#[tokio::test]
async fn s4_5_a_template_that_fails_without_a_user_turn_is_tried_once_more() {
    let (port, log) = model_server(tokenizer()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let alone = json!({"messages": [{"role": "assistant", "content": "Hello"}]});
    let answer = count(&gate, &alone, true).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let applied = bodies(&log, "/apply-template");
    assert_eq!(applied.len(), 2);
    assert_eq!(
        applied[1]["messages"],
        json!([{"role": "user", "content": ""}, {"role": "assistant", "content": "Hello"}])
    );
    let tools = json!({"messages": [], "tools": [{"type": "function", "function": {"name": "f"}}]});
    let answer = count(&gate, &tools, true).await;
    assert_eq!(answer.status(), StatusCode::OK);
    // Any other conversation is not tried again.
    let system = json!({"messages": [{"role": "system", "content": "S"}]});
    let answer = count(&gate, &system, true).await;
    assert_eq!(
        error(answer).await,
        (
            502,
            "token_count_failed".to_owned(),
            "Unable to count tokens with the loaded model tokenizer.".to_owned()
        )
    );
    assert_eq!(bodies(&log, "/apply-template").len(), 5);
}

#[tokio::test]
async fn s4_5_s5_8_broken_requests_are_refused_before_anything_is_asked() {
    let (port, log) = model_server(tokenizer()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let malformed = [
        (
            json!({"model": 1, "messages": []}),
            "`model` must be a string",
        ),
        (json!({}), "`messages` is required and must be a list"),
        (
            json!({"messages": {"role": "user"}}),
            "`messages` is required and must be a list",
        ),
        (
            json!({"messages": ["hi"]}),
            "each message must be an object",
        ),
        (
            json!({"messages": [], "tools": "f"}),
            "`tools` must be a list",
        ),
    ];
    for (body, message) in malformed {
        let answer = count(&gate, &body, true).await;
        assert_eq!(
            error(answer).await,
            (400, "malformed_request".to_owned(), message.to_owned()),
            "{body}"
        );
    }
    let answer = call(&gate, asked("POST", ROUTE, Some("[]"), true)).await;
    assert_eq!(error(answer).await.1, "malformed_request");
    let parts = |kind: &str| {
        json!({"messages": [{"role": "user", "content": [
            {"type": "text", "text": "a"},
            {"type": kind},
            {"type": "image_url"},
        ]}]})
    };
    for (kind, what) in [
        ("image_url", "images"),
        ("input_audio", "audio"),
        ("video_url", "video"),
    ] {
        let answer = count(&gate, &parts(kind), true).await;
        assert_eq!(
            error(answer).await,
            (
                400,
                "unsupported_content".to_owned(),
                format!("Cannot count tokens for messages containing {what}.")
            ),
            "{kind}"
        );
    }
    // Parts the Gateway does not know are refused first of all (S-5.8).
    let mut unknown = parts("file");
    unknown["tools"] = json!("not a list");
    let answer = count(&gate, &unknown, true).await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "unsupported_parameter".to_owned(),
            "Message content parts of type 'file' are not supported.".to_owned()
        )
    );
    for body in [
        json!({"messages": []}),
        json!({"messages": [], "tools": []}),
    ] {
        let answer = count(&gate, &body, true).await;
        assert_eq!(
            error(answer).await,
            (
                400,
                "empty_prompt".to_owned(),
                "Cannot count tokens for an empty prompt.".to_owned()
            )
        );
    }
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s4_5_s9_11_only_a_loaded_model_counts() {
    let hello = json!({"messages": [{"role": "user", "content": "Hi"}]});
    let gate = gate_with(&[("m", None)], &[], &[]);
    let answer = count(&gate, &hello, true).await;
    assert_eq!(answer.headers()["retry-after"], "5");
    assert_eq!(
        error(answer).await,
        (
            503,
            "model_not_loaded".to_owned(),
            "No GGUF model loaded. Load a GGUF model first.".to_owned()
        )
    );
    let (one, first) = model_server(tokenizer()).await;
    let (two, second) = model_server(tokenizer()).await;
    // One loaded: that one, whatever `model` says.
    let gate = gate_with(&[("m", Some(one)), ("n", None)], &[], &["cloud"]);
    for named in ["n", "nope", "cloud"] {
        let mut body = hello.clone();
        body["model"] = json!(named);
        let answer = count(&gate, &body, true).await;
        let counted: Value = serde_json::from_str(&text(answer).await).unwrap();
        assert_eq!(counted["model"], "m", "{named}");
    }
    // Two loaded: `model` must name one, by name or alias.
    let gate = gate_with(&[("m", Some(one)), ("n", Some(two))], &[("fast", "n")], &[]);
    let answer = count(&gate, &hello, true).await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "malformed_request".to_owned(),
            "`model` must name a loaded model when more than one model is loaded".to_owned()
        )
    );
    let mut body = hello.clone();
    body["model"] = json!("fast");
    let answer = count(&gate, &body, true).await;
    let counted: Value = serde_json::from_str(&text(answer).await).unwrap();
    assert_eq!(counted["model"], "n");
    assert_eq!(bodies(&first, "/tokenize").len(), 3);
    assert_eq!(bodies(&second, "/tokenize").len(), 1);
}

#[tokio::test]
async fn s4_5_a_count_the_model_server_cannot_make_is_502() {
    let hello = json!({"messages": [{"role": "user", "content": "Hi"}]});
    let answers: [Answer; 3] = [
        Arc::new(|_, _, _| json_reply(200, &json!({"text": "no prompt"}))),
        Arc::new(|_, path, _| {
            if path == "/apply-template" {
                json_reply(200, &json!({"prompt": "p"}))
            } else {
                json_reply(200, &json!({"tokens": "none"}))
            }
        }),
        Arc::new(|_, path, _| {
            if path == "/apply-template" {
                json_reply(200, &json!({"prompt": "p"}))
            } else {
                json_reply(400, &json!({"error": {"message": "no"}}))
            }
        }),
    ];
    for answer in answers {
        let (port, _) = model_server(answer).await;
        let gate = gate_with(&[("m", Some(port))], &[], &[]);
        let answer = count(&gate, &hello, true).await;
        assert_eq!(error(answer).await.1, "token_count_failed");
    }
    let gate = gate_with(&[("m", Some(closed_port()))], &[], &[]);
    let answer = count(&gate, &hello, true).await;
    assert_eq!(error(answer).await.1, "token_count_failed");
}

#[tokio::test]
async fn s4_5_each_step_has_its_time_limit() {
    let port = slow_server(std::time::Duration::from_secs(5)).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let upstream = gate.models.find("m").unwrap().upstream.unwrap();
    let started = std::time::Instant::now();
    let asked = super::count::step(
        &gate.chat,
        &upstream,
        "/tokenize",
        &json!({"content": "a"}),
        std::time::Duration::from_millis(100),
    )
    .await;
    assert!(asked.is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}
