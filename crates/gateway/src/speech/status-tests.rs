use super::Speech;
use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
/// `GET path`'s JSON from a program on this computer, with the key.
async fn get(gate: &Arc<AppState>, path: &str) -> Value {
    let mut request = Request::get(path)
        .header("host", "127.0.0.1:8081")
        .header("authorization", "Bearer the-key")
        .body(Body::empty())
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let answer = call(gate, request).await;
    assert_eq!(answer.status(), 200, "{path}");
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&body).unwrap()
}

/// A Gateway whose profile chosen at start names the speech models `names`.
fn with_speech(names: &[&str]) -> Arc<AppState> {
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    Arc::new(AppState {
        speech: Arc::new(Speech::new(names)),
        ..gate(true)
    })
}

/// The `endpoints` list with each row's `ready` and `provisioning`.
fn endpoints(rows: [(bool, bool); 4]) -> Value {
    let named = [
        ("/v1/chat/completions", "Chat completions"),
        ("/v1/embeddings", "Embeddings"),
        ("/v1/rerank", "Rerank"),
        ("/v1/realtime", "Live transcription"),
    ];
    named
        .iter()
        .zip(rows)
        .map(|((path, name), (ready, provisioning))| {
            json!({"path": path, "name": name, "ready": ready, "provisioning": provisioning})
        })
        .collect()
}

#[tokio::test]
async fn s23_6_status_holds_speech_with_and_without_speech_models() {
    let status = get(&Arc::new(gate(true)), "/admin/status").await;
    assert_eq!(
        status["speech"],
        json!({"configured": false, "ready": false, "gpu": false})
    );
    let status = get(&with_speech(&["fast", "slow"]), "/admin/status").await;
    assert_eq!(
        status["speech"],
        json!({"configured": true, "ready": false, "gpu": false})
    );
}

#[tokio::test]
async fn s23_6_s10_24_the_endpoints_list_has_its_four_rows() {
    let status = get(&Arc::new(gate(true)), "/admin/status").await;
    assert_eq!(status["endpoints"], endpoints([(false, false); 4]));
    // Speech once loaded: its row is ready, with its model listed.
    let gate = with_speech(&["fast"]);
    gate.speech.finished(true);
    let status = get(&gate, "/admin/status").await;
    assert_eq!(
        status["endpoints"],
        endpoints([
            (false, false),
            (false, false),
            (false, false),
            (true, false)
        ])
    );
    assert_eq!(
        status["speech"],
        json!({"configured": true, "ready": true, "gpu": true})
    );
}

#[tokio::test]
async fn s9_3_no_speech_model_is_listed_before_ready() {
    let gate = with_speech(&["fast", "slow"]);
    let list = get(&gate, "/v1/models").await;
    assert_eq!(list, json!({"object": "list", "data": []}));
    assert_eq!(get(&gate, "/admin/status").await["models"], json!([]));
}

#[tokio::test]
async fn s9_3_c5_1_a_ready_speech_model_s_entry_has_exactly_three_fields() {
    let gate = with_speech(&["fast", "slow"]);
    gate.speech.finished(false);
    let list = get(&gate, "/v1/models").await;
    assert_eq!(
        list["data"],
        json!([
            {"id": "fast", "object": "model", "kind": "transcription"},
            {"id": "slow", "object": "model", "kind": "transcription"},
        ])
    );
    assert_eq!(
        get(&gate, "/admin/status").await["models"],
        json!(["fast", "slow"])
    );
}

#[tokio::test]
async fn s10_24_a_row_is_ready_for_a_listed_kind_and_provisioning_for_a_loading_one() {
    use crate::library::Library;
    use crate::llama::models::{Fields, FileFacts, Listing, ModelKind, Models, Upstream};
    use crate::llama::template_check::Thinking;
    use crate::settings::LocalModel;
    use crate::settings::online::{Online, OnlineModel};

    let models = Models::new(["vectors".to_owned(), "ranker".to_owned()], 0);
    let library =
        Arc::new(Library::new(std::path::PathBuf::new(), Vec::new(), models.clone()).unwrap());
    // A loading model's kind is its entry's `kind`.
    library.set_local_models(vec![LocalModel {
        name: "ranker".to_owned(),
        kind: Some("classifier".to_owned()),
        ..LocalModel::default()
    }]);
    let listing = Listing {
        context: Some(512),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields {
            kind: ModelKind::Embedding,
            ..Fields::default()
        },
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port: 1,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("vectors", listing, upstream));
    models.loading("ranker");
    let gate = Arc::new(AppState {
        models,
        library,
        ..gate(true)
    });
    gate.chat.providers.set(Online {
        endpoints: Vec::new(),
        models: vec![OnlineModel {
            name: "online".to_owned(),
            kind: "chat".to_owned(),
            description: String::new(),
            context: Some(8192),
            thinking: "never".to_owned(),
            upstream: "online".to_owned(),
            endpoint: "e".to_owned(),
            capabilities: serde_json::Map::new(),
        }],
    });
    let status = get(&gate, "/admin/status").await;
    assert_eq!(
        status["endpoints"],
        endpoints([(true, false), (true, false), (false, true), (false, false)])
    );
}

#[tokio::test]
async fn s9_6_s9_3_a_ready_speech_model_is_found_by_the_single_model_route() {
    let gate = with_speech(&["fast"]);
    gate.speech.finished(false);
    assert_eq!(
        get(&gate, "/v1/models/fast").await,
        json!({"id": "fast", "object": "model", "kind": "transcription"})
    );
}

#[tokio::test]
async fn s9_4_s10_24_status_models_leave_out_a_speech_id_a_local_model_has() {
    use crate::library::Library;
    use crate::llama::models::{Fields, FileFacts, Listing, Models, Upstream};
    use crate::llama::template_check::Thinking;

    let models = Models::new(["ears".to_owned()], 0);
    let library =
        Arc::new(Library::new(std::path::PathBuf::new(), Vec::new(), models.clone()).unwrap());
    let listing = Listing {
        context: Some(512),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::default(),
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port: 1,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("ears", listing, upstream));
    let gate = Arc::new(AppState {
        models,
        library,
        speech: Arc::new(Speech::new(vec!["ears".to_owned(), "fast".to_owned()])),
        ..gate(true)
    });
    gate.speech.finished(false);
    let list = get(&gate, "/v1/models").await;
    let ids: Vec<&str> = list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["ears", "fast"]);
    let status = get(&gate, "/admin/status").await;
    assert_eq!(status["models"], json!(["ears", "fast"]));
    // The local model is a chat model: both rows are ready.
    assert_eq!(status["endpoints"][0]["ready"], true);
    assert_eq!(status["endpoints"][3]["ready"], true);
}
