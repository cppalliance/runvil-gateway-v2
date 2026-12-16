//! The routes the docs area signs up: for any caller with the key or the
//! sign-in cookie, `GET /openapi.json` and the settings schema
//! `GET /admin/schema`; and the page that shows both, `GET /docs`,
//! admitted like the Settings page (this computer only, no key
//! needed for the page itself, decision 520).

use std::sync::Arc;

use axum::extract::Request;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;

use super::config_schema::{MEDIA, schema as settings_schema};
use super::openapi::{Document, document};
use crate::http::AppState;
use crate::http::error::{ApiError, ErrorType, json};
use crate::http::registry::operation::{Answer, Content, Marks, Operation, Tag, schema};
use crate::http::registry::{Access, ROUTES, Route, now};
use gateway_secrets::Scope;

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static OPENAPI: Route = Route {
    method: "GET",
    pattern: "/openapi.json",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: openapi,
    lists_problems: false,
    doc: Operation {
        id: "get_openapi_document",
        description: "Gives this OpenAPI 3.1 document: every route the Gateway serves, with its parameters, request body, answers, error envelope, sign-in methods and marks. \
            It is made from the same definitions the Gateway builds its routes from, so it always matches the running Gateway. \
            It changes nothing. \
            Read it to learn which operation to call and how before calling one.",
        tag: Tag::Docs,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The document.",
            content: Content::Json {
                schema: schema::<Document>,
                example: include_str!("examples/get_openapi_document.json"),
            },
        }],
    },
};

/// `GET /openapi.json`: the document, made from every route.
fn openapi(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    now(match document(&ROUTES) {
        Ok(made) => json(StatusCode::OK, made.into_bytes()),
        Err(problem) => ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorType::Server,
            crate::http::error::ErrorCode::InternalError,
            problem,
        )
        .into_response(),
    })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CONFIG_SCHEMA: Route = Route {
    method: "GET",
    pattern: "/admin/schema",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: config_schema,
    lists_problems: false,
    doc: Operation {
        id: "get_config_schema",
        description: "Gives the settings schema: gateway.toml described in JSON Schema 2020-12, in the JSON shape get_config shows as config and stage_config takes. \
            Each section and key has its type, its words, its default, its allowed values or range, and the marks x-applies (when a change takes effect), x-changeable false (changed only by editing the file), writeOnly (a secret) and x-no-effect (accepted and kept with no effect). \
            It is made from the same lists the Gateway checks the settings with, and it changes nothing. \
            Read it before writing a configuration with stage_config; it holds no setting's value, so use get_config for those.",
        tag: Tag::Docs,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The schema (the example shows a part of it).",
            content: Content::JsonAs {
                media: MEDIA,
                schema: schema::<Document>,
                example: include_str!("examples/get_config_schema.json"),
            },
        }],
    },
};

/// `GET /admin/schema`: the settings schema, made from the key lists.
fn config_schema(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    now(match settings_schema() {
        Ok(made) => {
            let mut response = json(StatusCode::OK, made.into_bytes());
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static(MEDIA));
            response
        }
        Err(problem) => ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorType::Server,
            crate::http::error::ErrorCode::InternalError,
            problem,
        )
        .into_response(),
    })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static DOCS_PAGE: Route = Route {
    method: "GET",
    pattern: "/docs",
    access: Access::ThisComputerNoKey,
    scope: Scope::None,
    handler: docs_page,
    lists_problems: false,
    doc: Operation {
        id: "get_docs_page",
        description: "Gives the API reference page for a browser: this document's routes grouped by tag, with their descriptions, examples, marks and a filter box, and the settings reference made from get_config_schema. \
            It loads nothing from another site and changes nothing. \
            Like the Settings page it is for this computer only and needs no key, but the data it shows is read with the Settings page's sign-in cookie, so open Settings from the tray first. \
            Programs should read get_openapi_document and get_config_schema instead.",
        tag: Tag::Docs,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The page.",
            content: Content::Text {
                media: "text/html",
                example: "<!doctype html>",
            },
        }],
    },
};

/// `GET /docs`: the API reference page, one of the page's own
/// files, with S-3.13's headers.
fn docs_page(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    now(crate::web::answer(crate::web::DOCS))
}
