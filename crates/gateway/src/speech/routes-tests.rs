use super::super::Speech;
use crate::http::Gate;
use crate::http::tests::call;
use crate::http::tests::gate;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use std::net::SocketAddr;
use std::sync::Arc;
/// `GET <target>` from a program on this computer, with `headers`.
fn asking(target: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::get(target).header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// The answer's status and body.
async fn answered(gate: &Arc<Gate>, request: Request) -> (StatusCode, Vec<u8>) {
    let answer: Response = call(gate, request).await;
    let status = answer.status();
    let body = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, body.to_vec())
}

const KEY: (&str, &str) = ("authorization", "Bearer the-key");

#[tokio::test]
async fn s23_1_a_query_other_than_exactly_intent_transcription_is_a_bare_400() {
    let gate = Arc::new(gate(true));
    for target in [
        "/v1/realtime",
        "/v1/realtime?",
        "/v1/realtime?intent=transcription&intent=transcription",
        "/v1/realtime?intent=transcription&intent=realtime",
        "/v1/realtime?intent=transcription&extra=1",
        "/v1/realtime?extra=1&intent=transcription",
        "/v1/realtime?intent=realtime",
        "/v1/realtime?intent=",
        "/v1/realtime?intent",
        "/v1/realtime?=transcription",
        "/v1/realtime?intent=transcription=extra",
        "/v1/realtime?intent=transcription&",
        "/v1/realtime?intent=%74ranscription",
        "/v1/realtime?Intent=transcription",
    ] {
        let (status, body) = answered(&gate, asking(target, &[KEY])).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{target}");
        assert!(body.is_empty(), "{target}: {body:?}");
    }
}

#[tokio::test]
async fn s23_1_without_speech_models_or_before_ready_a_bare_503() {
    let target = "/v1/realtime?intent=transcription";
    // No speech model in the profile chosen at start.
    let without = Arc::new(gate(true));
    // Speech models named, not loaded yet (S-23.5).
    let before_ready = Arc::new(Gate {
        speech: Arc::new(Speech::new(vec!["fast".to_owned(), "slow".to_owned()])),
        ..gate(true)
    });
    for gate in [without, before_ready] {
        let (status, body) = answered(&gate, asking(target, &[KEY])).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.is_empty(), "{body:?}");
        // The page's sign-in cookie, sent by the page itself, does as well
        // as the key (S-3.3).
        let set = gate.session.set_cookie(gate.key.as_str());
        let cookie = set.split(';').next().unwrap();
        let (status, _) = answered(
            &gate,
            asking(
                target,
                &[("cookie", cookie), ("sec-fetch-site", "same-origin")],
            ),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
}

#[tokio::test]
async fn s3_2_s3_6_the_live_connection_needs_the_key_from_this_computer_too() {
    let gate = Arc::new(gate(true));
    for target in [
        "/v1/realtime?intent=transcription",
        "/v1/realtime?intent=nothing",
    ] {
        let (status, body) = answered(&gate, asking(target, &[])).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{target}");
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"]["code"], "unauthorized", "{body}");
    }
    let wrong = ("authorization", "Bearer not-the-key");
    let (status, _) = answered(&gate, asking("/v1/realtime?intent=transcription", &[wrong])).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn s3_18_another_website_cannot_open_the_live_connection() {
    let gate = Arc::new(gate(true));
    for origin in ["http://evil.example", "null", "http://localhost:9999"] {
        for headers in [vec![("origin", origin)], vec![("origin", origin), KEY]] {
            let (status, body) =
                answered(&gate, asking("/v1/realtime?intent=transcription", &headers)).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{headers:?}");
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"]["code"], "origin_not_allowed", "{body}");
        }
    }
    // The Gateway's own address, with the key: past the check.
    let own = ("origin", "http://127.0.0.1:8081");
    let (status, _) = answered(
        &gate,
        asking("/v1/realtime?intent=transcription", &[own, KEY]),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

/// A Gateway whose speech is ready on the stand-in runtime.
fn ready_gate(test: &str) -> (crate::llama::scratch::Scratch, Arc<Gate>) {
    let scratch = crate::llama::scratch::Scratch::new(test);
    let (script, vad) = (scratch.join("fast.json"), scratch.join("vad.bin"));
    std::fs::write(&script, br#"{"words": ["ask"]}"#).unwrap();
    std::fs::write(&vad, b"stand-in").unwrap();
    let runtime = super::super::runtime::SpeechRuntime::build(
        super::super::stand_in::StandInFactory::new(script, None),
        super::super::engine::EnginePolicy::new(15, 500, false).unwrap(),
        Vec::new(),
        super::super::runtime::Silero::new(vad, Arc::new(super::super::stand_in::Loudness)),
    )
    .unwrap();
    let speech = Speech::new(vec!["fast".to_owned()]);
    assert!(speech.runtime.publish(runtime));
    speech.finished(false);
    let gate = Arc::new(Gate {
        speech: Arc::new(speech),
        ..gate(true)
    });
    (scratch, gate)
}

#[tokio::test]
async fn s23_1_once_ready_a_request_that_is_not_an_upgrade_is_a_bare_400() {
    let (_scratch, gate) = ready_gate("speech_route_not_an_upgrade");
    let target = "/v1/realtime?intent=transcription";
    // Upgrade headers alone, on a connection that cannot be upgraded.
    let upgrade = [
        KEY,
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    for headers in [&[KEY][..], &upgrade[..]] {
        let (status, body) = answered(&gate, asking(target, headers)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{headers:?}");
        assert!(body.is_empty(), "{body:?}");
    }
    assert_eq!(gate.speech.sessions.active(), 0, "no place is taken");
    let speech = Arc::clone(&gate.speech);
    tokio::task::spawn_blocking(move || speech.runtime.shutdown())
        .await
        .unwrap();
}
