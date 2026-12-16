//! `GET /health`'s body (S-4.15) and its `version` (S-4.14), through the
//! real route table: never refused for want of a key, `version` only for a
//! caller let in, and never more than the discovery probe reads (C-2.2).

use super::super::AppState;
use super::super::Listener;
use super::super::Served;
use super::super::respond;
use super::super::tests::call;
use super::super::tests::gate;
use crate::settings::LocalModel;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
/// `GET /health` from `peer` with `headers`.
fn health(peer: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::get("/health").header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// The answer's status, `Content-Length` and body.
async fn read(response: Response) -> (StatusCode, usize, Vec<u8>) {
    let status = response.status();
    let length = response.headers()["content-length"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, length, body)
}

/// The JSON body of `/health` from `peer` with `headers` on `gate`,
/// checked 200 with its `Content-Length`.
async fn body(gate: &Arc<AppState>, peer: &str, headers: &[(&str, &str)]) -> Value {
    let (status, length, body) = read(call(gate, health(peer, headers)).await).await;
    assert_eq!(status, StatusCode::OK, "{headers:?}");
    assert_eq!(length, body.len());
    serde_json::from_slice(&body).unwrap()
}

/// `[[local_model]]` entries named `names`, in this order.
fn entries(names: &[String]) -> Vec<LocalModel> {
    names
        .iter()
        .map(|name| LocalModel {
            name: name.clone(),
            ..LocalModel::default()
        })
        .collect()
}

const HERE: &str = "127.0.0.1:50000";

#[tokio::test]
async fn s4_15_health_lists_the_models_and_the_relay_and_says_ok() {
    let gate = Arc::new(gate(true));
    gate.library
        .set_local_models(entries(&["b".to_owned(), "a".to_owned()]));
    gate.models.loading("a");
    gate.models
        .failed("C:/models/Found-Q4_K_M.gguf", "it broke");
    let body = body(&gate, HERE, &[]).await;
    assert_eq!(body["status"], "ok");
    assert_eq!(
        body["models"],
        json!([
            {"id": "b", "state": "unloaded"},
            {"id": "a", "state": "loading"},
            {"id": "Found-Q4_K_M", "state": "failed"},
        ])
    );
    // Not Hugging Face's own address: the relay's path with this start's tag.
    let relay = body["hf_relay"].as_str().unwrap();
    let tag = relay.strip_prefix("/admin/hf/relay/").unwrap();
    assert_eq!(tag.len(), 12, "{relay}");
    assert!(
        tag.bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{relay}"
    );
    assert_eq!(
        body.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["status", "models", "hf_relay", "version"]
    );
}

#[tokio::test]
async fn s4_15_hf_relay_is_null_for_hugging_face_s_own_address() {
    let mut gate = gate(true);
    gate.hf = Arc::new(
        crate::hf::Hf::new(
            "https://huggingface.co".to_owned(),
            gateway_hf::OwnToken::default(),
            std::path::PathBuf::new(),
        )
        .unwrap(),
    );
    let body = body(&Arc::new(gate), HERE, &[]).await;
    assert_eq!(body["hf_relay"], Value::Null);
}

#[tokio::test]
async fn s4_14_s4_15_the_version_only_for_a_caller_let_in() {
    let gate = Arc::new(gate(false));
    let main = Served {
        policy: Arc::clone(&gate.policy),
        state: Arc::clone(&gate),
        table: super::super::tests::real_table(),
        listener: Listener::Main,
    };
    let cookie = {
        let mut request = Request::get("/auth?key=the-key")
            .header("host", "127.0.0.1:8081")
            .body(Body::empty())
            .unwrap();
        let peer: SocketAddr = HERE.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = respond(&main, request).await;
        assert_eq!(response.status(), StatusCode::FOUND);
        let set = response.headers()["set-cookie"].to_str().unwrap();
        set.split(';').next().unwrap().to_owned()
    };
    let version = json!(env!("CARGO_PKG_VERSION"));
    let other = "192.168.1.20:50000";
    for (peer, headers, shown) in [
        // Loopback trust would let it in (S-3.2).
        (HERE, vec![], true),
        (HERE, vec![("authorization", "Bearer the-key")], true),
        (HERE, vec![("x-api-key", "the-key")], true),
        (other, vec![("authorization", "Bearer the-key")], true),
        (
            HERE,
            vec![
                ("cookie", cookie.as_str()),
                ("sec-fetch-site", "same-origin"),
            ],
            true,
        ),
        // A wrong or missing key only leaves it out (the conductor's ruling 7).
        (HERE, vec![("authorization", "Bearer wrong")], false),
        (HERE, vec![("authorization", "Basic dXNlcjpwYXNz")], false),
        (HERE, vec![("x-api-key", "wrong")], false),
        (other, vec![], false),
        (HERE, vec![("sec-fetch-site", "cross-site")], false),
        // The cookie counts only with `Sec-Fetch-Site` same-origin or none.
        (
            HERE,
            vec![
                ("cookie", cookie.as_str()),
                ("sec-fetch-site", "cross-site"),
            ],
            false,
        ),
        (other, vec![("cookie", cookie.as_str())], false),
    ] {
        let body = body(&gate, peer, &headers).await;
        assert_eq!(body["status"], "ok", "{peer} {headers:?}");
        if shown {
            assert_eq!(body["version"], version, "{peer} {headers:?}");
        } else {
            assert!(body.get("version").is_none(), "{peer} {headers:?}");
        }
    }
    // With loopback trust off, a keyless program here is not let in.
    let off = super::super::tests::gate_with(
        8081,
        false,
        false,
        Arc::new(gateway_secrets::NamedKeys::for_tests()),
    );
    let body = body(&Arc::new(off), HERE, &[]).await;
    assert!(body.get("version").is_none());
    // Another site's page is still refused (S-3.18).
    let answer = call(&gate, health(HERE, &[("origin", "https://evil.example")])).await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn s4_15_c2_2_the_body_stays_under_60_kib_however_many_entries() {
    let gate = Arc::new(gate(true));
    let names: Vec<String> = (0..4000)
        .map(|n| format!("{n:05}-{}", "a-very-long-model-name-".repeat(10)))
        .collect();
    gate.library.set_local_models(entries(&names));
    let (status, length, bytes) = read(call(&gate, health(HERE, &[])).await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(length, bytes.len());
    assert!(bytes.len() <= 60 * 1024, "{} bytes", bytes.len());
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    // The first entries, in the file's order, as many as fit.
    let shown: Vec<&str> = body["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|model| model["id"].as_str().unwrap())
        .collect();
    assert!(shown.len() > 100, "{}", shown.len());
    assert!(shown.len() < names.len());
    assert_eq!(shown, names[..shown.len()]);
    // One more entry would not have fitted.
    assert!(bytes.len() + names[shown.len()].len() + 30 > 60 * 1024);
}
