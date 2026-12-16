//! Old-style completions and Responses through the real route table
//! (S-4.4, S-4.9, S-5.5, S-3.7, S-16.4, S-16.5, S-21.14).

use super::super::fake_server::Answer;
use super::super::fake_server::asked;
use super::super::fake_server::error;
use super::super::fake_server::gate_with;
use super::super::fake_server::json_reply;
use super::super::fake_server::model_server;
use super::super::fake_server::reply;
use super::super::fake_server::text;
use super::body;
use super::check;
use crate::http::tests::call;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::fmt::Write as _;
use std::sync::Arc;
fn object(value: Value) -> Map<String, Value> {
    let Value::Object(object) = value else {
        panic!("not an object: {value}");
    };
    object
}

/// The code and message of `body`'s refusal by S-4.4's checks.
fn refusal(value: Value) -> Option<(String, String)> {
    let error = check(&object(value)).err()?;
    let object = error.object();
    Some((
        object["code"].as_str().unwrap().to_owned(),
        object["message"].as_str().unwrap().to_owned(),
    ))
}

#[test]
fn s4_4_echo_suffix_and_best_of_are_refused_only_when_they_ask_for_something() {
    let ignored = |option: &str| {
        Some((
            "unsupported_parameter".to_owned(),
            format!("{option} is not supported for completions."),
        ))
    };
    for echo in [
        json!(true),
        json!(2),
        json!(-1),
        json!("x"),
        json!([0]),
        json!({"a": 1}),
    ] {
        assert_eq!(
            refusal(json!({"prompt": "a", "echo": echo})),
            ignored("echo"),
            "{echo}"
        );
    }
    for nothing in [
        json!(false),
        json!(0),
        json!(0.0),
        json!(""),
        json!([]),
        json!({}),
        json!(null),
    ] {
        let asked = json!({"prompt": "a", "echo": nothing, "suffix": nothing});
        assert_eq!(refusal(asked), None, "{nothing}");
    }
    assert_eq!(
        refusal(json!({"prompt": "a", "suffix": " "})),
        ignored("suffix")
    );
    assert_eq!(refusal(json!({"prompt": "a", "best_of": 1})), None);
    assert_eq!(refusal(json!({"prompt": "a", "best_of": null})), None);
    assert_eq!(refusal(json!({"prompt": "a", "best_of": 2, "n": 2})), None);
    assert_eq!(
        refusal(json!({"prompt": "a", "best_of": 2.0, "n": 2})),
        None
    );
    assert_eq!(
        refusal(json!({"prompt": "a", "best_of": 2, "n": 2, "n_cmpl": 3})),
        ignored("best_of")
    );
    assert_eq!(
        refusal(json!({"prompt": "a", "best_of": 3, "n": 2, "n_cmpl": 3})),
        None
    );
    assert_eq!(
        refusal(json!({"prompt": "a", "best_of": 3, "n_cmpl": null, "n": 3})),
        None
    );
    assert_eq!(
        refusal(json!({"prompt": "a", "best_of": "2", "n": 2})),
        ignored("best_of")
    );
}

#[test]
fn s4_4_max_tokens_is_a_whole_number_of_at_least_zero() {
    for fine in [json!(0), json!(7), json!(3.0), json!(null), json!(u64::MAX)] {
        assert_eq!(
            refusal(json!({"prompt": "a", "max_tokens": fine})),
            None,
            "{fine}"
        );
    }
    let below = Some((
        "malformed_request".to_owned(),
        "'max_tokens' must be at least 0.".to_owned(),
    ));
    let not = Some((
        "malformed_request".to_owned(),
        "'max_tokens' must be an integer.".to_owned(),
    ));
    assert_eq!(refusal(json!({"prompt": "a", "max_tokens": -1})), below);
    assert_eq!(refusal(json!({"prompt": "a", "max_tokens": -2.0})), below);
    for wrong in [
        json!(0.5),
        json!("3"),
        json!(true),
        json!(false),
        json!([1]),
    ] {
        assert_eq!(
            refusal(json!({"prompt": "a", "max_tokens": wrong})),
            not,
            "{wrong}"
        );
    }
}

#[test]
fn s4_4_the_default_length_is_the_model_s_context_else_32768() {
    let asked = object(json!({"max_tokens": null, "prompt": "a", "trim_context": true}));
    assert_eq!(
        Value::Object(body(&asked, "m", Some(2048))).to_string(),
        r#"{"max_tokens":2048,"prompt":"a","model":"m"}"#
    );
    let asked = object(json!({"prompt": "a"}));
    assert_eq!(
        Value::Object(body(&asked, "m", None)).to_string(),
        r#"{"prompt":"a","model":"m","max_tokens":32768}"#
    );
    let asked = object(json!({"prompt": "a", "max_tokens": 5, "max_completion_tokens": 9}));
    assert_eq!(body(&asked, "m", Some(2048))["max_tokens"], 5);
}

/// A model server answering `/v1/completions` with a `chatcmpl-` id and
/// usage, plain or streamed, and anything else with `{"seen": <path>}`.
fn completions_server() -> Answer {
    Arc::new(|_, path, asked| {
        if path != "/v1/completions" {
            return json_reply(200, &json!({"seen": path}));
        }
        if asked["stream"] != true {
            return json_reply(
                200,
                &json!({"id": "chatcmpl-9", "object": "text_completion", "choices": [{"text": "Hi"}]}),
            );
        }
        let usage = json!({"total_tokens": 3});
        let events = [
            json!({"id": "chatcmpl-9", "choices": [{"text": "Hi"}]}),
            json!({"id": "chatcmpl-9", "choices": [{"text": "", "finish_reason": "stop"}], "usage": usage}),
            json!({"id": "chatcmpl-9", "choices": [], "usage": usage}),
        ];
        let mut body = String::new();
        for event in events {
            write!(body, "data: {event}\n\n").unwrap();
        }
        body.push_str("data: [DONE]\n\n");
        reply(200, "text/event-stream", &body)
    })
}

#[tokio::test]
async fn s4_4_a_local_completion_is_checked_sent_and_its_ids_changed() {
    let (port, log) = model_server(completions_server()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(
        &gate,
        asked("POST", "/v1/completions", Some(r#"{"prompt": "a"}"#), false),
    )
    .await;
    assert_eq!(answer.status(), 200);
    // The ids change, so the model server's length is not passed on.
    assert!(answer.headers().get("content-length").is_none());
    assert_eq!(
        text(answer).await,
        r#"{"id":"cmpl-9","object":"text_completion","choices":[{"text":"Hi"}]}"#
    );
    let streamed = r#"{"prompt": "a", "stream": true}"#;
    let answer = call(
        &gate,
        asked("POST", "/v1/completions", Some(streamed), true),
    )
    .await;
    assert_eq!(
        text(answer).await,
        "data: {\"id\":\"cmpl-9\",\"choices\":[{\"text\":\"Hi\"}]}\n\n\
         data: {\"id\":\"cmpl-9\",\"choices\":[{\"text\":\"\",\"finish_reason\":\"stop\"}]}\n\n\
         data: [DONE]\n\n"
    );
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].target, "/v1/completions");
    assert_eq!(
        seen[0].json(),
        json!({"prompt": "a", "model": "m", "max_tokens": 4096})
    );
    // Refused before anything is sent.
    let answer = call(
        &gate,
        asked("POST", "/v1/completions", Some(r#"{"prompt": ""}"#), true),
    )
    .await;
    assert_eq!(error(answer).await.1, "malformed_request");
    assert_eq!(log.lock().unwrap().len(), 2);
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s4_9_s5_5_a_local_response_is_checked_and_passed_on() {
    let (port, log) = model_server(Arc::new(|_, path, _| {
        json_reply(
            200,
            &json!({"id": "resp_1", "object": "response", "seen": path}),
        )
    }))
    .await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = r#"{"input": "Hi", "client_run_id": "r", "store": false}"#;
    let answer = call(&gate, asked("POST", "/v1/responses", Some(body), false)).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(
        text(answer).await,
        r#"{"id":"resp_1","object":"response","seen":"/v1/responses"}"#
    );
    assert_eq!(
        log.lock().unwrap()[0].body,
        r#"{"input":"Hi","store":false,"model":"m"}"#
    );
    let answer = call(&gate, asked("POST", "/v1/responses", Some("{}"), true)).await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "malformed_request".to_owned(),
            "No input provided.".to_owned()
        )
    );
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn s4_4_s4_9_a_model_that_is_not_loaded_answers_as_chat_does() {
    let gate = gate_with(&[("m", None)], &[], &[]);
    for (route, body) in [
        ("/v1/completions", r#"{"prompt": "a"}"#),
        ("/v1/responses", r#"{"input": "a"}"#),
    ] {
        let answer = call(&gate, asked("POST", route, Some(body), true)).await;
        let (status, code, _) = error(answer).await;
        assert_eq!(
            (status, code.as_str()),
            (503, "model_not_loaded"),
            "{route}"
        );
    }
    // Broken requests are refused first, loading nothing (S-4.4, S-5.5).
    let answer = call(&gate, asked("POST", "/v1/completions", Some("{}"), true)).await;
    assert_eq!(error(answer).await.0, 400);
    let answer = call(&gate, asked("POST", "/v1/responses", Some("{}"), true)).await;
    assert_eq!(error(answer).await.0, 400);
}

#[tokio::test]
async fn s4_4_a_reply_other_than_200_passes_unchanged_with_its_length() {
    let body = r#"{"id":"chatcmpl-9","object":"text_completion"}"#;
    let (port, _) = model_server(Arc::new(move |_, _, _| {
        reply(201, "application/json", body)
    }))
    .await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(
        &gate,
        asked("POST", "/v1/completions", Some(r#"{"prompt": "a"}"#), true),
    )
    .await;
    assert_eq!(answer.status(), 201);
    let length = body.len().to_string();
    assert_eq!(
        answer.headers().get("content-length").unwrap(),
        length.as_str()
    );
    assert_eq!(text(answer).await, body);
}
