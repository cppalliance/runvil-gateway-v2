//! Transport-agnostic upstream Hugging Face JSON search/model-page and Markdown
//! model-card fetching.

use crate::error::HfError;
use crate::hub::{Body, Hub, read_at_most};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use serde::de::IgnoredAny;
use std::time::Duration;

/// Maximum bytes read from an upstream JSON search or model page.
pub const MAX_BODY: usize = 32 * 1024 * 1024;

/// Maximum bytes read from a repository `README.md` model card (truncated at
/// this boundary).
pub const MAX_CARD: usize = 1_048_576;

const REFUSAL_BYTES: usize = 8 * 1024;
const REFUSAL_CHARS: usize = 2_000;
const MARKDOWN: &str = "text/markdown; charset=utf-8";
const ERROR_CODE: &str = "x-error-code";

/// Validated upstream HTTP reply ready for the binary shell to wrap with
/// browser-protection headers.
#[derive(Debug, Clone)]
pub struct UpstreamAnswer {
    /// HTTP status code (`200` or `404` for an absent `README.md`).
    pub status: u16,
    /// `Content-Type` header value to include on the response, if any.
    pub content_type: Option<HeaderValue>,
    /// Response payload bytes.
    pub body: Vec<u8>,
}

/// Fetches a JSON endpoint `url` from `hub` within `limit`, rejecting bodies
/// larger than `max_body` bytes or invalid JSON.
///
/// # Errors
/// Returns [`HfError`] (`UpstreamTransport`, `UpstreamProtocol`,
/// `UpstreamRateLimited`, `UpstreamClientError`, or `UpstreamServerError`).
pub async fn fetch_json(
    hub: &Hub,
    url: &str,
    limit: Duration,
    max_body: usize,
) -> Result<UpstreamAnswer, HfError> {
    within_limit(limit, fetch_json_inner(hub, url, max_body)).await
}

/// Fetches a repository `README.md` model card at `url` within `limit`,
/// truncating bodies longer than `max` bytes and returning an empty `404`
/// [`UpstreamAnswer`] when Hugging Face reports `X-Error-Code: EntryNotFound`.
///
/// # Errors
/// Returns [`HfError`] on transport, timeout, or upstream error statuses.
pub async fn card(
    hub: &Hub,
    url: &str,
    limit: Duration,
    max: usize,
) -> Result<UpstreamAnswer, HfError> {
    within_limit(limit, fetch_card_inner(hub, url, max)).await
}

async fn within_limit<T>(
    limit: Duration,
    call: impl std::future::Future<Output = Result<T, HfError>>,
) -> Result<T, HfError> {
    match tokio::time::timeout(limit, call).await {
        Ok(result) => result,
        Err(_) => Err(HfError::UpstreamTransport {
            message: format!(
                "Hugging Face did not answer within {} seconds",
                limit.as_secs()
            ),
        }),
    }
}

async fn ask(hub: &Hub, url: &str) -> Result<reqwest::Response, HfError> {
    hub.get(url, None)
        .await
        .map_err(|reason| HfError::UpstreamTransport {
            message: format!("Hugging Face could not be reached: {reason}"),
        })
}

async fn refusal(response: reqwest::Response) -> HfError {
    let status = response.status().as_u16();
    let text = match read_at_most(response, REFUSAL_BYTES).await {
        Ok(Body::Whole(text) | Body::Cut(text)) => text,
        Err(_) => Vec::new(),
    };
    refused(status, &text)
}

fn broke_off(reason: &str) -> HfError {
    HfError::UpstreamTransport {
        message: format!("Hugging Face's answer broke off: {reason}"),
    }
}

async fn fetch_json_inner(
    hub: &Hub,
    url: &str,
    max_body: usize,
) -> Result<UpstreamAnswer, HfError> {
    let response = ask(hub, url).await?;
    let status = response.status().as_u16();
    let content_type = response.headers().get(CONTENT_TYPE).cloned();
    if !response.status().is_success() {
        return Err(refusal(response).await);
    }
    let body = match read_at_most(response, max_body).await {
        Ok(Body::Whole(body)) => body,
        Ok(Body::Cut(_)) => {
            return Err(HfError::UpstreamProtocol {
                message: format!("Hugging Face's answer is larger than {max_body} bytes"),
            });
        }
        Err(reason) => return Err(broke_off(&reason)),
    };
    if serde_json::from_slice::<IgnoredAny>(&body).is_err() {
        return Err(HfError::UpstreamProtocol {
            message: "Hugging Face's answer is not JSON".to_owned(),
        });
    }
    Ok(UpstreamAnswer {
        status,
        content_type,
        body,
    })
}

async fn fetch_card_inner(hub: &Hub, url: &str, max: usize) -> Result<UpstreamAnswer, HfError> {
    let response = ask(hub, url).await?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND && no_such_file(response.headers().get(ERROR_CODE)) {
        return Ok(UpstreamAnswer {
            status: StatusCode::NOT_FOUND.as_u16(),
            content_type: None,
            body: Vec::new(),
        });
    }
    if !status.is_success() {
        return Err(refusal(response).await);
    }
    let body = match read_at_most(response, max).await {
        Ok(Body::Whole(body) | Body::Cut(body)) => body,
        Err(reason) => return Err(broke_off(&reason)),
    };
    Ok(UpstreamAnswer {
        status: StatusCode::OK.as_u16(),
        content_type: Some(HeaderValue::from_static(MARKDOWN)),
        body,
    })
}

fn no_such_file(code: Option<&HeaderValue>) -> bool {
    code.is_some_and(|code| code.as_bytes() == b"EntryNotFound")
}

pub(crate) fn refused(status: u16, text: &[u8]) -> HfError {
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
    let is_client = StatusCode::from_u16(status).is_ok_and(|code| code.is_client_error());
    match (status, is_client) {
        (429, _) => HfError::UpstreamRateLimited { message },
        (_, true) => HfError::UpstreamClientError { status, message },
        (500..=599, _) => HfError::UpstreamServerError { message },
        _ => HfError::UpstreamProtocol { message },
    }
}

#[cfg(test)]
#[path = "upstream-tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "readme-tests.rs"]
mod readme_tests;
