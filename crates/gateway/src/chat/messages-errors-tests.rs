//! S-4.8: errors in Anthropic's shape on the Anthropic routes.

use super::early_event;
use super::own_event;
use super::response;
use super::stream_event;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
async fn body(answer: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn failure(status: u16) -> ApiError {
    ApiError::new(
        StatusCode::from_u16(status).unwrap(),
        ErrorType::Server,
        crate::http::error::ErrorCode::InternalError,
        "what went wrong",
    )
}

#[tokio::test]
async fn s4_8_s4_19_every_status_gets_its_anthropic_type() {
    let types = [
        (400, "invalid_request_error"),
        (401, "authentication_error"),
        (403, "permission_error"),
        (404, "not_found_error"),
        (409, "conflict_error"),
        (413, "request_too_large"),
        (429, "rate_limit_error"),
        (529, "overloaded_error"),
        (500, "api_error"),
        (502, "api_error"),
        (503, "api_error"),
        (504, "api_error"),
        (422, "api_error"),
    ];
    for (status, kind) in types {
        let answer = response(failure(status));
        assert_eq!(answer.status().as_u16(), status);
        assert_eq!(
            answer.headers().get("content-type").unwrap(),
            "application/json"
        );
        assert_eq!(
            body(answer).await,
            json!({"type": "error", "request_id": null,
                "error": {"type": kind, "message": "what went wrong"}}),
            "{status}"
        );
    }
}

#[tokio::test]
async fn s4_8_retry_after_is_kept() {
    let answer = response(failure(503).retry_after());
    assert_eq!(answer.headers().get("retry-after").unwrap(), "5");
    let answer = response(failure(429).with_retry_after(HeaderValue::from_static("30")));
    assert_eq!(answer.headers().get("retry-after").unwrap(), "30");
    let length = answer.headers().get("content-length").cloned().unwrap();
    let text = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(length, text.len().to_string().as_str());
}

#[tokio::test]
async fn s4_8_s16_14_a_body_already_in_anthropic_s_shape_passes_as_it_came() {
    let own = br#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"},"request_id":"req_1"}"#;
    let error = failure(529).with_passed_body(own.to_vec());
    let answer = response(error);
    assert_eq!(answer.status().as_u16(), 529);
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(&bytes[..], own);
    // A provider body in another shape is made Anthropic's, from its message.
    let other = failure(502).with_passed_body(b"<html>bad gateway</html>".to_vec());
    assert_eq!(
        body(response(other)).await,
        json!({"type": "error", "request_id": null,
            "error": {"type": "api_error", "message": "what went wrong"}})
    );
}

#[test]
fn s4_8_s8_2_an_early_stream_s_error_is_event_error() {
    let event = early_event(&failure(504));
    assert_eq!(
        String::from_utf8(event.to_vec()).unwrap(),
        "event: error\ndata: {\"type\":\"error\",\"request_id\":null,\"error\":{\"type\":\"api_error\",\"message\":\"what went wrong\"}}\n\n"
    );
    let own = b"{\n  \"type\": \"error\",\n  \"error\": {\"type\": \"rate_limit_error\", \"message\": \"slow\"}\n}";
    let event = early_event(&failure(429).with_passed_body(own.to_vec()));
    assert_eq!(
        String::from_utf8(event.to_vec()).unwrap(),
        "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\",\"message\":\"slow\"}}\n\n"
    );
}

#[test]
fn s4_8_s8_8_a_model_server_s_error_event_becomes_event_error() {
    let converted = |error: Value| {
        let data = json!({"error": error}).to_string();
        let event = format!("data: {data}\n\n");
        String::from_utf8(stream_event(event.as_bytes(), &data).unwrap()).unwrap()
    };
    let expect = |kind: &str, message: &str| {
        format!(
            "event: error\ndata: {}\n\n",
            json!({"type": "error", "request_id": null, "error": {"type": kind, "message": message}})
        )
    };
    assert_eq!(
        converted(
            json!({"code": 400, "message": "the request exceeds the available context size", "type": "exceed_context_size_error", "n_ctx": 4096})
        ),
        expect(
            "invalid_request_error",
            "the request exceeds the available context size"
        )
    );
    assert_eq!(
        converted(json!({"message": "bad", "type": "invalid_request_error"})),
        expect("invalid_request_error", "bad")
    );
    assert_eq!(
        converted(json!({"code": 400, "message": "four hundred"})),
        expect("invalid_request_error", "four hundred")
    );
    assert_eq!(
        converted(json!({"message": "slow down", "type": "rate_limit_error"})),
        expect("rate_limit_error", "slow down")
    );
    assert_eq!(
        converted(json!({"code": 500, "message": "boom", "type": "server_error"})),
        expect("api_error", "boom")
    );
    assert_eq!(
        converted(json!("plain text")),
        expect("api_error", "plain text")
    );
    // Already Anthropic's: passed as it came.
    let own = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
    let data = own.lines().nth(1).unwrap().strip_prefix("data: ").unwrap();
    assert_eq!(stream_event(own.as_bytes(), data).unwrap(), own.as_bytes());
    // Not an error event, or not JSON: not this rule's.
    assert_eq!(
        stream_event(b"data: {\"type\":\"ping\"}\n\n", "{\"type\":\"ping\"}"),
        None
    );
    assert_eq!(stream_event(b"data: nope\n\n", "nope"), None);
}

#[test]
fn s4_8_s8_7_the_gateway_s_own_stream_error_is_event_error() {
    assert_eq!(
        own_event("no reply within 2 s"),
        "event: error\ndata: {\"type\":\"error\",\"request_id\":null,\"error\":{\"type\":\"api_error\",\"message\":\"no reply within 2 s\"}}\n\n"
    );
}
