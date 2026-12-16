//! The routes the page's area signs up: `GET /config`
//! (a redirect to `/config/`), `GET /config/` (the page) and
//! `GET /config/{*rest}` (its other files). All three are for this
//! computer only, and a program on it needs no key.

use std::sync::Arc;

use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;

use crate::http::AppState;
use crate::http::registry::operation::{Answer, Content, Marks, Operation, Parameter, Tag, piece};
use crate::http::registry::{Access, Params, ROUTES, Route, now};
use gateway_secrets::Scope;

/// The words for the page's files' path.
const REST_PATH: &[Parameter] = &[piece(
    "rest",
    "The rest of the path, the name of one of the page's files; it may hold `/`.",
    "app.js",
)];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CONFIG: Route = Route {
    method: "GET",
    pattern: "/config",
    access: Access::ThisComputerNoKey,
    scope: Scope::None,
    handler: config,
    lists_problems: false,
    doc: Operation {
        id: "open_settings_page",
        description: "Sends a browser on to the Settings page at `/config/` with 302. \
            It changes nothing and needs no key from a program on this computer. \
            Programs that want data should call the `/admin/` routes instead.",
        tag: Tag::Pages,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 302,
            description: "Sent on to `/config/`.",
            content: Content::Empty,
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PAGE: Route = Route {
    method: "GET",
    pattern: "/config/",
    access: Access::ThisComputerNoKey,
    scope: Scope::None,
    handler: page,
    lists_problems: false,
    doc: Operation {
        id: "get_settings_page",
        description: "Gives the Settings page's HTML, which runs in a browser or in Workshop's panel. \
            It changes nothing and needs no key from a program on this computer. \
            The page itself reads its data from the `/admin/` routes with the sign-in cookie; programs should call those routes instead.",
        tag: Tag::Pages,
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

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PAGE_FILE: Route = Route {
    method: "GET",
    pattern: "/config/{*rest}",
    access: Access::ThisComputerNoKey,
    scope: Scope::None,
    handler: page_file,
    lists_problems: false,
    doc: Operation {
        id: "get_settings_page_file",
        description: "Gives one of the Settings page's own files, such as its script, styles or icons, or 404 for a file it does not have. \
            It changes nothing and needs no key from a program on this computer. \
            Only the page loads these; programs should call the `/admin/` routes instead.",
        tag: Tag::Pages,
        marks: Marks::READ,
        path: REST_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The file, with its media type.",
            content: Content::Text {
                media: "application/octet-stream",
                example: "(the file's bytes)",
            },
        }],
    },
};

/// `GET /config`: `302 Found` to `/config/`.
fn config(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    now(super::found("/config/"))
}

/// `GET /config/`: the page, with S-3.13's headers.
fn page(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    now(super::answer(super::INDEX))
}

/// `GET /config/<file>`: one of the page's files, or 404.
fn page_file(_: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let rest = request
            .extensions()
            .get::<Params>()
            .and_then(|params| params.get("rest"))
            .unwrap_or_default();
        super::answer(rest)
    })
}
