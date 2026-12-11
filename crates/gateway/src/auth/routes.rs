//! The route the sign-in area signs up: `GET /auth?key=<key>` (C-8.3,
//! S-3.3), for callers on this computer only (C-10.4). It reads the key
//! from its query, never from the headers.

use crate::http::Gate;
use crate::http::error::ApiError;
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
use crate::http::registry::operation::secret;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::LOCATION;
use axum::http::header::SET_COOKIE;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use std::sync::Arc;
use subtle::ConstantTimeEq as _;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static AUTH: Route = Route {
    method: "GET",
    pattern: "/auth",
    access: Access::ThisComputerRouteChecks,
    scope: Scope::None,
    handler: auth,
    lists_problems: false,
    doc: Operation {
        id: "sign_in_browser",
        description: "Signs a browser on this computer in to the Settings page: with the Gateway's key in the query it answers 302 to the page and sets the sign-in cookie. \
            With a missing or wrong key it answers 401 and sets no cookie. \
            The key travels in the address, so only the tray's Open Settings uses it; programs send the key in a header on each call instead.",
        tag: Tag::Access,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "key",
            description: "The Gateway's key.",
            required: true,
            schema: secret,
            example: "the-gateways-key",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 302,
            description: "Signed in: sent to the Settings page with the sign-in cookie.",
            content: Content::Empty,
        }],
    },
};

/// Where a signed-in browser is sent: the page (S-3.3).
const PAGE: &str = "/config/";

/// `GET /auth?key=<key>`: with the Gateway's key, `302 Found` to the page
/// with `Cache-Control: no-store` and the sign-in cookie; with a missing or
/// wrong key, 401 `unauthorized` and no cookie (S-3.3).
fn auth(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { answer(&gate, &request) })
}

/// The answer to `GET /auth` (see [`auth`]).
fn answer(gate: &Gate, request: &Request) -> Response {
    let key = gate.key.as_str();
    let presented = crate::auth::query_value(request.uri().query().unwrap_or_default(), "key");
    match presented {
        None => ApiError::missing_key().into_response(),
        Some(presented) if !bool::from(presented.as_bytes().ct_eq(key.as_bytes())) => {
            ApiError::wrong_key().into_response()
        }
        // The cookie is ASCII letters, digits and `;= `, always a valid
        // header value; were it not, nothing is set.
        Some(_) => match HeaderValue::from_str(&gate.session.set_cookie(key)) {
            Ok(cookie) => signed_in(cookie),
            Err(_) => bare(StatusCode::INTERNAL_SERVER_ERROR),
        },
    }
}

/// The `302` to the page that sets `cookie`.
fn signed_in(cookie: HeaderValue) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::FOUND;
    let headers = response.headers_mut();
    headers.insert(LOCATION, HeaderValue::from_static(PAGE));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(SET_COOKIE, cookie);
    headers.insert(CONTENT_LENGTH, HeaderValue::from(0usize));
    response
}

use crate::auth::identity::challenge;
use crate::auth::identity::proof;
use schemars::JsonSchema;
use serde::Serialize;

use crate::http::body::read_json;
use crate::http::error::json;

use crate::http::registry::operation::RequestBody;

use crate::http::registry::operation::schema;

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static IDENTITY_IDENTITY: Route = Route {
    method: "POST",
    pattern: "/admin/identity",
    access: Access::ThisComputerKeyless,
    scope: Scope::None,
    handler: identity,
    lists_problems: false,
    doc: Operation {
        id: "identify_gateway",
        description: "Proves this is the real Gateway before an app sends it its key: send a random challenge of 16 to 512 characters, and compare proof with HMAC-SHA256 of the challenge's UTF-8 bytes keyed with the Gateway's key, as 64 lower-case hexadecimal digits. \
            A program that does not know the key cannot make the proof. \
            It needs no key or sign-in, only a caller on this computer, and changes nothing. \
            pid and version are as in the discovery file.",
        tag: Tag::Access,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<IdentityRequest>,
            example: include_str!("examples/identify_gateway-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The proof, with the Gateway's process id and version.",
            content: Content::Json {
                schema: schema::<IdentityAnswer>,
                example: include_str!("examples/identify_gateway.json"),
            },
        }],
    },
};

/// What `POST /admin/identity` takes.
#[derive(JsonSchema)]
#[schemars(rename = "IdentityRequest")]
#[expect(dead_code, reason = "only its shape is used, for the documentation")]
struct IdentityRequest {
    /// A random challenge of 16 to 512 characters.
    challenge: String,
}

/// The proof.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "IdentityProof")]
struct IdentityAnswer {
    /// HMAC-SHA256 of the challenge's UTF-8 bytes keyed with the Gateway's
    /// key, as 64 lower-case hexadecimal digits.
    proof: String,
    /// The Gateway's process id, as in the discovery file.
    pid: u32,
    /// The Gateway's version, as in the discovery file.
    version: &'static str,
}

/// `POST /admin/identity`.
fn identity(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, body) = request.into_parts();
        let asked = read_json(&parts, body)
            .await
            .and_then(|bytes| challenge(&bytes));
        let challenge = match asked {
            Ok(challenge) => challenge,
            Err(error) => return error.into_response(),
        };
        let answer = IdentityAnswer {
            proof: proof(gate.key.as_str(), &challenge),
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION"),
        };
        json(
            StatusCode::OK,
            serde_json::to_vec(&answer).unwrap_or_default(),
        )
    })
}

use crate::auth::named_keys::Created;
use crate::auth::named_keys::KeyScope;
use crate::auth::named_keys::Revoked;
use crate::auth::named_keys::Row;
use crate::auth::named_keys::WriteError;
use serde_json::Map;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::http::error::ErrorItem;
use crate::http::error::ErrorType;

use crate::http::registry::operation::piece;

use crate::http::registry::Params;

use crate::settings::change_log::Action;
use crate::settings::change_log::KeyFacts;
use crate::settings::stage::review::By;
/// The longest name, in characters.
const KEYS_MAX_NAME: usize = 64;

/// The list's path.
const KEYS_ALL: &str = "/admin/api-keys";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static KEYS_CREATE: Route = Route {
    method: "POST",
    pattern: KEYS_ALL,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: create,
    lists_problems: true,
    doc: Operation {
        id: "create_api_key",
        description: "Makes a new named API key for one program, at once (not staged): it opens what its scope allows (read, stage or admin; admin when none is given), until it expires or is revoked. \
            The answer is the only place the key is ever shown: the Gateway keeps only its SHA-256 hash in api-keys.toml, so copy it now. \
            name is 1 to 64 characters and may repeat; scope never changes; expires_at is an RFC 3339 time in the future, or null for never. \
            The Gateway's own key (server.api_key) is not one of these and cannot be made or revoked here.",
        tag: Tag::Access,
        marks: Marks::AT_ONCE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<CreateRequest>,
            example: include_str!("examples/create_api_key-request.json"),
        }),
        answers: &[Answer {
            status: 201,
            description: "The new key, shown this once, with its row.",
            content: Content::Json {
                schema: schema::<CreateAnswer>,
                example: include_str!("examples/create_api_key.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static KEYS_LIST: Route = Route {
    method: "GET",
    pattern: KEYS_ALL,
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: list,
    lists_problems: true,
    doc: Operation {
        id: "list_api_keys",
        description: "Lists the named API keys, oldest first: each one's id, name, hint (its first 3 characters and last 4), scope, creation time, expiry, whether it has expired and when it last admitted a request (to the minute). \
            It never shows a key or its hash, and changes nothing. \
            The Gateway's own key is not listed.",
        tag: Tag::Access,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Every named key.",
            content: Content::Json {
                schema: schema::<ListAnswer>,
                example: include_str!("examples/list_api_keys.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static KEYS_REVOKE: Route = Route {
    method: "DELETE",
    pattern: "/admin/api-keys/{id}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: revoke,
    lists_problems: true,
    doc: Operation {
        id: "revoke_api_key",
        description: "Revokes one named API key at once: it stops working on the next request, and the other keys keep working. \
            An unknown id is 404 api_key_not_found. \
            It cannot be undone: make a new key instead.",
        tag: Tag::Access,
        marks: Marks::DESTRUCTIVE,
        path: &[piece(
            "id",
            "The key's id, as list_api_keys gives it.",
            "3f9a0c2e7b1d4a65",
        )],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The key is revoked.",
            content: Content::Json {
                schema: schema::<RevokeAnswer>,
                example: include_str!("examples/revoke_api_key.json"),
            },
        }],
    },
};

/// What `POST /admin/api-keys` takes.
#[derive(JsonSchema)]
#[schemars(rename = "ApiKeyRequest")]
#[expect(dead_code, reason = "only its shape is used, for the documentation")]
struct CreateRequest {
    /// The key's name: 1 to 64 characters, not blank; names may repeat.
    name: String,
    /// What it may do: `read`, `stage` or `admin` (E-1.18); `admin`
    /// when left out or null.
    scope: Option<KeyScope>,
    /// When it stops working: an RFC 3339 time in the future, or null for
    /// never.
    expires_at: Option<String>,
}

/// The create answer: the row and the key, shown only here.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ApiKeyCreated")]
struct CreateAnswer {
    /// The key's id, which revokes it.
    id: String,
    /// Its name.
    name: String,
    /// The key itself: `rvgw-` and 48 lower-case hexadecimal digits. Shown
    /// only in this answer.
    key: String,
    /// Its first 3 characters, `…` and its last 4.
    hint: String,
    /// What it may do (E-1.18).
    scope: KeyScope,
    /// When it was made (RFC 3339).
    created_at: String,
    /// When it stops working (RFC 3339), or null for never.
    expires_at: Option<String>,
}

/// The list's answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ApiKeyList")]
struct ListAnswer {
    /// Every named key, oldest first.
    keys: Vec<Row>,
}

/// The revoke answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ApiKeyRevoked")]
struct RevokeAnswer {
    /// The id of the key revoked.
    revoked: String,
}

/// `POST /admin/api-keys`.
fn create(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, body) = request.into_parts();
        let bytes = match read_json(&parts, body).await {
            Ok(bytes) => bytes,
            Err(error) => return error.structured().into_response(),
        };
        let (name, scope, expires_at) = match asked(&bytes, OffsetDateTime::now_utc()) {
            Ok(asked) => asked,
            Err(error) => return error.into_response(),
        };
        match gate.named_keys.create(&name, scope, expires_at) {
            Ok(created) => {
                tracing::info!("made the named API key {}", created.row.id);
                let row = &created.row;
                logged(
                    &gate,
                    Action::ApiKeyCreate,
                    &parts.extensions,
                    (&row.id, &row.name, row.scope),
                );
                created_answer(created)
            }
            Err(failed) => write_failed(&failed),
        }
    })
}

/// The 201 for `created`, never stored by the browser.
fn created_answer(created: Created) -> Response {
    let Created { row, key } = created;
    let answer = CreateAnswer {
        id: row.id,
        name: row.name,
        key: key.as_str().to_owned(),
        hint: row.hint,
        scope: row.scope,
        created_at: row.created_at,
        expires_at: row.expires_at,
    };
    let mut response = json(
        StatusCode::CREATED,
        serde_json::to_vec(&answer).unwrap_or_default(),
    );
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// `GET /admin/api-keys`.
fn list(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let answer = ListAnswer {
            keys: gate.named_keys.rows(),
        };
        json(
            StatusCode::OK,
            serde_json::to_vec(&answer).unwrap_or_default(),
        )
    })
}

/// `DELETE /admin/api-keys/{id}`.
fn revoke(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let id = request
            .extensions()
            .get::<Params>()
            .and_then(|params| params.get("id"))
            .unwrap_or_default()
            .to_owned();
        match gate.named_keys.revoke(&id) {
            Ok(Revoked::Done(name, scope)) => {
                tracing::info!("revoked the named API key {id}");
                logged(
                    &gate,
                    Action::ApiKeyRevoke,
                    request.extensions(),
                    (&id, &name, scope),
                );
                json(
                    StatusCode::OK,
                    serde_json::to_vec(&RevokeAnswer { revoked: id }).unwrap_or_default(),
                )
            }
            Ok(Revoked::NotFound) => not_found(&id).into_response(),
            Err(failed) => write_failed(&failed),
        }
    })
}

/// Logs `action` on the key `(id, name, scope)` by the caller of a
/// request with `extensions` (E-1.19).
fn logged(
    gate: &Gate,
    action: Action,
    extensions: &axum::http::Extensions,
    (id, name, scope): (&str, &str, KeyScope),
) {
    let key = KeyFacts {
        id: id.to_owned(),
        name: name.to_owned(),
        scope: scope.name(),
    };
    gate.view.log_key(action, &By::of(extensions), key);
}

/// 404 `api_key_not_found` for `id`.
fn not_found(id: &str) -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorType::InvalidRequest,
        "api_key_not_found",
        format!("there is no named API key with the id {id:?}: list_api_keys gives the ids"),
    )
    .structured()
}

/// 500 `config_write_error`: the file was not written, nothing changed.
fn write_failed(failed: &WriteError) -> Response {
    tracing::error!("the named API keys were not changed: {}", failed.0);
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        "config_write_error",
        format!("the named API keys were not changed: {}", failed.0),
    )
    .into_response()
}

/// The name, scope and expiry the create body `bytes` asks for, judged
/// at `now`.
///
/// # Errors
///
/// 400 `malformed_request` listing every problem (E-1.5): not a JSON
/// object, a field other than `name`, `scope` and `expires_at`, a name
/// that is missing, not text, blank or over 64 characters, a scope that is
/// not `read`, `stage`, `admin` or null (E-1.17), an `expires_at` that is
/// not text or null, cannot be read as RFC 3339 or is already past.
pub(crate) fn asked(
    bytes: &[u8],
    now: OffsetDateTime,
) -> Result<(String, KeyScope, Option<OffsetDateTime>), ApiError> {
    let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(bytes) else {
        return Err(refused(vec![problem(
            "",
            "the body must be a JSON object with name, scope and expires_at",
        )]));
    };
    let mut problems: Vec<ErrorItem> = object
        .keys()
        .filter(|key| !matches!(key.as_str(), "name" | "scope" | "expires_at"))
        .map(|other| {
            problem(
                &format!("/{}", escaped(other)),
                &format!("unknown field `{other}`: the body takes name, scope and expires_at"),
            )
        })
        .collect();
    let name = name_of(&object, &mut problems);
    let scope = scope_of(&object, &mut problems);
    let expires_at = expiry_of(&object, now, &mut problems);
    if problems.is_empty() {
        Ok((name, scope, expires_at))
    } else {
        Err(refused(problems))
    }
}

/// The body's name, or its problem added to `problems`.
fn name_of(object: &Map<String, Value>, problems: &mut Vec<ErrorItem>) -> String {
    let wrong = match object.get("name") {
        None => "name is missing: give the key a name of 1 to 64 characters",
        Some(Value::String(name)) if name.trim().is_empty() => {
            "name is blank: give the key a name of 1 to 64 characters"
        }
        Some(Value::String(name)) if name.chars().count() > KEYS_MAX_NAME => {
            "name is longer than 64 characters"
        }
        Some(Value::String(name)) => return name.clone(),
        Some(_) => "name must be text of 1 to 64 characters",
    };
    problems.push(problem("/name", wrong));
    String::new()
}

/// The body's scope (E-1.17): `admin` when left out or null, or its
/// problem added to `problems`.
fn scope_of(object: &Map<String, Value>, problems: &mut Vec<ErrorItem>) -> KeyScope {
    if let Some(found) = object.get("scope") {
        if found.is_null() {
            return KeyScope::Admin;
        }
        if let Some(scope) = found.as_str().and_then(KeyScope::named) {
            return scope;
        }
        problems.push(problem("/scope", "scope must be read, stage or admin"));
    }
    KeyScope::Admin
}

/// The body's expiry, or its problem added to `problems`.
fn expiry_of(
    object: &Map<String, Value>,
    now: OffsetDateTime,
    problems: &mut Vec<ErrorItem>,
) -> Option<OffsetDateTime> {
    let wrong = match object.get("expires_at") {
        None | Some(Value::Null) => return None,
        Some(Value::String(text)) => match OffsetDateTime::parse(text.trim(), &Rfc3339) {
            Ok(time) if time > now => return Some(time),
            Ok(_) => format!("expires_at {text:?} is already past: give a time in the future"),
            Err(_) => {
                format!("expires_at {text:?} is not an RFC 3339 time, such as 2027-01-31T00:00:00Z")
            }
        },
        Some(_) => "expires_at must be an RFC 3339 time or null".to_owned(),
    };
    problems.push(problem("/expires_at", &wrong));
    None
}

/// One problem at `pointer`.
fn problem(pointer: &str, message: &str) -> ErrorItem {
    ErrorItem::new(pointer.to_owned(), message.to_owned(), None)
}

/// `key` as one step of a JSON Pointer (RFC 6901).
fn escaped(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// 400 `malformed_request` listing `problems`, its message joining theirs.
fn refused(problems: Vec<ErrorItem>) -> ApiError {
    let message = problems
        .iter()
        .map(|problem| problem.message.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    ApiError::malformed(message).with_errors(problems)
}

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod routes_tests;
