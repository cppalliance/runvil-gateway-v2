use super::ApiError;
use super::ErrorItem;
use super::ErrorType;
use axum::http::StatusCode;
/// The JSON body of `error`'s answer.
async fn body(error: ApiError) -> serde_json::Value {
    let bytes = axum::body::to_bytes(error.into_response().into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn e1_5_a_refusal_lists_its_problems_beside_the_contract_fields() {
    let error = ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::ConfigWriteRejected,
        "two problems",
    )
    .with_errors(vec![
        ErrorItem::new("/config/local/max_queue".to_owned(), "a".to_owned(), None),
        ErrorItem::new(String::new(), "b".to_owned(), Some("Do this.")),
    ]);
    assert_eq!(
        body(error).await,
        serde_json::json!({"error": {
            "message": "two problems",
            "type": "invalid_request_error",
            "code": "config_write_rejected",
            "errors": [
                {"pointer": "/config/local/max_queue", "message": "a", "hint": null},
                {"pointer": "", "message": "b", "hint": "Do this."}
            ]
        }})
    );
}

#[tokio::test]
async fn e1_5_structured_adds_the_request_as_a_whole_and_keeps_a_list() {
    let error = ApiError::malformed("the body is not JSON").structured();
    assert_eq!(
        body(error.clone()).await["error"]["errors"],
        serde_json::json!([{"pointer": "", "message": "the body is not JSON", "hint": null}])
    );
    assert_eq!(error.object()["errors"][0]["pointer"], "");
    let kept = ApiError::malformed("m")
        .with_errors(vec![ErrorItem::new("/x".to_owned(), "m".to_owned(), None)])
        .structured();
    assert_eq!(body(kept).await["error"]["errors"][0]["pointer"], "/x");
    // Other routes' refusals keep the contract's envelope alone (C-11.1).
    assert!(
        body(ApiError::route_not_found()).await["error"]
            .get("errors")
            .is_none()
    );
}

#[tokio::test]
async fn d620_a_locked_caller_is_told_the_seconds_left_rounded_up() {
    use std::time::Duration;
    for (left, seconds) in [
        (Duration::from_secs(60), "60"),
        (Duration::from_millis(59_001), "60"),
        (Duration::from_millis(1), "1"),
        (Duration::ZERO, "1"),
        (Duration::from_secs(3600), "3600"),
    ] {
        let response = ApiError::too_many_wrong_keys(left).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()["retry-after"], seconds);
        assert!(!response.headers().contains_key("www-authenticate"));
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"error": {
                "message": format!("Too many wrong API keys from your address: try again in {seconds} seconds."),
                "type": "rate_limit_error",
                "code": "too_many_wrong_keys"
            }})
        );
    }
}
