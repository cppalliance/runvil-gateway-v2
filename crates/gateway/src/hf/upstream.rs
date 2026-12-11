//! Asking Hugging Face for a search or a model page and passing its answer
//! back (S-17.13, S-17.14), with the pieces the model card shares
//! (`super::readme`): its JSON body unchanged, with its status and
//! its own `Content-Type`, plus `X-Content-Type-Options: nosniff` and
//! S-3.13's other browser protections, so a browser never reads it as
//! anything else. The whole
//! call has the spec's 30-second limit, and the body a size limit far
//! above any real answer; Hugging Face's refusals become the contract's
//! upstream errors (C-11.2), with up to 2,000 characters of its answer in
//! the message.

use crate::download::hub;
use crate::download::hub::Hub;
use crate::download::hub::read_at_most;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::web::CONTENT_SECURITY_POLICY;
use crate::web::PERMISSIONS_POLICY;
use axum::body::Body;
use axum::http::HeaderName;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::CONTENT_TYPE;
use axum::http::header::REFERRER_POLICY;
use axum::http::header::X_CONTENT_TYPE_OPTIONS;
use axum::http::header::X_FRAME_OPTIONS;
use axum::response::Response;
use serde::de::IgnoredAny;
use std::time::Duration;
/// The largest answer passed back.
pub(super) const MAX_BODY: usize = 32 * 1024 * 1024;

/// How much of a refusal is read for its message.
const REFUSAL_BYTES: usize = 8 * 1024;

/// How many characters of a refusal go into the message (S-17.13).
const REFUSAL_CHARS: usize = 2_000;

/// What a call is for, in log lines.
#[derive(Debug, Clone, Copy)]
pub(super) enum Purpose {
    /// A search.
    Search,
    /// A model page.
    ModelPage,
    /// A model card.
    Card,
}

impl Purpose {
    fn what(self) -> &'static str {
        match self {
            Self::Search => "searching Hugging Face",
            Self::ModelPage => "reading a model page from Hugging Face",
            Self::Card => "reading a model card from Hugging Face",
        }
    }
}

/// `GET url` from Hugging Face within `limit`, its answer passed back as
/// it came when it is JSON within `max_body` bytes; else the error answer.
pub(super) async fn pass_on(
    hub: &Hub,
    url: &str,
    limit: Duration,
    max_body: usize,
    purpose: Purpose,
) -> Response {
    within(limit, purpose, fetch(hub, url, max_body)).await
}

/// `call`'s answer when it ends within `limit` (S-17.13, S-17.14), else
/// 502 `upstream_transport`; an error answer is logged as for `purpose`.
pub(super) async fn within(
    limit: Duration,
    purpose: Purpose,
    call: impl Future<Output = Result<Response, ApiError>>,
) -> Response {
    let answer = match tokio::time::timeout(limit, call).await {
        Ok(answer) => answer,
        Err(_) => Err(transport(format!(
            "Hugging Face did not answer within {} seconds",
            limit.as_secs()
        ))),
    };
    answer.unwrap_or_else(|error| {
        tracing::warn!("{} failed: {}", purpose.what(), error.object()["message"]);
        error.into_response()
    })
}

/// 502 `upstream_transport` with `message`: no whole answer came.
fn transport(message: String) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_transport",
        message,
    )
}

/// `GET url` from Hugging Face; its answer, or `upstream_transport` when
/// it could not be reached.
pub(super) async fn ask(hub: &Hub, url: &str) -> Result<reqwest::Response, ApiError> {
    hub.get(url, None)
        .await
        .map_err(|reason| transport(format!("Hugging Face could not be reached: {reason}")))
}

/// The contract's error for Hugging Face's refusal `response` (C-11.2),
/// with the first bytes of its body in the message.
pub(super) async fn refusal(response: reqwest::Response) -> ApiError {
    let status = response.status().as_u16();
    let text = match read_at_most(response, REFUSAL_BYTES).await {
        Ok(hub::Body::Whole(text) | hub::Body::Cut(text)) => text,
        Err(_) => Vec::new(),
    };
    refused(status, &text)
}

/// 502 `upstream_transport`: the answer's body broke off for `reason`.
pub(super) fn broke_off(reason: &str) -> ApiError {
    transport(format!("Hugging Face's answer broke off: {reason}"))
}

/// The call itself.
async fn fetch(hub: &Hub, url: &str, max_body: usize) -> Result<Response, ApiError> {
    let response = ask(hub, url).await?;
    let status = response.status().as_u16();
    let content_type = response.headers().get(CONTENT_TYPE).cloned();
    if !response.status().is_success() {
        return Err(refusal(response).await);
    }
    let body = match read_at_most(response, max_body).await {
        Ok(hub::Body::Whole(body)) => body,
        Ok(hub::Body::Cut(_)) => {
            return Err(protocol(format!(
                "Hugging Face's answer is larger than {max_body} bytes"
            )));
        }
        Err(reason) => return Err(broke_off(&reason)),
    };
    if serde_json::from_slice::<IgnoredAny>(&body).is_err() {
        return Err(protocol("Hugging Face's answer is not JSON".to_owned()));
    }
    let mut answer = Response::new(Body::from(body));
    *answer.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    if let Some(content_type) = content_type {
        answer.headers_mut().insert(CONTENT_TYPE, content_type);
    }
    protect(&mut answer);
    Ok(answer)
}

/// Adds `Content-Length`, `X-Content-Type-Options: nosniff` and S-3.13's
/// other browser protections to `answer`, whose body is whole, so a
/// browser never reads it as anything else.
pub(super) fn protect(answer: &mut Response) {
    let length = axum::body::HttpBody::size_hint(answer.body())
        .exact()
        .unwrap_or_default();
    let headers = answer.headers_mut();
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
}

/// 502 `upstream_protocol` with `message`.
fn protocol(message: String) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_protocol",
        message,
    )
}

/// The contract's answer for Hugging Face's refusal `status` with the
/// first bytes of its body `text` (C-11.2): a 4xx keeps its status as
/// `upstream_client_error`, 429 is `upstream_rate_limited`, a 5xx is 502
/// `upstream_error`, anything else 502 `upstream_protocol`.
pub(super) fn refused(status: u16, text: &[u8]) -> ApiError {
    let text: String = String::from_utf8_lossy(text)
        .chars()
        .take(REFUSAL_CHARS)
        .collect();
    let text = text.trim();
    let message = if text.is_empty() {
        format!("Hugging Face answered {status}")
    } else {
        format!("Hugging Face answered {status}: {text}")
    };
    let client = StatusCode::from_u16(status)
        .ok()
        .filter(StatusCode::is_client_error);
    match (status, client) {
        (429, _) => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorType::RateLimit,
            "upstream_rate_limited",
            message,
        ),
        (_, Some(client)) => ApiError::new(
            client,
            ErrorType::InvalidRequest,
            "upstream_client_error",
            message,
        ),
        (500..=599, _) => ApiError::new(
            StatusCode::BAD_GATEWAY,
            ErrorType::Server,
            "upstream_error",
            message,
        ),
        _ => protocol(message),
    }
}
