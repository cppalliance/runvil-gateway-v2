//! `POST /v1/rerank` through the real route table (S-15.43, C-11.3). The
//! model servers are stand-ins on this computer.

use super::embeddings_tests::gate_of_kind;
use super::fake_server::Answer;
use super::fake_server::asked;
use super::fake_server::error;
use super::fake_server::json_reply;
use super::fake_server::model_server;
use super::fake_server::text;
use crate::http::AppState;
use crate::http::tests::call;
use crate::llama::models::ModelKind;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
/// A gate whose local models `local` are ready, those of `rerankers`
/// being classifiers.
fn gate_for(local: &[(&str, u16)], rerankers: &[&str]) -> Arc<AppState> {
    gate_of_kind(local, (rerankers, ModelKind::Classifier), &[])
}

/// What the model server answers: two scored documents, its own model name
/// and fields beside the results.
fn scored() -> Answer {
    Arc::new(|_, _, _| {
        json_reply(
            200,
            &json!({"model": "the-server-s-name", "usage": {"total_tokens": 7},
            "results": [
                {"index": 1, "relevance_score": 0.9, "document": {"text": "b"}},
                {"index": 0, "relevance_score": 0.1},
            ]}),
        )
    })
}

/// The body `text` as a request, with the key when `key`.
async fn post_text(gate: &Arc<AppState>, text: &str, key: bool) -> axum::response::Response {
    call(gate, asked("POST", "/v1/rerank", Some(text), key)).await
}

/// The status, code and message of the refusal of `body`.
async fn refused(gate: &Arc<AppState>, body: &Value) -> (u16, String, String) {
    error(post_text(gate, &body.to_string(), true).await).await
}

#[tokio::test]
async fn s15_43_the_body_is_checked_before_any_model_is_chosen() {
    // Nothing is ready or even known by the name used: the body's error
    // is the answer.
    let gate = gate_for(&[], &[]);
    let fine = json!({"model": "nope", "query": "q", "documents": ["a"]});
    let with = |name: &str, value: Value| {
        let mut body = fine.clone();
        body[name] = value;
        body
    };
    let cases = [
        json!([1]),
        json!("text"),
        json!({}),
        with("model", json!("")),
        with("model", json!(5)),
        with("model", json!(null)),
        with("query", json!("")),
        with("query", json!("  \t ")),
        with("query", json!(5)),
        with("documents", json!([])),
        with("documents", json!("a")),
        with("documents", json!(["a", 5])),
        with("documents", json!(["a", null])),
        with("top_n", json!(-1)),
        with("top_n", json!(1.5)),
        with("top_n", json!("2")),
    ];
    for body in cases {
        let (status, code, _) = refused(&gate, &body).await;
        assert_eq!(
            (status, code.as_str()),
            (400, "malformed_request"),
            "{body}"
        );
    }
    // A name repeated in the text of the body.
    for name in ["model", "query", "documents", "top_n"] {
        let text = format!(
            r#"{{"model": "nope", "query": "q", "documents": ["a"], "top_n": 1, "{name}": null}}"#
        );
        let (status, code, _) = error(post_text(&gate, &text, true).await).await;
        assert_eq!(
            (status, code.as_str()),
            (400, "malformed_request"),
            "{name}"
        );
    }
    // A body that is no JSON object is refused as on other routes.
    let (status, code, _) = error(post_text(&gate, "[1", true).await).await;
    assert_eq!((status, code.as_str()), (400, "malformed_request"));
    // Without those faults the model is looked for.
    let (status, code, _) = refused(&gate, &fine).await;
    assert_eq!((status, code.as_str()), (404, "model_not_found"));
}

#[tokio::test]
async fn s15_43_a_request_is_passed_on_with_the_model_named_as_asked_in_the_answer() {
    let (port, log) = model_server(scored()).await;
    let gate = gate_for(&[("rr", port)], &["rr"]);
    let body = json!({"model": "rr", "query": " q ", "documents": ["a", "b"], "top_n": 0,
        "return_documents": true});
    let answer = post_text(&gate, &body.to_string(), true).await;
    assert_eq!(answer.status(), 200);
    let answer: Value = serde_json::from_str(&text(answer).await).unwrap();
    // The model is the name the request used; the rest is the server's.
    assert_eq!(answer["model"], "rr");
    assert_eq!(answer["usage"]["total_tokens"], 7);
    assert_eq!(answer["results"][0]["index"], 1);
    assert_eq!(answer["results"][0]["document"]["text"], "b");
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].target, "/v1/rerank");
    // Passed on as it came, other fields too.
    assert_eq!(seen[0].json(), body);
    // Not counted as in progress once answered (S-10.10).
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s15_43_a_result_that_is_not_scored_is_a_protocol_failure() {
    let wrong = [
        json!({"results": [{"index": 0}]}),
        json!({"results": [{"relevance_score": 0.5}]}),
        json!({"results": [3]}),
        json!({"results": {"index": 0}}),
        json!({"model": "x"}),
        json!([]),
    ];
    for answer in wrong {
        let sent = answer.clone();
        let (port, _) = model_server(Arc::new(move |_, _, _| json_reply(200, &sent))).await;
        let gate = gate_for(&[("rr", port)], &["rr"]);
        let body = json!({"model": "rr", "query": "q", "documents": ["a"]});
        let (status, code, _) = refused(&gate, &body).await;
        assert_eq!(
            (status, code.as_str()),
            (502, "upstream_protocol"),
            "{answer}"
        );
        assert_eq!(gate.models.answering(), 0);
    }
}

#[tokio::test]
async fn s15_43_an_empty_list_of_results_is_a_good_answer() {
    let (port, _) =
        model_server(Arc::new(|_, _, _| json_reply(200, &json!({"results": []})))).await;
    let gate = gate_for(&[("rr", port)], &["rr"]);
    let body = json!({"model": "rr", "query": "q", "documents": ["a"], "top_n": 0});
    let answer = post_text(&gate, &body.to_string(), true).await;
    assert_eq!(answer.status(), 200);
    let answer: Value = serde_json::from_str(&text(answer).await).unwrap();
    assert_eq!(answer, json!({"results": [], "model": "rr"}));
}

#[tokio::test]
async fn c11_3_s15_43_a_model_of_another_kind_is_refused_before_anything_is_sent() {
    let (chat, chat_log) = model_server(scored()).await;
    let (embedder, embedder_log) = model_server(scored()).await;
    let gate = gate_of_kind(
        &[("chat", chat), ("emb", embedder)],
        (&["emb"], ModelKind::Embedding),
        &[],
    );
    for (model, kind) in [("chat", "chat"), ("emb", "embedding")] {
        let body = json!({"model": model, "query": "q", "documents": ["a"]});
        assert_eq!(
            refused(&gate, &body).await,
            (
                400,
                "kind_mismatch".to_owned(),
                format!(
                    "The model `{model}` is a {kind} model; this route needs a classifier model."
                )
            )
        );
    }
    assert!(chat_log.lock().unwrap().is_empty());
    assert!(embedder_log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s15_43_s3_2_a_keyless_request_is_refused() {
    let (port, log) = model_server(scored()).await;
    let gate = gate_for(&[("rr", port)], &["rr"]);
    let body = json!({"model": "rr", "query": "q", "documents": ["a"]}).to_string();
    assert_eq!(post_text(&gate, &body, false).await.status(), 401);
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s15_43_s4_18_the_model_server_s_refusal_is_passed_on() {
    let (port, _) = model_server(Arc::new(|_, _, _| {
        json_reply(
            500,
            &json!({"error": {"code": 500, "message": "boom", "type": "server_error"}}),
        )
    }))
    .await;
    let gate = gate_for(&[("rr", port)], &["rr"]);
    let body = json!({"model": "rr", "query": "q", "documents": ["a"]});
    let (status, _, message) = refused(&gate, &body).await;
    assert_eq!((status, message.as_str()), (500, "boom"));
}

#[tokio::test]
async fn s8_6_a_body_that_breaks_while_the_results_are_checked_is_cut_off() {
    let app = axum::Router::new().fallback(|| async {
        let pieces = futures_util::stream::unfold(0, |step| async move {
            match step {
                0 => Some((Ok(&b"{\"results\": [{\"index\": 0,"[..]), 1)),
                1 => {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    Some((Err(std::io::Error::other("broke")), 2))
                }
                _ => None,
            }
        });
        axum::response::Response::builder()
            .status(200)
            .header("content-type", "application/json")
            .body(axum::body::Body::from_stream(pieces))
            .unwrap()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    let gate = gate_for(&[("rr", port)], &["rr"]);
    let body = json!({"model": "rr", "query": "q", "documents": ["a"]}).to_string();
    let answer = post_text(&gate, &body, true).await;
    assert_eq!(answer.status(), 200);
    assert!(
        axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .is_err()
    );
    assert_eq!(gate.models.answering(), 0);
}
