//! One live session's connection after the upgrade (C-9.1 to C-9.3):
//! `session.created` first, then each client event read and answered, the
//! interim passes every `[stt] interval_ms`, and the items' results as they
//! finish. Ported from the socket loop of Vinnie's
//! `stt/api/src/realtime/route.rs`, without its test-only send and failure
//! switches (the stand-in's script makes the failures).
//!
//! The session ends when the client closes, when a send is not taken
//! within 500 ms, when the Gateway cannot go on (an `internal_error` event,
//! then a close with code 1011, decision 625), and when the Gateway stops:
//! the stop cancels the runtime's sessions (S-1.24), which get a close with
//! code 1001 before the connection is dropped.

use crate::speech::realtime::Registration;
use crate::speech::realtime::session::Session;
use crate::speech::realtime::session::SessionError;
use crate::speech::realtime::session_error;
use crate::speech::realtime::wire::ClientError;
use crate::speech::realtime::wire::ClientEvent;
use crate::speech::realtime::wire::ServerEvent;
use crate::speech::runtime::Lease;
use axum::extract::ws::CloseFrame;
use axum::extract::ws::Message;
use axum::extract::ws::WebSocket;
use axum::extract::ws::close_code;
use futures_util::StreamExt as _;
use std::time::Duration;
/// How long a client may take to read an event before it is dropped.
const SEND_DEADLINE: Duration = Duration::from_millis(500);
/// How often finished passes are collected.
const COMPLETION_POLL: Duration = Duration::from_millis(10);

/// Runs a new session holding the place `registration` on `socket` until
/// it ends; `engine` is its runtime.
pub(in crate::speech) async fn run(
    mut socket: WebSocket,
    registration: Registration,
    engine: Lease,
) {
    let mut session = Session::new(registration, engine.clone());
    let created = session.created_event();
    if !send_event(&mut socket, &created).await {
        return;
    }
    let mut completions = tokio::time::interval(COMPLETION_POLL);
    completions.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let interval = engine.interval();
    let mut interims = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
    interims.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let going_on = tokio::select! {
            biased;
            // The Gateway is stopping: a close saying so (1001), then the
            // connection is dropped.
            () = engine.cancelled() => {
                let close = CloseFrame {
                    code: close_code::AWAY,
                    reason: "the gateway is stopping".into(),
                };
                send_message(&mut socket, Message::Close(Some(close))).await;
                return;
            }
            _ = completions.tick() => collect(&mut socket, &mut session).await,
            _ = interims.tick() => match session.schedule_interim() {
                Ok(()) => true,
                Err(error) => {
                    end_session(&mut socket, &mut session, &error).await;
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

/// Sends what finished passes give: refusals from cancelled passes, the
/// interim update, landed accurate text and the items' results.
async fn collect(socket: &mut WebSocket, session: &mut Session) -> bool {
    if let Err(error) = session.reap_canceled().await {
        let error = session_error(&error, None);
        if !send_client_error(socket, session, error).await {
            return false;
        }
    }
    if session.interim_finished() {
        let update = session.finish_interim().await;
        if !send_update(socket, session, update).await {
            return false;
        }
        if let Err(error) = session.catch_up_interim() {
            end_session(socket, session, &error).await;
            return false;
        }
    }
    let update = session.finalized_update();
    if !send_update(socket, session, update).await {
        return false;
    }
    match session.finish_ready().await {
        Ok(events) => send_events(socket, &events).await,
        Err(error) => {
            end_session(socket, session, &error).await;
            false
        }
    }
}

/// Ends a session the Gateway cannot continue: the fixed `internal_error`
/// event, then a close with code 1011; the end is logged once at error
/// level.
async fn end_session(socket: &mut WebSocket, session: &mut Session, error: &SessionError) {
    let client_error = ClientError::internal(None);
    session.log_end("internal_error", error);
    if send_client_error(socket, session, client_error).await {
        let close = CloseFrame {
            code: close_code::ERROR,
            reason: "the gateway ended the session".into(),
        };
        send_message(socket, Message::Close(Some(close))).await;
    }
}

async fn handle_message(socket: &mut WebSocket, session: &mut Session, message: Message) -> bool {
    match message {
        Message::Text(text) => handle_text(socket, session, text.as_str()).await,
        Message::Binary(_) => {
            let error = ClientError::request(
                "invalid_frame",
                "Realtime client events must be JSON text",
                None,
                None,
            );
            send_client_error(socket, session, error).await
        }
        // The WebSocket library answers pings itself.
        Message::Ping(_) | Message::Pong(_) => true,
        Message::Close(_) => false,
    }
}

async fn handle_text(socket: &mut WebSocket, session: &mut Session, text: &str) -> bool {
    let event = match crate::speech::realtime::wire::parse(text) {
        Ok(event) => event,
        Err(error) => return send_client_error(socket, session, error).await,
    };
    let result = match event {
        ClientEvent::SessionUpdate { patch, .. } => {
            session.update(patch);
            Ok(vec![session.updated_event()])
        }
        ClientEvent::Append { event_id, audio } => match session.append(audio).await {
            Ok(()) => Ok(Vec::new()),
            // The append's task failed: the input is gone, so the session
            // cannot go on (decision 625).
            Err(error) if ends_session(&error) => {
                end_session(socket, session, &error).await;
                return false;
            }
            Err(error) => Err(session_error(&error, event_id)),
        },
        ClientEvent::Clear { event_id } => session
            .clear()
            .map(|()| vec![session.cleared_event()])
            .map_err(|error| session_error(&error, event_id)),
        ClientEvent::Commit { event_id } => commit_events(session)
            .await
            .map_err(|error| session_error(&error, event_id)),
    };
    match result {
        Ok(events) => send_events(socket, &events).await,
        Err(error) => send_client_error(socket, session, error).await,
    }
}

/// Whether a client event's failure leaves the session unable to go on.
fn ends_session(error: &SessionError) -> bool {
    matches!(error, SessionError::AppendTaskFailed)
}

/// The events of a commit: the interim update that had finished, the
/// committed item, a plain client's last words and any results held.
async fn commit_events(session: &mut Session) -> Result<Vec<ServerEvent>, SessionError> {
    let ready_interim = if session.interim_finished() {
        session.finish_interim().await?
    } else {
        None
    };
    let receipt = session.commit()?;
    let mut events = ready_interim.into_iter().collect::<Vec<_>>();
    events.extend(session.committed_events(&receipt));
    events.extend(session.take_pending_interim(&receipt.item_id));
    events.extend(session.drain_events());
    Ok(events)
}

async fn send_update(
    socket: &mut WebSocket,
    session: &mut Session,
    update: Result<Option<ServerEvent>, SessionError>,
) -> bool {
    match update {
        Ok(Some(event)) => send_event(socket, &event).await,
        Ok(None) => true,
        Err(error) => send_client_error(socket, session, session_error(&error, None)).await,
    }
}

async fn send_events(socket: &mut WebSocket, events: &[ServerEvent]) -> bool {
    for event in events {
        if !send_event(socket, event).await {
            return false;
        }
    }
    true
}

async fn send_client_error(
    socket: &mut WebSocket,
    session: &mut Session,
    error: ClientError,
) -> bool {
    let event = error.into_server_event(&session.next_event_id());
    send_text(socket, event.to_string()).await
}

async fn send_event(socket: &mut WebSocket, event: &ServerEvent) -> bool {
    match serde_json::to_string(event) {
        Ok(text) => send_text(socket, text).await,
        Err(_) => false,
    }
}

async fn send_text(socket: &mut WebSocket, text: String) -> bool {
    send_message(socket, Message::Text(text.into())).await
}

async fn send_message(socket: &mut WebSocket, message: Message) -> bool {
    tokio::time::timeout(SEND_DEADLINE, socket.send(message))
        .await
        .is_ok_and(|sent| sent.is_ok())
}

#[cfg(test)]
#[path = "socket-tests.rs"]
mod tests;
