//! HTTP adapter state, caller-token extraction (`X-Runvil-HF-Token` vs cookie
//! `OwnToken`), `From<HfError> for ApiError` mapping, and browser-protection
//! response wrapping for [`gateway_hf`].

mod routes;
pub(crate) mod token;

use crate::http::error::{ApiError, ErrorType};
use crate::http::registry::Credential;
use crate::http::registry::operation::{Parameter, secret};
use crate::web::{CONTENT_SECURITY_POLICY, PERMISSIONS_POLICY};
use axum::body::Body;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use gateway_hf::{
    Advice, HfError, Hub, MODEL_API_LIMIT, OwnToken, Relay, RepoFacts, RepoFile, TokenValidator,
    UpstreamAnswer, VersionList, ask_repo_facts, hub_client,
};
use gateway_platform::Shared;
use reqwest::Client;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// Overall timeout for Hugging Face search, model page, and model card routes.
pub(crate) const LIMIT: Duration = Duration::from_secs(30);

const TOKEN_HEADER: &str = "x-runvil-hf-token";
const MAX_TOKEN_CHARS: usize = 512;

/// OpenAPI header parameter definition for `X-Runvil-HF-Token`.
pub(crate) const TOKEN_PARAMETER: Parameter = Parameter {
    name: "X-Runvil-HF-Token",
    description: "The caller's own Hugging Face token, for gated or private models; at most 512 characters. Without it, only the Settings page signed in with its cookie uses the Gateway's saved token.",
    required: false,
    schema: secret,
    example: "hf_example",
};

type DiskWork = Shared<(String, Vec<RepoFile>), VersionList>;

/// Per-Gateway Hugging Face service coordinator.
pub(crate) struct Hf {
    pub(super) base_url: String,
    own_token: OwnToken,
    pub(super) models_dir: PathBuf,
    pub(super) cache: Option<PathBuf>,
    pub(super) limit: Duration,
    pub(super) client: Client,
    pub(super) disk: DiskWork,
    pub(super) checks: TokenValidator,
    pub(super) relay: Relay,
}

impl fmt::Debug for Hf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hf")
            .field("base_url", &self.base_url)
            .field("models_dir", &self.models_dir)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Hf {
    pub(crate) fn new(
        base_url: String,
        own_token: OwnToken,
        models_dir: PathBuf,
    ) -> Result<Self, String> {
        let relay = Relay::new(&base_url).map_err(|e| e.to_string())?;
        let client = hub_client().map_err(|e| e.to_string())?;
        Ok(Self {
            relay,
            base_url,
            own_token,
            models_dir,
            cache: None,
            limit: LIMIT,
            client,
            disk: Shared::new(),
            checks: TokenValidator::default(),
        })
    }

    #[must_use]
    pub(crate) fn with_hf_cache(mut self, hf_cache: Option<PathBuf>) -> Self {
        self.cache = hf_cache;
        self
    }

    pub(crate) fn own_token(&self) -> OwnToken {
        self.own_token.clone()
    }

    pub(crate) fn relay_path(&self) -> Option<String> {
        (self.base_url != crate::settings::DEFAULT_HF_BASE_URL).then(|| self.relay.path())
    }

    pub(super) fn hub(&self, token: Option<&str>) -> Hub {
        Hub::with_client(self.client.clone(), &self.base_url, token)
    }

    pub(crate) fn token(
        &self,
        headers: &HeaderMap,
        credential: Option<&Credential>,
    ) -> Result<Option<String>, ApiError> {
        Ok(Whose::of(headers, credential)?.token(&self.own_token))
    }

    pub(crate) async fn ask_about(&self, token: Option<&str>, org: &str, repo: &str) -> RepoFacts {
        ask_repo_facts(self.hub(token), org, repo, MODEL_API_LIMIT).await
    }
}

/// Whose Hugging Face token a request uses; `Debug` hides caller tokens.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    Caller(String),
    Own,
    Nobody,
}

impl fmt::Debug for Whose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Caller(_) => "Caller(<hidden>)",
            Self::Own => "Own",
            Self::Nobody => "Nobody",
        })
    }
}

impl Whose {
    pub(crate) fn of(
        headers: &HeaderMap,
        credential: Option<&Credential>,
    ) -> Result<Self, ApiError> {
        if let Some(token) = caller_token(headers)? {
            return Ok(Self::Caller(token));
        }
        Ok(match credential {
            Some(Credential::Cookie) => Self::Own,
            _ => Self::Nobody,
        })
    }

    pub(crate) fn token(&self, own: &OwnToken) -> Option<String> {
        match self {
            Self::Caller(token) => Some(token.clone()),
            Self::Own => own.get(),
            Self::Nobody => None,
        }
    }

    pub(crate) fn advice(&self) -> Advice {
        match self {
            Self::Caller(_) => Advice::Header,
            Self::Own | Self::Nobody => Advice::Settings,
        }
    }
}

fn caller_token(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(value) = headers.get(TOKEN_HEADER) else {
        return Ok(None);
    };
    let text = std::str::from_utf8(value.as_bytes())
        .ok()
        .filter(|text| text.chars().count() <= MAX_TOKEN_CHARS)
        .ok_or_else(|| {
            ApiError::malformed(
                "The X-Runvil-HF-Token header must be text of at most 512 characters.",
            )
        })?;
    let token = text.trim();
    Ok((!token.is_empty()).then(|| token.to_owned()))
}

impl From<HfError> for ApiError {
    fn from(error: HfError) -> Self {
        use crate::http::error::ErrorCode;
        match error {
            HfError::InvalidInput { message } => Self::malformed(message),
            HfError::UpstreamTransport { message } => Self::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                ErrorCode::UpstreamTransport,
                message,
            ),
            HfError::UpstreamProtocol { message } => Self::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                ErrorCode::UpstreamProtocol,
                message,
            ),
            HfError::UpstreamRateLimited { message } => Self::new(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorType::RateLimit,
                ErrorCode::UpstreamRateLimited,
                message,
            ),
            HfError::UpstreamClientError { status, message } => Self::new(
                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
                ErrorType::InvalidRequest,
                ErrorCode::UpstreamClientError,
                message,
            ),
            HfError::UpstreamServerError { message } => Self::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                ErrorCode::UpstreamError,
                message,
            ),
            HfError::RelayUnreached { .. } => Self::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                ErrorCode::UpstreamConnect,
                error.to_string(),
            ),
            HfError::ModelLookupFailed { repo, reason } => {
                tracing::warn!("Could not list the versions of {repo}: {reason}");
                Self::new(
                    StatusCode::BAD_GATEWAY,
                    ErrorType::Server,
                    ErrorCode::ModelLookupFailed,
                    format!("Could not list the versions of {repo}: {reason}"),
                )
            }
            HfError::ListNoAnswer { repo, reason } => {
                let detail = format!("contacting Hugging Face: {reason}");
                tracing::warn!("Could not list the versions of {repo}: {detail}");
                Self::new(
                    StatusCode::BAD_GATEWAY,
                    ErrorType::Server,
                    ErrorCode::ModelLookupFailed,
                    format!("Could not list the versions of {repo}: {detail}"),
                )
            }
            HfError::ListRefused {
                ref repo,
                status,
                ref error_code,
                ref error_message,
                ..
            } => map_list_refused(
                repo,
                status,
                error_code.as_deref(),
                error_message.as_deref(),
                &error.with_advice(Advice::Settings),
            ),
            other => Self::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                ErrorCode::UpstreamError,
                other.to_string(),
            ),
        }
    }
}

pub(super) fn map_list_refused(
    repo: &str,
    status: u16,
    code: Option<&str>,
    error_message: Option<&str>,
    fallback_detail: &str,
) -> ApiError {
    use crate::http::error::ErrorCode;
    let message = format!("Hugging Face answered {status} for {repo}");
    let not_found = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            ErrorCode::ModelNotFound,
            message.clone(),
        )
    };
    let denied = || {
        ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorType::InvalidRequest,
            ErrorCode::ModelAccessDenied,
            message.clone(),
        )
    };
    let refused_token = error_message == Some("Invalid credentials in Authorization header");
    match status {
        _ if matches!(code, Some("RevisionNotFound" | "EntryNotFound")) => not_found(),
        _ if code == Some("GatedRepo") => denied(),
        _ if code == Some("RepoNotFound") => not_found(),
        401 if !refused_token => not_found(),
        403 => denied(),
        client @ 400..=499 => ApiError::new(
            StatusCode::from_u16(client).unwrap_or(StatusCode::BAD_REQUEST),
            ErrorType::InvalidRequest,
            ErrorCode::UpstreamClientError,
            message,
        ),
        _ => {
            tracing::warn!("Could not list the versions of {repo}: {fallback_detail}");
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                ErrorCode::ModelLookupFailed,
                format!("Could not list the versions of {repo}: {fallback_detail}"),
            )
        }
    }
}

/// Wraps a [`gateway_hf::UpstreamAnswer`] into an Axum [`Response`] with
/// `Content-Length`, `nosniff`, CSP, `DENY`, `no-referrer`, `no-store`, and
/// `Permissions-Policy`.
pub(super) fn into_protected_response(
    what: &str,
    outcome: Result<UpstreamAnswer, HfError>,
) -> Response {
    match outcome {
        Ok(upstream) => {
            let length = upstream.body.len();
            let mut answer = Response::new(Body::from(upstream.body));
            *answer.status_mut() = StatusCode::from_u16(upstream.status).unwrap_or(StatusCode::OK);
            let headers = answer.headers_mut();
            if let Some(content_type) = upstream.content_type {
                headers.insert(CONTENT_TYPE, content_type);
            }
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
            answer
        }
        Err(error) => {
            let api_error = ApiError::from(error);
            tracing::warn!("{what} failed: {}", api_error.object()["message"]);
            api_error.into_response()
        }
    }
}

#[cfg(test)]
#[path = "hf-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "hf-own_token-tests.rs"]
mod own_token_tests;
