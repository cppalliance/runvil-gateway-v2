//! The Gateway ending a session it cannot continue (decision 625): the fixed
//! `internal_error` event, then a close with code 1011.

use super::send_close;
use axum::extract::ws::WebSocketUpgrade;
use futures_util::StreamExt as _;
use gateway_speech::test_support::test_session_internal_close;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

#[tokio::test]
async fn s23_10_a_session_the_gateway_ends_gets_internal_error_then_close_1011() {
    let app = axum::Router::new().route(
        "/",
        axum::routing::get(|upgrade: WebSocketUpgrade| async move {
            upgrade.on_upgrade(|mut socket| async move {
                send_close(&mut socket, test_session_internal_close()).await;
            })
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(axum::serve(listener, app).into_future());
    let (mut client, _) = tokio_tungstenite::connect_async(format!("ws://{address}/"))
        .await
        .unwrap();
    let Some(Ok(Message::Text(text))) = client.next().await else {
        panic!("the error event comes first");
    };
    let event: serde_json::Value = serde_json::from_str(text.as_str()).unwrap();
    assert_eq!(
        event["error"],
        serde_json::json!({"type": "server_error", "code": "internal_error", "message": "Transcription failed"})
    );
    let Some(Ok(Message::Close(Some(close)))) = client.next().await else {
        panic!("then a close frame");
    };
    assert_eq!(close.code, CloseCode::Error);
    server.abort();
}
