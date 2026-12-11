//! The route live transcription signs up: `GET /v1/realtime` (C-9.1,
//! S-23.1), with the key or the page's sign-in cookie (the owner's answer,
//! PLAN-32.md question 3); a request from another website is refused before
//! it runs (S-3.18). Before the upgrade it answers bare statuses with no
//! body (S-23.1): a query other than exactly `intent=transcription`, 400;
//! speech not set up or not ready yet, 503; a request that is not a
//! WebSocket upgrade, 400; 8 sessions already open, 429. A session's messages
//! may reach 24 MiB, so an append over S-23.10's 15 MiB limit still gets
//! its error instead of a dropped connection (PLAN-32.md D12).

use crate::http::Gate;
use crate::http::error::bare;
use crate::http::registry::Access;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::speech::realtime as query;
use crate::speech::realtime::socket;
use axum::extract::FromRequestParts;
use axum::extract::Request;
use axum::extract::ws::WebSocketUpgrade;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REALTIME: Route = Route {
    method: "GET",
    pattern: "/v1/realtime",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: realtime,
    lists_problems: false,
    doc: Operation {
        id: "open_live_transcription",
        description: "Opens Workshop's live transcription connection (a WebSocket, OpenAI's Realtime transcription events): the caller streams microphone audio and gets back the words. \
            The query must be exactly `intent=transcription`; anything else answers a bare 400. \
            While speech is not set up (the running profile names no speech model) or not loaded yet, it answers a bare 503. \
            Speech loads once per start, in the background. \
            A request that is not a WebSocket upgrade answers a bare 400, and with 8 sessions already open a bare 429.",
        tag: Tag::Search,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "intent",
            description: "Always `transcription`, the only parameter.",
            required: true,
            schema: schema::<String>,
            example: "transcription",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 101,
            description: "The live connection, switched to the WebSocket protocol.",
            content: Content::Empty,
        }],
    },
};

/// The largest message a session takes (PLAN-32.md D12).
const MESSAGE_LIMIT: usize = 24 * 1024 * 1024;

/// `GET /v1/realtime`: the bare refusals, else the upgrade to a session.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the request by value"
)]
fn realtime(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let accepted = query::accepted(request.uri().query());
    let speech = Arc::clone(&gate.speech);
    let (mut parts, _) = request.into_parts();
    Box::pin(async move {
        if !accepted {
            return bare(StatusCode::BAD_REQUEST);
        }
        let Some(engine) = speech.lease() else {
            return bare(StatusCode::SERVICE_UNAVAILABLE);
        };
        let Ok(upgrade) = WebSocketUpgrade::from_request_parts(&mut parts, &()).await else {
            return bare(StatusCode::BAD_REQUEST);
        };
        let Some(registration) = speech.sessions.register() else {
            return bare(StatusCode::TOO_MANY_REQUESTS);
        };
        upgrade
            .max_message_size(MESSAGE_LIMIT)
            .max_frame_size(MESSAGE_LIMIT)
            .on_upgrade(move |connection| socket::run(connection, registration, engine))
            .into_response()
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;
