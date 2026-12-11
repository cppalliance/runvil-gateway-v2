use super::checked;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
/// The answer to the body `body`, as JSON, or the refusal's status and
/// error object.
async fn answer(body: &[u8]) -> Result<Value, (StatusCode, Value)> {
    checked(body)
        .await
        .map(|checked| serde_json::to_value(checked).unwrap())
        .map_err(|error| (error.status(), error.object()))
}

#[tokio::test]
async fn s11_22_s11_20_a_template_is_checked_without_loading_anything() {
    let passes = json!({"valid": true, "error": null});
    for body in [
        json!({"template": "{% for m in messages %}{{ m.content }}{% endfor %}"}),
        json!({"template": ""}),
        json!({"template": " \n "}),
        json!({"template": null}),
        json!({}),
        json!({"template": "a".repeat(524_288)}),
    ] {
        assert_eq!(
            answer(body.to_string().as_bytes()).await,
            Ok(passes.clone())
        );
    }
    assert_eq!(
        answer(br#"{"template": "{% if x %}\n{% endif %}{% endif %}"}"#).await,
        Ok(json!({"valid": false, "error": "Line 2: syntax error: unknown statement endif"}))
    );
}

#[tokio::test]
async fn s11_22_a_body_that_is_not_a_template_is_refused() {
    let (status, error) = answer(b"{not json").await.unwrap_err();
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["type"], "invalid_request_error");
    assert_eq!(error["code"], "malformed_request");
    for body in [&br#"{"template": 4}"#[..], br#"{"template": ["x"]}"#] {
        let (status, error) = answer(body).await.unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(error["code"], "malformed_request");
        assert_eq!(error["message"], "`template` must be a string");
    }
    let (status, _) = answer(b"[1]").await.unwrap_err();
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let large = json!({"template": "a".repeat(524_289)}).to_string();
    let (status, error) = answer(large.as_bytes()).await.unwrap_err();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["type"], "invalid_request_error");
    assert_eq!(error["code"], "chat_template_too_large");
    assert_eq!(
        error["message"],
        "Chat template exceeds the 524288-byte limit."
    );
}

#[tokio::test]
async fn e2_2_the_documented_examples_are_answered_as_shown() {
    let request = include_str!("examples/validate_chat_template-request.json");
    let typed: super::CheckRequest = serde_json::from_str(request).unwrap();
    assert!(typed.template.is_some_and(|template| !template.is_empty()));
    let shown: Value =
        serde_json::from_str(include_str!("examples/validate_chat_template.json")).unwrap();
    assert_eq!(answer(request.as_bytes()).await, Ok(shown));
}
