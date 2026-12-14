//! The route the system area signs up: `GET /admin/system` (S-12.10), for
//! this computer only (C-10.4, S-3.4), with the key or the sign-in cookie
//! (S-3.6). Only the sign-in cookie sees the disk reading's folder (S-3.9).

use crate::http::Gate;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::Credential;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use gateway_platform::Report;
use linkme::distributed_slice;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SYSTEM: Route = Route {
    method: "GET",
    pattern: "/admin/system",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: system,
    lists_problems: false,
    doc: Operation {
        id: "get_system_report",
        description: "Reports this computer: processor cores, memory, the models folder's drive and its free space, and the graphics cards the model server can use. \
            It changes nothing. \
            The drive's folder is shown only to the Settings page signed in with its cookie; a program holding the key gets an empty `path`. \
            To learn whether a model fits, read this before calling load_model.",
        tag: Tag::Cards,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The computer and its cards.",
            content: Content::Json {
                schema: schema::<Report>,
                example: include_str!("examples/get_system_report.json"),
            },
        }],
    },
};

/// `GET /admin/system`: the computer and its cards (S-12.10).
fn system(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let paths = parts.extensions.get::<Credential>() == Some(&Credential::Cookie);
    Box::pin(async move {
        let report = gate.system.report(paths).await;
        json(
            StatusCode::OK,
            serde_json::to_vec(&report).unwrap_or_default(),
        )
    })
}
