use crate::http::tests::call;
use crate::http::tests::gate;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
#[tokio::test]
async fn s4_14_c7_2_status_gives_the_version_beside_the_contract_s_fields() {
    let gate = Arc::new(gate(true));
    let mut request = Request::get("/admin/status")
        .header("host", "127.0.0.1:8081")
        .header("authorization", "Bearer the-key")
        .body(Body::empty())
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let answer = call(&gate, request).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    let status: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(status["version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(status["profile"], Value::Null);
    assert_eq!(status["progress"], json!({"busy": false, "text": ""}));
    assert_eq!(status["models"], json!([]));
    assert_eq!(status["loading_models"], json!([]));
}

#[test]
fn e2_2_the_status_example_names_a_version() {
    let example: Value = serde_json::from_str(include_str!("examples/get_status.json")).unwrap();
    assert!(example["version"].is_string());
}

/// `GET path` on `gate` with the key: the status code and the JSON body.
async fn status_of(gate: &Arc<crate::http::AppState>, path: &str) -> (StatusCode, Value) {
    let mut request = Request::get(path)
        .header("host", "127.0.0.1:8081")
        .header("authorization", "Bearer the-key")
        .body(Body::empty())
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let answer = call(gate, request).await;
    let code = answer.status();
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    (code, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn s10_24_status_gives_the_fields_for_the_settings_page_when_nothing_runs() {
    let gate = Arc::new(gate(true));
    let (code, status) = status_of(&gate, "/admin/status").await;
    assert_eq!(code, StatusCode::OK);
    assert!(
        status["config_generation"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert_eq!(status["supervised"], json!(false));
    assert_eq!(status["model_allowlist"], Value::Null);
    assert_eq!(status["local_children"], json!(0));
    assert_eq!(status["vram_gb"].as_f64(), Some(0.0));
    assert_eq!(status["queue"], json!({"active": null, "pending": []}));
    assert_eq!(status["loaded"], json!([]));
    assert_eq!(status["max_loaded_models"], json!(1));
    assert_eq!(status["co_residency"], json!("off"));
    assert_eq!(status["local_models"], json!([]));
}

#[tokio::test]
async fn s10_24_a_model_asked_for_alone_is_found_or_refused() {
    let gate = Arc::new(gate(true));
    let (code, body) = status_of(&gate, "/admin/status?model=nothing").await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], json!("model_not_found"));
    // An empty `model` is a name: no such model.
    let (code, body) = status_of(&gate, "/admin/status?model=").await;
    assert_eq!(code, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], json!("model_not_found"));
}

#[test]
fn s10_24_the_status_example_has_the_new_fields() {
    let example: Value = serde_json::from_str(include_str!("examples/get_status.json")).unwrap();
    for key in [
        "config_generation",
        "supervised",
        "model_allowlist",
        "local_children",
        "vram_gb",
        "queue",
        "local_models",
        "loaded",
        "max_loaded_models",
        "co_residency",
    ] {
        assert!(example.get(key).is_some(), "{key}");
    }
}

#[test]
fn c7_2_s10_24_the_queue_commands_have_the_published_shape() {
    let openapi: Value =
        serde_json::from_str(include_str!("../../../../docs/openapi.json")).unwrap();
    let schemas = &openapi["components"]["schemas"];
    let keys = |name: &str| -> Vec<String> {
        let mut keys: Vec<String> = schemas[name]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(keys("StatusActive"), ["name", "started_at"]);
    assert_eq!(keys("StatusPending"), ["name", "queued_at"]);
}
