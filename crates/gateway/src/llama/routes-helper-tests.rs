use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::ModelKind;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::server::Server;
use crate::llama::template_check::Thinking;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
const DEFAULT: &str = "unsloth/bge-small-en-v1.5";

fn asked(method: &str, uri: &str, key: bool) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8081");
    if key {
        builder = builder.header("authorization", "Bearer the-key");
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn answer(gate: &Arc<AppState>, method: &str, uri: &str) -> (u16, Value) {
    let response = call(gate, asked(method, uri, true)).await;
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// `name` is ready, its model server a program that only waits.
fn ready(gate: &AppState, name: &str) {
    assert!(gate.models.try_begin(name, State::Loading));
    #[cfg(windows)]
    let child = Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    #[cfg(not(windows))]
    let child = Command::new("sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let server = Arc::new(Server::for_tests(name, child));
    gate.models.started(name, &server);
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
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(gate.models.ready(name, listing, upstream));
}

fn state_of(gate: &AppState, name: &str) -> Option<State> {
    gate.models.state(name).map(|(state, _)| state)
}

#[tokio::test]
async fn s15_40_the_state_names_the_default_and_tells_whether_it_runs() {
    let gate = Arc::new(gate(true));
    let want = json!({
        "embedding_model": DEFAULT, "gguf_repo": "unsloth/bge-small-en-v1.5-GGUF",
        "default_model": DEFAULT, "default_gguf_repo": "unsloth/bge-small-en-v1.5-GGUF",
        "custom": false, "loaded": false, "helper_loaded": false, "device": "auto",
    });
    assert_eq!(
        answer(&gate, "GET", "/admin/embedding-model").await,
        (200, want.clone())
    );
    // The helper added and running.
    let name = gate.loads.add_helper(0);
    ready(&gate, &name);
    let (_, body) = answer(&gate, "GET", "/admin/embedding-model").await;
    assert_eq!(body["loaded"], true);
    assert_eq!(body["helper_loaded"], true);
    assert_eq!(body["custom"], false);
}

#[tokio::test]
async fn s15_40_a_custom_model_and_the_device_are_shown() {
    let gate = Arc::new(gate(true));
    gate.loads
        .set_embedding_model(Some(" org/embed:Q8_0 ".to_owned()));
    gate.loads.set_loading(crate::settings::live::Loading {
        embedding_device: crate::settings::live::EmbeddingDevice::Cpu,
        ..crate::settings::live::Loading::default()
    });
    let (status, body) = answer(&gate, "GET", "/admin/embedding-model").await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        json!({
            "embedding_model": "org/embed:Q8_0", "gguf_repo": "org/embed-GGUF",
            "default_model": DEFAULT, "default_gguf_repo": "unsloth/bge-small-en-v1.5-GGUF",
            "custom": true, "loaded": false, "helper_loaded": false, "device": "cpu",
        })
    );
    // A configured model of that name that runs answers for it: `loaded`
    // and `helper_loaded` both say so, though no helper was added.
    ready(&gate, "org/embed:Q8_0");
    let (_, body) = answer(&gate, "GET", "/admin/embedding-model").await;
    assert_eq!(
        (body["loaded"].clone(), body["helper_loaded"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(gate.models.helper_name(), None);
}

#[tokio::test]
async fn s15_40_s15_41_s15_42_a_keyless_request_is_refused() {
    let gate = Arc::new(gate(true));
    for (method, uri) in [
        ("GET", "/admin/embedding-model"),
        ("GET", "/admin/embedding-model/resolve?model=a/b"),
        ("POST", "/admin/embedding-model/unload"),
    ] {
        let response = call(&gate, asked(method, uri, false)).await;
        assert_eq!(response.status(), 401, "{uri}");
    }
}

#[tokio::test]
async fn s15_42_the_unload_route_stops_the_helper_even_mid_reply_and_answers_the_state() {
    let gate = Arc::new(gate(true));
    let name = gate.loads.add_helper(0);
    ready(&gate, &name);
    let _answering = gate.models.request(&name);
    let (status, body) = answer(&gate, "POST", "/admin/embedding-model/unload").await;
    assert_eq!(status, 200);
    assert_eq!(body["loaded"], false);
    assert_eq!(body["helper_loaded"], false);
    assert_eq!(state_of(&gate, &name), Some(State::Unloaded));
    // The helper stays in the model list: the next request starts it.
    assert_eq!(gate.models.helper_name().as_deref(), Some(DEFAULT));
    // With no helper there is nothing to do.
    let gate = Arc::new(self::gate(true));
    let (status, body) = answer(&gate, "POST", "/admin/embedding-model/unload").await;
    assert_eq!((status, body["helper_loaded"].clone()), (200, json!(false)));
}

#[tokio::test]
async fn s15_42_a_configured_model_that_answers_for_the_setting_is_not_touched() {
    let gate = Arc::new(gate(true));
    ready(&gate, DEFAULT);
    let (status, body) = answer(&gate, "POST", "/admin/embedding-model/unload").await;
    assert_eq!(status, 200);
    assert_eq!(body["loaded"], true);
    assert_eq!(state_of(&gate, DEFAULT), Some(State::Ready));
}

#[tokio::test]
async fn s15_41_a_name_that_fails_the_shape_checks_is_a_malformed_request() {
    let gate = Arc::new(gate(true));
    let shape = "local.embedding_model: the Gateway runs embedding models as GGUF files in the model server; give org/repo or org/repo:QUANT";
    let length = "local.embedding_model must be a Hugging Face repo id of 1 to 512 characters";
    let long = "a".repeat(513);
    for (query, message) in [
        ("", length),
        ("model=", length),
        ("model=%20%20", length),
        ("model=a%0Ab%2Fc", length),
        (&format!("model={long}%2Fb"), length),
        ("model=justaname", shape),
        ("model=a%2Fb%2Fc", shape),
    ] {
        let (status, body) = answer(
            &gate,
            "GET",
            &format!("/admin/embedding-model/resolve?{query}"),
        )
        .await;
        assert_eq!(status, 400, "{query}");
        assert_eq!(body["error"]["code"], "malformed_request", "{query}");
        assert_eq!(body["error"]["message"], message, "{query}");
    }
}

#[tokio::test]
async fn s15_41_files_that_cannot_be_planned_give_null_fields_and_the_reason() {
    // The test Gateway has no Hugging Face to ask.
    let gate = Arc::new(gate(true));
    let (status, body) = answer(
        &gate,
        "GET",
        "/admin/embedding-model/resolve?model=org%2Fembed%3AQ8_0",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["model"], "org/embed:Q8_0");
    for key in ["repo", "files", "size_bytes"] {
        assert_eq!(body[key], Value::Null, "{key}");
    }
    assert_eq!(body["on_disk"], false);
    let error = body["error"].as_str().unwrap();
    assert!(
        error.starts_with("No GGUF embedder found for \"org/embed:Q8_0\" in org/embed-GGUF: "),
        "{error}"
    );
}

#[tokio::test]
async fn s15_41_the_model_comes_back_as_given_spaces_and_all() {
    let gate = Arc::new(gate(true));
    let (status, body) = answer(
        &gate,
        "GET",
        "/admin/embedding-model/resolve?model=%20org%2FEmbed%3Aq8_0%20",
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(body["model"], " org/Embed:q8_0 ");
}
