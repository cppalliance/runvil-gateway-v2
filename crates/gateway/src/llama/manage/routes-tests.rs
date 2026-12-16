use super::*;
use axum::body::to_bytes;
use serde::Serializer;
/// A value that cannot be written as JSON.
struct Unwritable;

impl serde::Serialize for Unwritable {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("cannot be written"))
    }
}

#[tokio::test]
async fn s13_28_an_answer_that_cannot_be_written_is_a_500_error() {
    let answer = written(&Unwritable);
    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = to_bytes(answer.into_body(), 1 << 16).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["error"]["type"], "server_error");
    assert_eq!(body["error"]["code"], "internal_error");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cannot be written"),
        "{body}"
    );
    // A value that can be written: 200 with it.
    let fine = written(&serde_json::json!({"a": 1}));
    assert_eq!(fine.status(), StatusCode::OK);
}
