use super::BODY_LIMIT;
use super::BODY_READ_LIMIT;
use super::json_type;
use super::read_json_within;
use axum::body::Body;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use futures_util::StreamExt as _;
use futures_util::stream;
use std::time::Duration;
use std::time::Instant;
fn typed(values: &[&str]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for value in values {
        headers.append("content-type", HeaderValue::from_str(value).unwrap());
    }
    headers
}

fn code(error: &super::ApiError) -> String {
    error.object()["code"].as_str().unwrap().to_owned()
}

#[test]
fn a_body_with_no_type_or_a_json_type_is_read() {
    for values in [
        &[][..],
        &["application/json"][..],
        &["Application/JSON"][..],
        &["application/json; charset=utf-8"][..],
        &["application/json;charset=UTF-8"][..],
        &["  application/json  "][..],
        &["application/merge-patch+json"][..],
        &["application/vnd.api+json; charset=utf-8"][..],
        &["application/json", "application/json"][..],
    ] {
        assert_eq!(json_type(&typed(values)), Ok(()), "{values:?}");
    }
}

#[test]
fn a_body_whose_type_is_not_json_is_refused_with_415() {
    for values in [
        &["text/plain"][..],
        &["text/plain;charset=UTF-8"][..],
        &["application/x-www-form-urlencoded"][..],
        &["multipart/form-data; boundary=x"][..],
        &["text/json"][..],
        &["application/jsonx"][..],
        &["application/+json"][..],
        &["application/json+x"][..],
        &[""][..],
        &["application/json", "text/plain"][..],
    ] {
        let error = json_type(&typed(values)).unwrap_err();
        assert_eq!(
            error.status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{values:?}"
        );
        assert_eq!(code(&error), "unsupported_media_type");
        assert_eq!(error.object()["type"], "invalid_request_error");
        assert_eq!(
            error.object()["message"],
            "the request body must be JSON: send it with Content-Type: application/json"
        );
    }
}

#[tokio::test]
async fn the_body_is_read_whole_and_a_refused_type_reads_nothing() {
    let read = read_json_within(
        &typed(&["application/json"]),
        Body::from("{\"a\":1}"),
        BODY_READ_LIMIT,
        BODY_LIMIT,
    )
    .await
    .unwrap();
    assert_eq!(read, b"{\"a\":1}");
    let read = read_json_within(
        &HeaderMap::new(),
        Body::from("{}"),
        BODY_READ_LIMIT,
        BODY_LIMIT,
    )
    .await
    .unwrap();
    assert_eq!(read, b"{}");
    let error = read_json_within(
        &typed(&["text/plain"]),
        Body::from("{}"),
        BODY_READ_LIMIT,
        BODY_LIMIT,
    )
    .await
    .unwrap_err();
    assert_eq!(code(&error), "unsupported_media_type");
}

#[tokio::test]
async fn a_body_that_stops_arriving_is_refused_with_408() {
    assert_eq!(BODY_READ_LIMIT, Duration::from_secs(60));
    let first: Result<&'static [u8], std::io::Error> = Ok(b"{\"a\":");
    let stalled = stream::iter([first]).chain(stream::pending());
    let started = Instant::now();
    let error = read_json_within(
        &HeaderMap::new(),
        Body::from_stream(stalled),
        Duration::from_millis(200),
        BODY_LIMIT,
    )
    .await
    .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(error.status(), StatusCode::REQUEST_TIMEOUT);
    assert_eq!(code(&error), "request_timeout");
}

#[tokio::test]
async fn a_body_over_the_limit_is_refused_with_413() {
    let piece = vec![b' '; 1024 * 1024];
    let pieces = (0..65).map(move |_| Ok::<_, std::io::Error>(piece.clone()));
    let error = read_json_within(
        &HeaderMap::new(),
        Body::from_stream(stream::iter(pieces)),
        BODY_READ_LIMIT,
        BODY_LIMIT,
    )
    .await
    .unwrap_err();
    assert_eq!(error.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(code(&error), "request_too_large");
}

#[tokio::test]
async fn s2_29_the_limit_is_the_requests_own() {
    let parts = |limit: Option<usize>| {
        let mut request = axum::http::Request::new(());
        if let Some(limit) = limit {
            request.extensions_mut().insert(super::BodyLimit(limit));
        }
        request.into_parts().0
    };
    let two_mib = || Body::from(vec![b' '; 2 * 1024 * 1024]);
    let error = super::read_json(&parts(Some(1024 * 1024)), two_mib())
        .await
        .unwrap_err();
    assert_eq!(error.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let message = error.object()["message"].as_str().unwrap().to_owned();
    assert!(
        message.contains("larger than 1 MB (server.max_request_mb)"),
        "{message}"
    );
    assert!(super::read_json(&parts(None), two_mib()).await.is_ok());
}
