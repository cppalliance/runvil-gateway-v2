use super::wanted;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
fn body(text: &str) -> Request {
    Request::builder()
        .method("POST")
        .uri("/admin/switch-profile")
        .header("content-type", "application/json")
        .body(Body::from(text.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn c7_3_the_body_names_a_profile_or_null() {
    assert_eq!(
        wanted(body("{\"name\": \"work\"}")).await.unwrap(),
        Some("work".to_owned())
    );
    assert_eq!(wanted(body("{\"name\": null}")).await.unwrap(), None);
}

#[tokio::test]
async fn c7_3_a_malformed_body_is_400_switch_failed() {
    for text in ["", "[]", "{}", "{\"name\": 3}", "{\"name\": [\"a\"]}", "{"] {
        let error = wanted(body(text)).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{text}");
        assert_eq!(
            error.object()["code"],
            serde_json::json!("switch_failed"),
            "{text}"
        );
    }
}

#[test]
fn c7_3_the_documented_example_is_a_switch_body() {
    let example: super::SwitchRequest =
        serde_json::from_str(include_str!("examples/switch_profile-request.json")).unwrap();
    assert_eq!(example.name.as_deref(), Some("work"));
}

#[test]
fn c7_3_c11_2_a_failed_background_task_is_blocking_task_failed() {
    let error = crate::http::error::ApiError::task_failed(
        "saving the profile selection",
        "the task panicked",
    );
    assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        error.object()["code"],
        serde_json::json!("blocking_task_failed")
    );
}
