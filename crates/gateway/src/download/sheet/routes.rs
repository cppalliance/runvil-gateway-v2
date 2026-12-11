//! The sheet's routes (S-16.30, S-16.31): `GET /admin/cloud-models` and
//! `POST /admin/cloud-models/refresh`, for this computer only (C-10.4),
//! with the key or the sign-in cookie.

use crate::download::sheet::Failure;
use crate::download::sheet::InUse;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::registry::Access;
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
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SHEET: Route = Route {
    method: "GET",
    pattern: "/admin/cloud-models",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: sheet,
    lists_problems: false,
    doc: Operation {
        id: "get_cloud_models",
        description: "Gives the Runvil cloud model sheet in use, as published: every online provider the sheet knows, with its OpenAI-compatible address and its models. \
            It changes nothing and downloads nothing. \
            While the first download runs it answers 503 `cloud_models_loading`; ask again a second later. \
            To download the sheet again now, use refresh_cloud_models.",
        tag: Tag::Online,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The sheet, as published.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: include_str!("examples/get_cloud_models.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REFRESH: Route = Route {
    method: "POST",
    pattern: "/admin/cloud-models/refresh",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: refresh,
    lists_problems: false,
    doc: Operation {
        id: "refresh_cloud_models",
        description: "Downloads the Runvil cloud model sheet again now, whatever the age of the copy kept, waits for it and gives the new sheet. \
            A refresh while a download runs waits for that one. \
            A failed download keeps the sheet in use. \
            To read the sheet without downloading, use get_cloud_models.",
        tag: Tag::Online,
        marks: Marks::AT_ONCE,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The new sheet, as published.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: include_str!("examples/get_cloud_models.json"),
            },
        }],
    },
};

/// The sheet's bytes as a JSON answer.
fn answer(in_use: &InUse) -> Response {
    let mut response = Response::new(axum::body::Body::from(in_use.bytes.clone()));
    response.headers_mut().insert(
        CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json"),
    );
    response
}

/// The 503 while the sheet is not there yet (S-16.30, S-16.31).
fn loading() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "cloud_models_loading",
        "the cloud model sheet is still downloading",
    )
}

/// The 502 for a failed download (S-16.30, S-16.31).
fn failed(failure: Failure) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        failure.code,
        failure.message,
    )
}

/// `GET /admin/cloud-models` (S-16.30).
fn sheet(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match gate.sheets.in_use() {
            Ok(in_use) => answer(&in_use),
            Err(None) => loading().into_response(),
            Err(Some(failure)) => failed(Failure {
                code: "cloud_models_unavailable",
                ..failure
            })
            .into_response(),
        }
    })
}

/// `POST /admin/cloud-models/refresh` (S-16.31).
fn refresh(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        if !gate.sheets.started() {
            return loading().into_response();
        }
        match gate.sheets.download().await {
            Ok(in_use) => answer(&in_use),
            Err(failure) => failed(failure).into_response(),
        }
    })
}
