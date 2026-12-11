//! Answers: the error envelope (C-11.1) and the bare refusals, each with a
//! `Content-Length` header and never chunked (C-2.2).

use axum::body::Body;
use axum::http::header::{ALLOW, CONTENT_LENGTH, CONTENT_TYPE, RETRY_AFTER, WWW_AUTHENTICATE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Serialize;

/// The error types of the envelope (C-11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) enum ErrorType {
    /// A missing or wrong key.
    #[serde(rename = "authentication_error")]
    Authentication,
    /// A request the Gateway cannot serve as asked.
    #[serde(rename = "invalid_request_error")]
    InvalidRequest,
    /// Too many requests.
    #[serde(rename = "rate_limit_error")]
    RateLimit,
    /// A failure on the Gateway's or the model server's side.
    #[serde(rename = "server_error")]
    Server,
}

/// E-3.5's refusal of new key text from a key that may not send keys.
pub(crate) const KEYS_NOT_ALLOWED: &str =
    "Keys can't be sent with this API key: the owner enters keys on the Settings page.";

/// A failure answered with the error envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApiError {
    status: StatusCode,
    kind: ErrorType,
    code: &'static str,
    message: String,
    /// The answer's `Retry-After`: `5` for a model not ready (C-11.3), or
    /// a provider's own (S-8.31).
    retry_after: Option<Box<HeaderValue>>,
    /// Whether a 401 carries `WWW-Authenticate: Bearer`: the Gateway's own
    /// refusals do, an upstream's passed on does not (S-3.12).
    challenge: bool,
    /// The field the refusal is about, where the spec names one (S-5.1).
    param: Option<&'static str>,
    /// The configuration's current revision, on a refusal for a stale one
    /// (E-1.2).
    revision: Option<Box<str>>,
    /// Every problem found, on an admin route's refusal (E-1.5).
    errors: Option<Box<[ErrorItem]>>,
    /// A provider's own error body, kept so the Anthropic routes can pass
    /// it on as it came (S-4.8, S-16.14).
    passed: Option<Box<[u8]>>,
}

/// One problem of an admin route's refusal (E-1.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "ErrorProblem")]
pub(crate) struct ErrorItem {
    /// Where the problem is: a JSON Pointer (RFC 6901) into the request
    /// body as sent, or empty when it is about the request as a whole.
    pub(crate) pointer: String,
    /// The problem's own message.
    pub(crate) message: String,
    /// One sentence on how to fix it, or null.
    pub(crate) hint: Option<String>,
}

impl ErrorItem {
    /// A problem at `pointer` with `message` and `hint`.
    pub(crate) fn new(pointer: String, message: String, hint: Option<&str>) -> Self {
        Self {
            pointer,
            message,
            hint: hint.map(str::to_owned),
        }
    }
}

/// The envelope's inner object, in the contract's order.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ErrorDetail")]
struct Inner<'a> {
    /// What went wrong, in a sentence.
    message: &'a str,
    /// The kind of failure.
    #[serde(rename = "type")]
    kind: ErrorType,
    /// A short code for the failure, such as `model_not_found`.
    code: &'a str,
    /// The request field the refusal is about, where there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    param: Option<&'a str>,
    /// The configuration's current revision, when a write named another
    /// (E-1.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<&'a str>,
    /// On the admin routes' refusals: every problem found, each with where
    /// it is in the request body as sent (E-1.5). `message` joins theirs.
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<&'a [ErrorItem]>,
}

/// The error envelope every refusal and failure is answered with (C-11.1).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ErrorEnvelope")]
struct Envelope<'a> {
    /// The failure.
    error: Inner<'a>,
}

/// The error envelope's shape, for the OpenAPI document (E-2.1).
pub(crate) fn envelope_schema(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<Envelope<'static>>()
}

impl ApiError {
    /// A failure with `status`, `kind`, `code` and `message`.
    pub(crate) fn new(
        status: StatusCode,
        kind: ErrorType,
        code: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            kind,
            code,
            message: message.into(),
            retry_after: None,
            challenge: true,
            param: None,
            revision: None,
            errors: None,
            passed: None,
        }
    }

    /// 500 `blocking_task_failed` when `work` failed for `reason` (C-11.2),
    /// logged as an error.
    pub(crate) fn task_failed(work: &str, reason: &str) -> Self {
        let message = format!("{work} failed: {reason}");
        tracing::error!("{message}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorType::Server,
            "blocking_task_failed",
            message,
        )
    }

    /// The same failure, about the request field `param` (S-5.1).
    pub(crate) fn with_param(mut self, param: &'static str) -> Self {
        self.param = Some(param);
        self
    }

    /// The same failure, naming the configuration's current `revision`
    /// (E-1.2).
    pub(crate) fn with_revision(mut self, revision: String) -> Self {
        self.revision = Some(revision.into_boxed_str());
        self
    }

    /// The same failure, listing `errors` (E-1.5).
    pub(crate) fn with_errors(mut self, errors: Vec<ErrorItem>) -> Self {
        self.errors = Some(errors.into_boxed_slice());
        self
    }

    /// The same failure with its list of problems (E-1.5): when it has
    /// none, one about the request as a whole (pointer `""`) with its own
    /// message.
    pub(crate) fn structured(mut self) -> Self {
        if self.errors.is_none() {
            self.errors = Some(Box::new([ErrorItem::new(
                String::new(),
                self.message.clone(),
                None,
            )]));
        }
        self
    }

    /// The same failure with its message rewritten by `rewrite`.
    pub(crate) fn map_message(mut self, rewrite: impl FnOnce(&str) -> String) -> Self {
        self.message = rewrite(&self.message);
        self
    }

    /// The same failure, answered with `Retry-After: 5` (C-11.3).
    pub(crate) fn retry_after(mut self) -> Self {
        self.retry_after = Some(Box::new(HeaderValue::from_static("5")));
        self
    }

    /// The same failure without the Gateway's `WWW-Authenticate` challenge:
    /// an upstream's own refusal passed on (S-3.12).
    pub(crate) fn without_challenge(mut self) -> Self {
        self.challenge = false;
        self
    }

    /// The same failure, answered with `Retry-After: <value>` (a
    /// provider's own, S-8.31).
    pub(crate) fn with_retry_after(mut self, value: HeaderValue) -> Self {
        self.retry_after = Some(Box::new(value));
        self
    }

    /// Its status.
    pub(crate) fn status(&self) -> StatusCode {
        self.status
    }

    /// Its message.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// The same failure, keeping `body`, the provider's own error body
    /// (S-16.14).
    pub(crate) fn with_passed_body(mut self, body: Vec<u8>) -> Self {
        self.passed = Some(body.into_boxed_slice());
        self
    }

    /// The provider's own error body, when kept.
    pub(crate) fn passed_body(&self) -> Option<&[u8]> {
        self.passed.as_deref()
    }

    /// Its code.
    pub(crate) fn code(&self) -> &'static str {
        self.code
    }

    /// Its envelope's `error` object as JSON (C-11.1).
    pub(crate) fn object(&self) -> serde_json::Value {
        let mut object = serde_json::json!({
            "message": self.message,
            "type": self.kind,
            "code": self.code,
        });
        if let Some(fields) = object.as_object_mut() {
            if let Some(param) = self.param {
                fields.insert("param".to_owned(), param.into());
            }
            if let Some(revision) = &self.revision {
                fields.insert("revision".to_owned(), (**revision).into());
            }
            if let Some(errors) = &self.errors {
                fields.insert(
                    "errors".to_owned(),
                    serde_json::to_value(errors).unwrap_or_default(),
                );
            }
        }
        object
    }

    /// 401 for a request with no key (S-3.1).
    pub(crate) fn missing_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            "unauthorized",
            "Missing API key: send Authorization: Bearer <key>.",
        )
    }

    /// 401 for a request with a key that is not the Gateway's (S-3.1).
    pub(crate) fn wrong_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            "unauthorized",
            "Incorrect API key provided.",
        )
    }

    /// 401 for a request with a named key past its expiry (S-3.16).
    pub(crate) fn expired_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            "unauthorized",
            "This API key has expired.",
        )
    }

    /// 401 for a request from this computer with no key that fails a
    /// condition of loopback trust, with S-3.2's `message`.
    pub(crate) fn keyless_refused(message: &'static str) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            "unauthorized",
            message,
        )
    }

    /// 403 for a request with the key but without the Settings page's
    /// sign-in cookie on a route for the page only (S-21.2).
    pub(crate) fn sign_in_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            "sign_in_required",
            "Only the Settings page can read this: open it in a browser from the tray.",
        )
    }

    /// 403 for staging or applying an edit that turns the public address
    /// on without the sign-in cookie (S-3.21).
    pub(crate) fn tunnel_owner_only() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            "sign_in_required",
            "Only the owner can turn on the public address: open the Settings page from the tray, or edit gateway.toml.",
        )
    }

    /// 403 for a key whose scope does not allow what was asked, `asked`
    /// (E-1.18), before the route runs.
    pub(crate) fn scope_refused(scope: &str, asked: &str) -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            "api_key_scope_refused",
            format!("This API key's scope ({scope}) does not allow this: {asked}."),
        )
    }

    /// 403 for new key text sent with a key that may not send keys
    /// (E-3.5).
    pub(crate) fn keys_not_allowed() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            "api_key_scope_refused",
            KEYS_NOT_ALLOWED,
        )
    }

    /// 403 for a request from a website that is neither the Gateway's own
    /// nor on the allow-list (S-3.18), naming the setting that would let it
    /// in (S-3.19).
    pub(crate) fn origin_not_allowed(origin: &str) -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            "origin_not_allowed",
            format!(
                "Requests from {origin} are not allowed: add it to server.cors_origins to let that website call the Gateway."
            ),
        )
    }

    /// 429 for a caller locked for too many wrong keys through the public
    /// address, for `left` more (the owner's decision 620): the seconds
    /// left, rounded up and at least 1, in the message and `Retry-After`.
    pub(crate) fn too_many_wrong_keys(left: std::time::Duration) -> Self {
        let seconds = (left.as_secs() + u64::from(left.subsec_nanos() > 0)).max(1);
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorType::RateLimit,
            "too_many_wrong_keys",
            format!("Too many wrong API keys from your address: try again in {seconds} seconds."),
        )
        .with_retry_after(HeaderValue::from(seconds))
    }

    /// 404 for a path no route serves (S-4.16, S-4.17).
    pub(crate) fn route_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            "route_not_found",
            "API endpoint not found",
        )
    }

    /// 405 for a path served with other methods (S-4.17).
    pub(crate) fn method_not_allowed(method: &str, path: &str) -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            ErrorType::InvalidRequest,
            "method_not_allowed",
            format!("Method {method} is not allowed on {path}"),
        )
    }

    /// 400 `malformed_request` with `message` (S-4.19).
    pub(crate) fn malformed(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorType::InvalidRequest,
            "malformed_request",
            message,
        )
    }

    /// The answer: the envelope, with `WWW-Authenticate: Bearer` on a 401
    /// and `Retry-After: 5` when asked for.
    pub(crate) fn into_response(self) -> Response {
        let envelope = Envelope {
            error: Inner {
                message: &self.message,
                kind: self.kind,
                code: self.code,
                param: self.param,
                revision: self.revision.as_deref(),
                errors: self.errors.as_deref(),
            },
        };
        let body = serde_json::to_vec(&envelope).unwrap_or_default();
        self.into_response_with(body)
    }

    /// The answer with `body` (JSON) in place of the envelope, with the
    /// same status and headers (an Anthropic route's shape, S-4.8).
    pub(crate) fn into_response_with(self, body: Vec<u8>) -> Response {
        let mut response = json(self.status, body);
        if self.status == StatusCode::UNAUTHORIZED && self.challenge {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        if let Some(value) = self.retry_after {
            response.headers_mut().insert(RETRY_AFTER, *value);
        }
        response
    }
}

/// A 405 answer naming the methods the path takes in `Allow` (S-4.17).
pub(crate) fn method_not_allowed(method: &str, path: &str, allowed: &[&str]) -> Response {
    let mut response = ApiError::method_not_allowed(method, path).into_response();
    if let Ok(value) = HeaderValue::from_str(&allowed.join(", ")) {
        response.headers_mut().insert(ALLOW, value);
    }
    response
}

#[cfg(test)]
#[path = "error-tests.rs"]
mod tests;

/// A JSON answer with `status` and `body`.
pub(crate) fn json(status: StatusCode, body: Vec<u8>) -> Response {
    let length = body.len();
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    response
}

/// An answer with `status` and an empty body, such as the `Host` check's
/// bare 403 (C-1.5, C-11.1).
pub(crate) fn bare(status: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from(0usize));
    response
}
