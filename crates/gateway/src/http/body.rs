//! Reading a route's JSON request body, the one way every route that takes
//! one reads it (the owner's milestone 8.1to
//! 62):
//!
//! - a `Content-Type` header that is present must say JSON
//!   (`application/json` or `application/<anything>+json`, any parameters
//!   such as `charset`, letter case ignored), else 415
//!   `unsupported_media_type`; a body with no `Content-Type` at all is
//!   still read, and Workshop's `application/json` always is;
//! - at most `[server] max_request_mb` (S-2.29, 64 MiB unless the settings
//!   say otherwise), else 413 `request_too_large`;
//! - a client that stops sending the body for 60 seconds gets 408
//!   `request_timeout`.
//!
//! A route the spec gives another body type (a multipart upload, a form
//! post) does not read its body here.

use std::time::Duration;

use axum::body::Body;
use axum::http::header::CONTENT_TYPE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use futures_util::StreamExt as _;

use super::error::{ApiError, ErrorType};

/// The largest body read when a request carries no [`BodyLimit`]: S-2.29's
/// default of 64 MiB.
pub(crate) const BODY_LIMIT: usize = 64 * 1024 * 1024;

/// How long a client may leave the body without sending more of it.
pub(crate) const BODY_READ_LIMIT: Duration = Duration::from_secs(60);

/// The largest body, in bytes (`[server] max_request_mb`, S-2.29): put in
/// every request's extensions before its route answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::http) struct BodyLimit(pub(crate) usize);

/// The body, once the request's headers (`parts`) allow it as JSON and it
/// arrived whole within its [`BodyLimit`] and [`BODY_READ_LIMIT`] between
/// pieces; else the refusal.
pub(crate) async fn read_json(parts: &Parts, body: Body) -> Result<Vec<u8>, ApiError> {
    let limit = parts
        .extensions
        .get::<BodyLimit>()
        .map_or(BODY_LIMIT, |limit| limit.0);
    read_json_within(&parts.headers, body, BODY_READ_LIMIT, limit).await
}

/// [`read_json`] with `wait` between pieces and at most `limit` bytes.
pub(crate) async fn read_json_within(
    headers: &HeaderMap,
    body: Body,
    wait: Duration,
    limit: usize,
) -> Result<Vec<u8>, ApiError> {
    json_type(headers)?;
    let mut stream = body.into_data_stream();
    let mut bytes = Vec::new();
    loop {
        let next = tokio::time::timeout(wait, stream.next())
            .await
            .map_err(|_| stalled(wait))?;
        let Some(chunk) = next else {
            return Ok(bytes);
        };
        let chunk = chunk.map_err(|error| {
            ApiError::malformed(format!("the request body could not be read: {error}"))
        })?;
        if bytes.len() + chunk.len() > limit {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::RequestTooLarge,
                format!(
                    "request body is larger than {} MB (server.max_request_mb)",
                    limit / (1024 * 1024)
                ),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
}

/// Whether `headers` let the body be read as JSON: no `Content-Type`, or
/// every one names JSON; else the 415.
pub(crate) fn json_type(headers: &HeaderMap) -> Result<(), ApiError> {
    let all_json = headers
        .get_all(CONTENT_TYPE)
        .iter()
        .all(|value| names_json(value.as_bytes()));
    if all_json {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::UnsupportedMediaType,
            "the request body must be JSON: send it with Content-Type: application/json",
        ))
    }
}

/// Whether a `Content-Type` value names JSON: `application/json` or
/// `application/<name>+json`, parameters after `;` aside, letter case and
/// surrounding spaces ignored.
fn names_json(value: &[u8]) -> bool {
    let media = value
        .split(|&byte| byte == b';')
        .next()
        .unwrap_or_default()
        .trim_ascii()
        .to_ascii_lowercase();
    let Some(subtype) = media.strip_prefix(b"application/") else {
        return false;
    };
    let valid = |text: &[u8]| {
        !text.is_empty()
            && text
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(byte))
    };
    subtype == b"json" || subtype.strip_suffix(b"+json").is_some_and(valid)
}

/// The 408 for a body that stopped arriving for `wait`.
fn stalled(wait: Duration) -> ApiError {
    ApiError::new(
        StatusCode::REQUEST_TIMEOUT,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::RequestTimeout,
        format!(
            "the request body stopped arriving for {} seconds",
            wait.as_secs()
        ),
    )
}

#[cfg(test)]
#[path = "body-tests.rs"]
mod tests;
