use super::proof;
use crate::http::Gate;
use crate::http::tests::call;
use crate::http::tests::gate;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
/// `POST /admin/identity` from `peer` with `headers` and `body`.
fn asking(peer: &str, headers: &[(&str, &str)], body: &str) -> Request {
    let mut builder = Request::post("/admin/identity").header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::from(body.to_owned())).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn body(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

const CHALLENGE: &str = "what do ya want for nothing?";

#[test]
fn s3_17_the_proof_is_hmac_sha256_of_the_challenge_keyed_with_the_key() {
    // RFC 4231, test case 2.
    assert_eq!(
        proof("Jefe", CHALLENGE),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
    assert_ne!(proof("Jefe2", CHALLENGE), proof("Jefe", CHALLENGE));
}

#[tokio::test]
async fn s3_17_s3_2_a_program_here_gets_the_proof_without_a_key_whatever_trust_says() {
    for trust_loopback in [true, false] {
        let gate = Arc::new(Gate {
            trust_loopback,
            ..gate(true)
        });
        let sent = json!({"challenge": CHALLENGE}).to_string();
        for headers in [
            &[][..],
            &[("content-type", "application/json")][..],
            &[("origin", "http://127.0.0.1:8081")][..],
            &[("authorization", "Bearer the-key")][..],
        ] {
            let answer = call(&gate, asking("127.0.0.1:5000", headers, &sent)).await;
            assert_eq!(
                answer.status(),
                StatusCode::OK,
                "{trust_loopback} {headers:?}"
            );
            assert_eq!(
                body(answer).await,
                json!({
                    "proof": proof("the-key", CHALLENGE),
                    "pid": std::process::id(),
                    "version": env!("CARGO_PKG_VERSION"),
                }),
                "{trust_loopback} {headers:?}"
            );
        }
    }
}

#[tokio::test]
async fn s3_17_s3_1_s3_4_s3_19_who_is_refused() {
    let gate = Arc::new(gate(true));
    gate.allowed_sites.set(&["http://app.example".to_owned()]);
    let sent = json!({"challenge": CHALLENGE}).to_string();
    // Another computer: the bare 403, with or without the key (S-3.4).
    for headers in [&[][..], &[("authorization", "Bearer the-key")][..]] {
        let answer = call(&gate, asking("192.168.1.20:5000", headers, &sent)).await;
        assert_eq!(answer.status(), StatusCode::FORBIDDEN);
        assert_eq!(answer.headers()["content-length"], "0");
    }
    // A key that is presented is judged (S-3.1).
    let wrong = call(
        &gate,
        asking("127.0.0.1:5000", &[("x-api-key", "nope")], &sent),
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        body(wrong).await["error"]["message"],
        "Incorrect API key provided."
    );
    // Another website is refused (S-3.18); a listed one must send the key.
    let other = call(
        &gate,
        asking(
            "127.0.0.1:5000",
            &[("origin", "http://evil.example")],
            &sent,
        ),
    )
    .await;
    assert_eq!(other.status(), StatusCode::FORBIDDEN);
    let listed = [("origin", "http://app.example")];
    let keyless = call(&gate, asking("127.0.0.1:5000", &listed, &sent)).await;
    assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED);
    let keyed = [listed[0], ("authorization", "Bearer the-key")];
    let answer = call(&gate, asking("127.0.0.1:5000", &keyed, &sent)).await;
    assert_eq!(answer.status(), StatusCode::OK);
}

#[tokio::test]
async fn s3_17_a_bad_challenge_is_400_malformed_request() {
    let gate = Arc::new(gate(true));
    let shortest = "x".repeat(16);
    let longest = "é".repeat(512);
    for good in [&shortest, &longest] {
        let sent = json!({"challenge": good}).to_string();
        let answer = call(&gate, asking("127.0.0.1:5000", &[], &sent)).await;
        assert_eq!(answer.status(), StatusCode::OK);
    }
    for sent in [
        String::new(),
        "not json".to_owned(),
        "[]".to_owned(),
        "{}".to_owned(),
        json!({"challenge": 12_345_678_901_234_567_u64}).to_string(),
        json!({"challenge": "x".repeat(15)}).to_string(),
        json!({"challenge": "x".repeat(513)}).to_string(),
        json!({"challenge": "é".repeat(513)}).to_string(),
    ] {
        let answer = call(&gate, asking("127.0.0.1:5000", &[], &sent)).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{sent}");
        let error = body(answer).await;
        assert_eq!(error["error"]["code"], "malformed_request", "{sent}");
        assert_eq!(error["error"]["type"], "invalid_request_error", "{sent}");
    }
}
