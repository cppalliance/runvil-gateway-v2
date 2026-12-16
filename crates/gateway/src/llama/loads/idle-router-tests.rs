//! llama-server's router routes through the real route table (S-4.13):
//! `GET /models` for every caller the model lists admit, loading and
//! unloading with the key or the sign-in cookie only, by the load and
//! unload routes' own rules and errors, answering the public name.

use crate::http::tests::call;
use crate::http::tests::gate;
use crate::settings::LocalModel;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
/// `method path` from this computer with `body`, with the key when `key`.
fn asked(method: &str, path: &str, body: Option<&str>, key: bool) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:8081");
    if key {
        builder = builder.header("authorization", "Bearer the-key");
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let mut request = builder
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_owned())))
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// The status and JSON body of `request` on `gate`.
async fn answer(gate: &Arc<crate::http::AppState>, request: Request) -> (StatusCode, Value) {
    let response = call(gate, request).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

/// A Gateway knowing the `[[local_model]]` entries `names`.
fn knowing(names: &[&str]) -> Arc<crate::http::AppState> {
    let gate = gate(true);
    let entries = names
        .iter()
        .map(|name| LocalModel {
            name: (*name).to_owned(),
            source: format!("org/{name}-GGUF:Q4_K_M"),
            ..LocalModel::default()
        })
        .collect();
    gate.library.set_local_models(entries);
    for name in names {
        gate.models.know(name);
    }
    Arc::new(gate)
}

#[tokio::test]
async fn s4_13_s3_2_get_models_lists_every_local_model_without_a_key() {
    let gate = knowing(&["m", "n"]);
    gate.models.loading("n");
    // A trailing `/` makes no difference (S-3.2).
    for path in ["/models", "/models/"] {
        let (status, body) = answer(&gate, asked("GET", path, None, false)).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(
            body,
            json!({"object": "list", "data": [
                {"id": "m", "object": "model", "status": {"value": "unloaded"}},
                {"id": "n", "object": "model", "status": {"value": "loading"}},
            ]}),
            "{path}"
        );
    }
}

#[tokio::test]
async fn s4_13_s3_6_loading_and_unloading_need_the_key_or_the_cookie() {
    let gate = knowing(&["m"]);
    for path in ["/models/load", "/models/unload"] {
        let (status, body) =
            answer(&gate, asked("POST", path, Some(r#"{"model": "m"}"#), false)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(body["error"]["code"], "unauthorized", "{path}");
    }
    // Nothing was loaded or unloaded.
    assert_eq!(gate.models.loading_names(), Vec::<String>::new());
}

#[tokio::test]
async fn s4_13_s10_5_s10_8_the_load_and_unload_routes_own_errors() {
    let gate = knowing(&["m"]);
    for path in ["/models/load", "/models/unload"] {
        for (body, message) in [
            (
                "{",
                "expected {\"model\": \"<name>\"}: EOF while parsing an object at line 1 column 1",
            ),
            (
                "[1]",
                "expected {\"model\": \"<name>\"}: the body is not a JSON object",
            ),
            ("{}", "expected {\"model\": \"<name>\"}: `model` is missing"),
            (
                r#"{"model": 4}"#,
                "expected {\"model\": \"<name>\"}: `model` is not a string",
            ),
        ] {
            let (status, answer) = answer(&gate, asked("POST", path, Some(body), true)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {body}");
            assert_eq!(
                answer,
                json!({"error": {"message": message, "type": "invalid_request_error", "code": "malformed_request"}}),
                "{path} {body}"
            );
        }
        // Only `model` is read on the load route: the flags and load
        // settings are not checked, so the unknown name is what refuses it.
        let body = r#"{"model": "nope", "reload": "yes", "gpu_layers": "many"}"#;
        let (status, answer) = answer(&gate, asked("POST", path, Some(body), true)).await;
        if path == "/models/load" {
            assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
            assert_eq!(answer["error"]["code"], "model_not_found");
            assert_eq!(
                answer["error"]["message"],
                "The model `nope` does not exist."
            );
        } else {
            // The unload route's `force` is read: `reload` is ignored.
            assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
        }
    }
    let body = r#"{"model": "m", "force": "yes"}"#;
    let (status, answer) = answer(&gate, asked("POST", "/models/unload", Some(body), true)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"]["message"], "`force` must be true or false");
}

#[tokio::test]
async fn s4_13_s10_8_unloading_answers_success_with_the_public_name() {
    let gate = knowing(&["m"]);
    let body = r#"{"model": "m", "force": false}"#;
    let (status, answer) = answer(&gate, asked("POST", "/models/unload", Some(body), true)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({"success": true, "model": "m"}));
}

#[tokio::test]
async fn s4_13_s10_30_a_bad_token_header_is_refused_as_on_the_load_route() {
    let gate = knowing(&["m"]);
    let mut refused = Vec::new();
    for path in ["/admin/load-model", "/models/load"] {
        let mut request = asked("POST", path, Some(r#"{"model": "m"}"#), true);
        let long = "t".repeat(600);
        request
            .headers_mut()
            .insert("x-runvil-hf-token", long.parse().unwrap());
        refused.push(answer(&gate, request).await);
    }
    assert_eq!(refused[0].0, StatusCode::BAD_REQUEST, "{}", refused[0].1);
    assert_eq!(refused[0], refused[1]);
}

#[test]
fn e2_2_the_router_examples_are_what_the_routes_read_and_answer() {
    let example = include_str!("examples/router_load_model-request.json");
    let typed: super::RouterLoadRequest = serde_json::from_str(example).unwrap();
    let (model, _) = crate::llama::loads::parse(example.as_bytes(), &[]).unwrap();
    assert_eq!(model, typed.model);
    let done = serde_json::to_value(super::Done::with("C:/models/Found-Q4_K_M.gguf")).unwrap();
    assert_eq!(done, json!({"success": true, "model": "Found-Q4_K_M"}));
    for answer in [
        include_str!("examples/router_load_model.json"),
        include_str!("examples/router_unload_model.json"),
    ] {
        let answer: Value = serde_json::from_str(answer).unwrap();
        assert_eq!(answer["success"], true);
    }
}
