//! The model server's own routes through the real route table (S-4.10 to
//! S-4.12, S-4.1's `model` query parameter, S-9.11's rows).

use super::fake_server::Answer;
use super::fake_server::SERVER_KEY;
use super::fake_server::asked;
use super::fake_server::closed_port;
use super::fake_server::error;
use super::fake_server::gate_with;
use super::fake_server::json_reply;
use super::fake_server::model_server;
use super::fake_server::reply;
use super::fake_server::slow_server;
use super::fake_server::text;
use crate::http::tests::call;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
/// A model server answering every request with `{"seen": <path>}`.
fn echo() -> Answer {
    Arc::new(|_, path, _| json_reply(200, &json!({"seen": path})))
}

#[tokio::test]
async fn s4_10_tokenize_and_detokenize_pass_on_with_the_model_s_own_name() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    // One model known: `{"content": ...}` is enough, keyless from here.
    let body = r#"{"content": "hello", "cancel_token": "c1", "add_special": false}"#;
    let answer = call(&gate, asked("POST", "/tokenize", Some(body), false)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(text(answer).await, r#"{"seen":"/tokenize"}"#);
    let body = r#"{"model": null, "tokens": [1, 2], "conversation_id": "x", "extra": 1}"#;
    let answer = call(&gate, asked("POST", "/detokenize", Some(body), true)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(text(answer).await, r#"{"seen":"/detokenize"}"#);
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].method, "POST");
    assert_eq!(seen[0].target, "/tokenize");
    // The Gateway's own fields go; `model` is added last, or set where it was.
    assert_eq!(
        seen[0].body,
        r#"{"content":"hello","add_special":false,"model":"m"}"#
    );
    assert_eq!(seen[1].target, "/detokenize");
    assert_eq!(seen[1].body, r#"{"model":"m","tokens":[1,2],"extra":1}"#);
    for one in &seen {
        assert_eq!(
            one.authorization.as_deref(),
            Some(format!("Bearer {SERVER_KEY}").as_str())
        );
        assert_eq!(one.cookie, None);
    }
    // Not counted as in progress once answered (S-10.10).
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s4_10_s4_18_the_model_server_s_error_keeps_its_status() {
    let answer: Answer = Arc::new(|_, _, _| {
        json_reply(
            400,
            &json!({"error": {"code": 400, "message": "bad tokens", "type": "invalid_request_error"}}),
        )
    });
    let (port, _) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(
        &gate,
        asked("POST", "/detokenize", Some(r#"{"tokens": "x"}"#), true),
    )
    .await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "upstream_client_error".to_owned(),
            "bad tokens".to_owned()
        )
    );
}

#[tokio::test]
async fn s4_10_s3_7_an_online_model_is_refused_and_nothing_is_sent() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &["cloud"]);
    let body = r#"{"model": "cloud", "content": "hello"}"#;
    let answer = call(&gate, asked("POST", "/tokenize", Some(body), true)).await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "model_not_local".to_owned(),
            "`cloud` is an online model; this route is only for local models".to_owned()
        )
    );
    // A keyless caller learns nothing about online models (S-3.7).
    let answer = call(&gate, asked("POST", "/tokenize", Some(body), false)).await;
    let (status, code, _) = error(answer).await;
    assert_eq!((status, code.as_str()), (401, "unauthorized"));
    let answer = call(&gate, asked("GET", "/props?model=cloud", None, true)).await;
    assert_eq!(error(answer).await.1, "model_not_local");
    let answer = call(&gate, asked("GET", "/metrics?model=cloud", None, true)).await;
    assert_eq!(error(answer).await.1, "model_not_local");
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s4_1_s4_10_the_model_is_chosen_as_chat_chooses_it() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port)), ("n", None)], &[], &[]);
    let tokenize = |body: &'static str| asked("POST", "/tokenize", Some(body), true);
    let answer = call(&gate, tokenize(r#"{"model": 7, "content": "a"}"#)).await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "malformed_request".to_owned(),
            "`model` must be a string".to_owned()
        )
    );
    let answer = call(&gate, tokenize(r#"{"model": "", "content": "a"}"#)).await;
    assert_eq!(
        error(answer).await,
        (
            404,
            "model_not_found".to_owned(),
            "The model `` does not exist.".to_owned()
        )
    );
    // Several known, one running: that one.
    let answer = call(&gate, tokenize(r#"{"content": "a"}"#)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    // A known model that is not loaded: as chat answers it (ruling 4).
    let answer = call(&gate, tokenize(r#"{"model": "n", "content": "a"}"#)).await;
    let (status, code, _) = error(answer).await;
    assert_eq!((status, code.as_str()), (503, "model_not_loaded"));
    let answer = call(&gate, asked("POST", "/tokenize", Some("[1]"), true)).await;
    assert_eq!(error(answer).await.2, "request body must be a JSON object");
    assert_eq!(log.lock().unwrap().len(), 1);
}

/// A `/props` answer as llama-server gives it.
fn llama_props() -> Value {
    json!({
        "default_generation_settings": {"params": {"top_k": 40}},
        "model_path": "C:/Users/me/models/secret/m.gguf",
        "ui": {"x": 1},
        "ui_settings": {},
        "cors_proxy_enabled": false,
        "endpoint_props": true,
        "endpoint_slots": true,
        "endpoint_metrics": "yes",
        "build_info": "b6000-abc",
        "modalities": {"vision": false},
    })
}

#[tokio::test]
async fn s4_11_props_are_rewritten_for_the_gateway() {
    let answer: Answer = Arc::new(|_, _, _| json_reply(200, &llama_props()));
    let (port, log) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    for uri in ["/props", "/props/", "/props?model=m&x=1"] {
        let answer = call(&gate, asked("GET", uri, None, false)).await;
        assert_eq!(answer.status(), StatusCode::OK, "{uri}");
        assert_eq!(answer.headers()["content-type"], "application/json");
        let props: Value = serde_json::from_str(&text(answer).await).unwrap();
        assert_eq!(
            props,
            json!({
                "default_generation_settings": {"params": {"top_k": 40}, "n_ctx": 4096},
                "model_path": "m",
                "endpoint_props": false,
                "endpoint_slots": true,
                "endpoint_metrics": false,
                "build_info": format!("runvil-gateway/{}", env!("CARGO_PKG_VERSION")),
                "modalities": {"vision": false},
                "total_slots": 1,
                "chat_template": "",
            }),
            "{uri}"
        );
    }
    // Asked without the query string.
    let seen = log.lock().unwrap().clone();
    assert!(
        seen.iter()
            .all(|one| one.target == "/props" && one.method == "GET")
    );
}

#[tokio::test]
async fn s4_11_props_keep_what_the_model_server_gave() {
    let answer: Answer = Arc::new(|_, _, _| {
        json_reply(
            200,
            &json!({
                "default_generation_settings": {"n_ctx": 512},
                "total_slots": 3,
                "chat_template": "{{ x }}",
                "endpoint_metrics": true,
            }),
        )
    });
    let (port, _) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(&gate, asked("GET", "/props", None, true)).await;
    let props: Value = serde_json::from_str(&text(answer).await).unwrap();
    assert_eq!(props["default_generation_settings"], json!({"n_ctx": 512}));
    assert_eq!(props["total_slots"], 3);
    assert_eq!(props["chat_template"], "{{ x }}");
    assert_eq!(props["endpoint_metrics"], true);
    assert_eq!(props["endpoint_slots"], false);
}

#[tokio::test]
async fn s4_11_other_answers_pass_on() {
    let answer: Answer = Arc::new(|_, _, _| reply(200, "text/plain", "[not props]"));
    let (port, _) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(&gate, asked("GET", "/props", None, true)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "text/plain");
    assert_eq!(text(answer).await, "[not props]");
    let answer: Answer = Arc::new(|_, _, _| json_reply(200, &json!([1, 2])));
    let (port, _) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(&gate, asked("GET", "/props", None, true)).await;
    assert_eq!(text(answer).await, "[1,2]");
    let answer: Answer = Arc::new(|_, _, _| {
        json_reply(
            500,
            &json!({"error": {"code": 500, "message": "props broke", "type": "server_error"}}),
        )
    });
    let (port, _) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(&gate, asked("GET", "/props", None, true)).await;
    assert_eq!(
        error(answer).await,
        (500, "upstream_error".to_owned(), "props broke".to_owned())
    );
}

#[tokio::test]
async fn s4_1_s4_11_the_model_query_parameter_chooses_the_model() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port)), ("n", None)], &[], &[]);
    let answer = call(&gate, asked("GET", "/props?model=nope", None, true)).await;
    assert_eq!(
        error(answer).await,
        (
            404,
            "model_not_found".to_owned(),
            "The model `nope` does not exist.".to_owned()
        )
    );
    let answer = call(&gate, asked("GET", "/props?model=n", None, true)).await;
    assert_eq!(error(answer).await.1, "model_not_loaded");
    let answer = call(&gate, asked("GET", "/props?model=%6D", None, true)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn s9_11_s4_10_s4_11_tokenize_and_props_take_no_alias() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port))], &[("fast", "m")], &[]);
    let body = r#"{"model": "fast", "content": "a"}"#;
    let answer = call(&gate, asked("POST", "/tokenize", Some(body), true)).await;
    assert_eq!(error(answer).await.1, "model_not_found");
    let answer = call(&gate, asked("GET", "/props?model=fast", None, true)).await;
    assert_eq!(error(answer).await.1, "model_not_found");
    // The statistics take one (S-9.11).
    let answer = call(&gate, asked("GET", "/slots?model=fast", None, true)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn s4_12_metrics_and_slots_pass_on_unchanged() {
    let answer: Answer = Arc::new(|_, path, _| {
        if path == "/metrics" {
            reply(200, "text/plain; version=0.0.4", "llamacpp:x 1\n")
        } else {
            reply(501, "application/json", r#"{"error": "slots off"}"#)
        }
    });
    let (port, log) = model_server(answer).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let answer = call(
        &gate,
        asked("GET", "/metrics/?a=1&model=m&b=%20&model=x", None, true),
    )
    .await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(
        answer.headers()["content-type"],
        "text/plain; version=0.0.4"
    );
    assert_eq!(text(answer).await, "llamacpp:x 1\n");
    let answer = call(&gate, asked("GET", "/slots", None, true)).await;
    assert_eq!(answer.status().as_u16(), 501);
    assert_eq!(answer.headers()["content-type"], "application/json");
    assert_eq!(text(answer).await, r#"{"error": "slots off"}"#);
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen[0].target, "/metrics?a=1&b=%20");
    assert_eq!(seen[1].target, "/slots");
    assert_eq!(
        seen[0].authorization.as_deref(),
        Some(format!("Bearer {SERVER_KEY}").as_str())
    );
    assert_eq!(seen[0].cookie, None);
}

#[tokio::test]
async fn s4_12_s3_6_a_keyless_caller_is_refused_before_the_model_is_chosen() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    for uri in ["/metrics", "/slots/", "/slots?model=nope"] {
        let answer = call(&gate, asked("GET", uri, None, false)).await;
        assert_eq!(answer.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s4_12_only_a_loaded_model_answers() {
    let gate = gate_with(&[("m", None)], &[], &[]);
    let metrics = |uri: &'static str| asked("GET", uri, None, true);
    let answer = call(&gate, metrics("/metrics")).await;
    assert_eq!(answer.headers()["retry-after"], "5");
    assert_eq!(
        error(answer).await,
        (
            503,
            "model_not_loaded".to_owned(),
            "No llama.cpp model is loaded".to_owned()
        )
    );
    let answer = call(&gate, metrics("/slots?model=m")).await;
    assert_eq!(
        error(answer).await,
        (
            503,
            "model_not_loaded".to_owned(),
            "The model `m` is not loaded".to_owned()
        )
    );
    let answer = call(&gate, metrics("/slots?model=other")).await;
    assert_eq!(error(answer).await.1, "model_not_found");
    let (one, _) = model_server(echo()).await;
    let (two, _) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(one)), ("n", Some(two))], &[], &[]);
    let answer = call(&gate, metrics("/metrics")).await;
    assert_eq!(
        error(answer).await,
        (
            400,
            "malformed_request".to_owned(),
            "`model` is required when more than one model is loaded".to_owned()
        )
    );
    let answer = call(&gate, metrics("/metrics?model=n")).await;
    assert_eq!(answer.status(), StatusCode::OK);
}

#[tokio::test]
async fn s4_12_a_model_server_out_of_reach_is_502() {
    let gate = gate_with(&[("m", Some(closed_port()))], &[], &[]);
    let answer = call(&gate, asked("GET", "/metrics", None, true)).await;
    assert_eq!(
        error(answer).await,
        (
            502,
            "upstream_connect".to_owned(),
            "llama.cpp server is not reachable".to_owned()
        )
    );
}

#[tokio::test]
async fn s4_12_s8_5_the_statistics_have_their_time_limit() {
    let port = slow_server(std::time::Duration::from_secs(5)).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let limit = std::time::Duration::from_millis(100);
    let answer = super::llama_routes::statistics_within(&gate, "", "/slots", limit)
        .await
        .unwrap_err();
    let (status, code, message) = error(answer.into_response()).await;
    assert_eq!((status, code.as_str()), (502, "upstream_transport"));
    assert!(
        message.starts_with("reading llama-server's /slots reply failed: "),
        "{message}"
    );
}

#[tokio::test]
async fn s4_16_posting_to_props_is_still_not_found() {
    let gate = gate_with(&[], &[], &[]);
    for (method, uri) in [
        ("POST", "/props"),
        ("POST", "/metrics"),
        ("GET", "/tokenize"),
    ] {
        let answer = call(&gate, asked(method, uri, Some("{}"), true)).await;
        assert_eq!(error(answer).await.1, "route_not_found", "{method} {uri}");
    }
}

#[tokio::test]
async fn s4_1_s4_11_s4_12_a_model_query_that_does_not_decode_names_no_model() {
    let (port, log) = model_server(echo()).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    for uri in [
        "/props?model=%ff",
        "/metrics?model=%ff",
        "/slots/?model=%FF",
    ] {
        let answer = call(&gate, asked("GET", uri, None, true)).await;
        assert_eq!(error(answer).await.1, "model_not_found", "{uri}");
    }
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s4_10_a_tokenize_body_asking_for_a_stream_is_answered_plain() {
    let port = slow_server(std::time::Duration::from_millis(1500)).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    gate.chat
        .set_limits(super::Limits::from_seconds(1, 1200, 120));
    let body = r#"{"content": "a", "stream": true}"#;
    let answer = call(&gate, asked("POST", "/tokenize", Some(body), true)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "text/plain");
    assert_eq!(text(answer).await, "late");
}
