//! `POST /v1/embeddings` through the real route table (S-15.31, S-15.32,
//! S-15.35, S-15.38, S-16.5, C-11.3).

use super::fake_server::Answer;
use super::fake_server::SERVER_KEY;
use super::fake_server::asked;
use super::fake_server::error;
use super::fake_server::gate_with;
use super::fake_server::json_reply;
use super::fake_server::model_server;
use super::fake_server::text;
use crate::http::AppState;
use crate::http::tests::call;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::ModelKind;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
/// A gate knowing `local` models (each ready on its port, as chat models
/// except the `embedding` ones) and the online models `online`.
fn gate_for(local: &[(&str, u16)], embedding: &[&str], online: &[&str]) -> Arc<AppState> {
    gate_of_kind(local, (embedding, ModelKind::Embedding), online)
}

/// [`gate_for`], the models of `others` listed as the kind given.
pub(super) fn gate_of_kind(
    local: &[(&str, u16)],
    (others, kind): (&[&str], ModelKind),
    online: &[&str],
) -> Arc<AppState> {
    let known: Vec<(&str, Option<u16>)> = local.iter().map(|(n, p)| (*n, Some(*p))).collect();
    let gate = gate_with(&known, &[], online);
    for (name, port) in local {
        if others.contains(name) {
            let fields = Fields {
                kind,
                ..Fields::default()
            };
            let listing = Listing {
                context: Some(512),
                thinking: Thinking::Never,
                own_limit: None,
                fields,
                file: FileFacts::default(),
            };
            let upstream = Upstream {
                port: *port,
                key: SERVER_KEY.to_owned(),
                template: None,
                words: crate::llama::words::Cell::default(),
            };
            assert!(gate.models.ready(name, listing, upstream));
        }
    }
    gate
}

/// What the model server answers: two vectors of width 3.
fn vectors() -> Answer {
    Arc::new(|_, _, _| {
        json_reply(
            200,
            &json!({"object": "list", "model": "emb", "usage": {"prompt_tokens": 2, "total_tokens": 2},
            "data": [
                {"object": "embedding", "index": 0, "embedding": [0.1, 0.2, 0.3]},
                {"object": "embedding", "index": 1, "embedding": [0.4, 0.5, 0.6]},
            ]}),
        )
    })
}

/// The status, code and message of the refusal of `body` (with the key).
async fn refused(gate: &Arc<AppState>, body: &Value) -> (u16, String, String) {
    let request = asked("POST", "/v1/embeddings", Some(&body.to_string()), true);
    error(call(gate, request).await).await
}

#[tokio::test]
async fn s15_31_the_input_is_checked_before_any_model_is_chosen() {
    // No model is ready or even known by the names used: the input's error
    // is the answer.
    let gate = gate_with(&[("m", None), ("n", None)], &[], &[]);
    let one = "'input' must be a string or array.";
    let required = "'input' is required for embeddings.";
    let items = "'input' must be a non-empty string or an array of non-empty strings.";
    let cases = [
        (json!({"input": 5}), one),
        (json!({"input": {"a": 1}}), one),
        (json!({"input": true}), one),
        (json!({}), required),
        (json!({"input": null}), required),
        (json!({"input": ""}), required),
        (json!({"input": []}), required),
        (json!({"input": ["a", ""]}), items),
        (json!({"input": ["a", 5]}), items),
        (json!({"input": [[1, 2], []]}), items),
        (json!({"input": [[1, "x"]]}), items),
        (json!({"input": [["a"]]}), items),
        (json!({"input": ["a", null]}), items),
        (
            json!({"input": "a", "encoding_format": "hex"}),
            "'encoding_format' must be 'float' or 'base64'.",
        ),
        (
            json!({"input": "a", "encoding_format": 3}),
            "'encoding_format' must be 'float' or 'base64'.",
        ),
        (
            json!({"input": "a", "truncate": "yes"}),
            "'truncate' must be a boolean.",
        ),
    ];
    for (mut body, message) in cases {
        for model in [None, Some("nope")] {
            if let Some(model) = model {
                body["model"] = json!(model);
            }
            assert_eq!(
                refused(&gate, &body).await,
                (400, "malformed_request".to_owned(), message.to_owned()),
                "{body}"
            );
        }
    }
}

#[tokio::test]
async fn s15_31_a_batch_is_passed_on_with_the_gateway_s_fields_taken_out() {
    let (port, log) = model_server(vectors()).await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let body = json!({"model": "emb", "input": ["a", "b"], "encoding_format": "float",
        "truncate": true, "x": 1});
    let request = asked("POST", "/v1/embeddings", Some(&body.to_string()), true);
    let answer = call(&gate, request).await;
    assert_eq!(answer.status(), 200);
    let text = text(answer).await;
    let answer: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(answer["data"].as_array().unwrap().len(), 2);
    assert_eq!(answer["object"], "list");
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].target, "/v1/embeddings");
    // The body's key order is kept (S-5.16).
    assert_eq!(
        seen[0].body,
        r#"{"model":"emb","input":["a","b"],"encoding_format":"float","x":1}"#
    );
    // Token lists are items too.
    let body = json!({"model": "emb", "input": [1, 2, 3]});
    let request = asked("POST", "/v1/embeddings", Some(&body.to_string()), true);
    assert_eq!(call(&gate, request).await.status(), 200);
    // Not counted as in progress once answered (S-10.10).
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s15_31_s3_2_a_keyless_request_is_refused() {
    let (port, log) = model_server(vectors()).await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let body = json!({"model": "emb", "input": "a"}).to_string();
    let answer = call(&gate, asked("POST", "/v1/embeddings", Some(&body), false)).await;
    assert_eq!(answer.status(), 401);
    assert!(log.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s15_32_a_request_without_a_model_goes_to_the_first_loaded_embedding_model() {
    let (chat_port, chat_log) = model_server(vectors()).await;
    let (port, log) = model_server(vectors()).await;
    let gate = gate_for(&[("chat", chat_port), ("emb", port)], &["emb"], &[]);
    for body in [json!({"input": "a"}), json!({"model": "", "input": "a"})] {
        let request = asked("POST", "/v1/embeddings", Some(&body.to_string()), true);
        assert_eq!(call(&gate, request).await.status(), 200, "{body}");
    }
    assert!(chat_log.lock().unwrap().is_empty());
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].json()["model"], "emb");
}

#[tokio::test]
async fn s15_35_dimensions_must_be_the_width_of_the_first_vector() {
    let (port, _) = model_server(vectors()).await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let ask = |dimensions: Value| json!({"model": "emb", "input": "a", "dimensions": dimensions});
    for fine in [json!(3), json!(null)] {
        let request = asked("POST", "/v1/embeddings", Some(&ask(fine).to_string()), true);
        assert_eq!(call(&gate, request).await.status(), 200);
    }
    assert_eq!(
        refused(&gate, &ask(json!(4))).await,
        (
            400,
            "unsupported_parameter".to_owned(),
            "'dimensions' is not supported by emb.".to_owned()
        )
    );
    // No vector counts as not equal.
    let (port, _) = model_server(Arc::new(|_, _, _| {
        json_reply(200, &json!({"object": "list", "data": []}))
    }))
    .await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    assert_eq!(
        refused(&gate, &ask(json!(3))).await.1,
        "unsupported_parameter"
    );
}

#[tokio::test]
async fn s15_35_a_base64_vector_is_measured_in_bytes_divided_by_four() {
    // 12 bytes: three 32-bit numbers.
    let (port, _) = model_server(Arc::new(|_, _, _| {
        json_reply(
            200,
            &json!({"object": "list", "data": [{"object": "embedding", "index": 0,
                "embedding": "AAAAAAAAAAAAAAAA"}]}),
        )
    }))
    .await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let ask = |dimensions: u32| json!({"model": "emb", "input": "a", "encoding_format": "base64", "dimensions": dimensions});
    let request = asked("POST", "/v1/embeddings", Some(&ask(3).to_string()), true);
    assert_eq!(call(&gate, request).await.status(), 200);
    assert_eq!(refused(&gate, &ask(2)).await.1, "unsupported_parameter");
    // Other characters in the text count as not equal.
    let (port, _) = model_server(Arc::new(|_, _, _| {
        json_reply(200, &json!({"data": [{"embedding": "AAAA AAAAAAAAAAAA"}]}))
    }))
    .await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    assert_eq!(refused(&gate, &ask(3)).await.1, "unsupported_parameter");
}

#[tokio::test]
async fn s15_38_s4_18_the_model_server_s_refusal_passes_without_a_width_check() {
    let (port, _) = model_server(Arc::new(|_, _, _| {
        json_reply(
            500,
            &json!({"error": {"code": 500, "message": "boom", "type": "server_error"}}),
        )
    }))
    .await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let body = json!({"model": "emb", "input": "a", "dimensions": 9});
    let (status, _, message) = refused(&gate, &body).await;
    assert_eq!((status, message.as_str()), (500, "boom"));
}

#[tokio::test]
async fn s15_35_only_a_200_answer_has_its_width_checked() {
    let (port, _) = model_server(Arc::new(|_, _, _| {
        json_reply(201, &json!({"object": "list", "data": []}))
    }))
    .await;
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let body = json!({"model": "emb", "input": "a", "dimensions": 9}).to_string();
    let answer = call(&gate, asked("POST", "/v1/embeddings", Some(&body), true)).await;
    assert_eq!(answer.status(), 201);
}

#[tokio::test]
async fn s8_6_a_body_that_breaks_while_the_width_is_checked_is_cut_off_as_a_plain_reply_is() {
    // The model server sends its headers and part of a body, then breaks.
    let app = axum::Router::new().fallback(|| async {
        // The headers and the first bytes go out, the break comes later.
        let pieces = futures_util::stream::unfold(0, |step| async move {
            match step {
                0 => Some((Ok(&b"{\"data\": [{\"embedding\": [0.1,"[..]), 1)),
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
    let gate = gate_for(&[("emb", port)], &["emb"], &[]);
    let body = json!({"model": "emb", "input": "a", "dimensions": 3}).to_string();
    let answer = call(&gate, asked("POST", "/v1/embeddings", Some(&body), true)).await;
    // Nothing is added: the status stays and the body is cut off.
    assert_eq!(answer.status(), 200);
    assert!(
        axum::body::to_bytes(answer.into_body(), usize::MAX)
            .await
            .is_err()
    );
    assert_eq!(gate.models.answering(), 0);
}
