//! Axum WebSocket transport bridge for one live transcription session,
//! driving [`gateway_speech::RealtimeSession`] via its
//! `Notify` completion signal without fixed-interval polling.

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures_util::StreamExt as _;
use gateway_speech::{CloseReason, Lease, RealtimeSession, ServerEvent, SessionRegistration};
use std::time::Duration;

/// How long a client may take to read an event before it is dropped.
const SEND_DEADLINE: Duration = Duration::from_millis(500);

/// Runs a new session holding `registration` on `socket` until it ends;
/// `engine` is its runtime lease.
pub(super) async fn run(mut socket: WebSocket, registration: SessionRegistration, engine: Lease) {
    let mut session = RealtimeSession::new(registration, engine);
    let created = session.initial_event();
    if !send_event(&mut socket, &created).await {
        return;
    }
    let interval = session.interval();
    let mut interims = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
    interims.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let going_on = tokio::select! {
            biased;
            close = session.cancelled() => {
                send_close(&mut socket, close).await;
                return;
            }
            () = session.completed() => match session.collect_completions().await {
                Ok(events) => send_events(&mut socket, &events).await,
                Err(close) => {
                    send_close(&mut socket, close).await;
                    false
                }
            },
            _ = interims.tick() => match session.tick_interim() {
                Ok(()) => true,
                Err(close) => {
                    send_close(&mut socket, close).await;
                    false
                }
            },
            incoming = socket.next() => match incoming {
                Some(Ok(message)) => handle_message(&mut socket, &mut session, message).await,
                _ => false,
            },
        };
        if !going_on {
            return;
        }
    }
}

async fn handle_message(
    socket: &mut WebSocket,
    session: &mut RealtimeSession,
    message: Message,
) -> bool {
    match message {
        Message::Text(text) => match session.handle_text(text.as_str()).await {
            Ok(events) => send_events(socket, &events).await,
            Err(close) => {
                send_close(socket, close).await;
                false
            }
        },
        Message::Binary(_) => {
            let error = session.invalid_binary_frame_event();
            send_event(socket, &error).await
        }
        Message::Ping(_) | Message::Pong(_) => true,
        Message::Close(_) => false,
    }
}

pub(super) async fn send_close(socket: &mut WebSocket, close: CloseReason) {
    if !send_events(socket, &close.events).await {
        return;
    }
    let frame = CloseFrame {
        code: close.code,
        reason: close.reason.into(),
    };
    send_message(socket, Message::Close(Some(frame))).await;
}

async fn send_events(socket: &mut WebSocket, events: &[ServerEvent]) -> bool {
    for event in events {
        if !send_event(socket, event).await {
            return false;
        }
    }
    true
}

async fn send_event(socket: &mut WebSocket, event: &ServerEvent) -> bool {
    match serde_json::to_string(event) {
        Ok(text) => send_message(socket, Message::Text(text.into())).await,
        Err(_) => false,
    }
}

async fn send_message(socket: &mut WebSocket, message: Message) -> bool {
    tokio::time::timeout(SEND_DEADLINE, socket.send(message))
        .await
        .is_ok_and(|sent| sent.is_ok())
}

#[cfg(test)]
#[path = "socket-tests.rs"]
mod tests;
