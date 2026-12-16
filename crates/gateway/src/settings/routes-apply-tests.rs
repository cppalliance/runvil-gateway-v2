//! E-1.3: an apply refused after a hand edit is 409 `config_file_changed`.

use axum::http::StatusCode;

use super::refused;
use crate::settings::apply::Refusal;

#[tokio::test]
async fn e1_3_an_apply_after_a_hand_edit_is_409_config_file_changed() {
    let message = "gateway.toml was changed by hand after these changes were staged: stage them again or revert them.";
    let response = refused(Refusal::Changed(message.to_owned()));
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["error"]["code"], "config_file_changed");
    assert_eq!(body["error"]["type"], "invalid_request_error");
    assert_eq!(body["error"]["message"], message);
    assert_eq!(
        body["error"]["errors"],
        serde_json::json!([{"pointer": "", "message": message, "hint": null}])
    );
}
