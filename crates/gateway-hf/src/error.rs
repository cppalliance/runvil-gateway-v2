//! Cohesive typed error surface for `gateway-hf`.

use crate::hub::Advice;

/// Errors returned by Hugging Face Hub requests, repo listings, version picking,
/// resumable file/link downloads, upstream browsing, and relay calls.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HfError {
    /// Building the outbound HTTP client failed.
    #[error("cannot set up the HTTP client ({0})")]
    HttpClient(#[source] reqwest::Error),
    /// Generating random bytes for the per-start relay HMAC key failed.
    #[error("cannot choose the relay's key ({reason})")]
    RelayKey {
        /// Underlying RNG error text.
        reason: String,
    },
    /// Request query, repo name, `org/repo:QUANT` source, or pinned link input
    /// failed validation (`400 malformed_request` on HTTP routes).
    #[error("{message}")]
    InvalidInput {
        /// Contract validation message.
        message: String,
    },
    /// `list_repo` received a non-2xx HTTP status from Hugging Face.
    #[error("{}", status_text(repo, *status, *advice))]
    ListRefused {
        /// `org/repo`.
        repo: String,
        /// HTTP status code returned by Hugging Face.
        status: u16,
        /// Advice suffix (`Settings` vs `Header`) for 401/403 messages.
        advice: Advice,
        /// Optional `X-Error-Code` response header.
        error_code: Option<String>,
        /// Optional `X-Error-Message` response header.
        error_message: Option<String>,
    },
    /// `list_repo` could not reach Hugging Face or received an unreadable or
    /// oversized listing.
    #[error("contacting Hugging Face: {reason}")]
    ListNoAnswer {
        /// `org/repo`.
        repo: String,
        /// Plain-language failure detail.
        reason: String,
    },
    /// `within_version_bounds` rejected a repo exceeding the GGUF model-file
    /// safety ceiling (`502 model_lookup_failed`).
    #[error("Could not list the versions of {repo}: {reason}")]
    ModelLookupFailed {
        /// `org/repo`.
        repo: String,
        /// Bounds failure reason.
        reason: String,
    },
    /// `version_files` or `pick_among` found no matching GGUF file or a missing
    /// split shard.
    #[error("{message}")]
    VersionPick {
        /// Plain-language selection failure.
        message: String,
    },
    /// File or link download or SHA-256 check was cancelled before placement.
    #[error("the load was cancelled")]
    Cancelled,
    /// Resumable download exhausted its consecutive stalled-attempt or total
    /// retry budget.
    #[error("downloading {shown} gave up after {tries} tries: {reason}")]
    DownloadGaveUp {
        /// File path or link display name.
        shown: String,
        /// Total attempts made before giving up.
        tries: usize,
        /// Last retryable failure reason.
        reason: String,
    },
    /// Unrecoverable download, link, or SHA-256 verification failure.
    #[error("{message}")]
    DownloadFailed {
        /// Plain-language failure message.
        message: String,
    },
    /// Upstream Hugging Face JSON or model-card call failed to connect, timed
    /// out, or broke off (`502 upstream_transport`).
    #[error("{message}")]
    UpstreamTransport {
        /// Contract error message.
        message: String,
    },
    /// Upstream Hugging Face JSON call returned non-JSON, an oversized body, or
    /// an unexpected 3xx status (`502 upstream_protocol`).
    #[error("{message}")]
    UpstreamProtocol {
        /// Contract error message.
        message: String,
    },
    /// Upstream Hugging Face call returned `429 Too Many Requests`
    /// (`429 upstream_rate_limited`).
    #[error("{message}")]
    UpstreamRateLimited {
        /// Contract error message.
        message: String,
    },
    /// Upstream Hugging Face call returned a 4xx status other than 429
    /// (`<status> upstream_client_error`).
    #[error("{message}")]
    UpstreamClientError {
        /// Upstream 4xx HTTP status code.
        status: u16,
        /// Contract error message.
        message: String,
    },
    /// Upstream Hugging Face call returned a 5xx status (`502 upstream_error`).
    #[error("{message}")]
    UpstreamServerError {
        /// Contract error message.
        message: String,
    },
    /// Relay request could not reach Hugging Face within its deadline
    /// (`502 upstream_connect`).
    #[error("The Hugging Face address could not be reached ({kind}).")]
    RelayUnreached {
        /// Failure kind (`connect error`, `connect timeout`, `read timeout`, etc.).
        kind: &'static str,
    },
}

impl HfError {
    /// Whether this error represents cooperative cancellation before placement
    /// or during SHA-256 verification.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }

    /// Formats a `ListRefused` or `ListNoAnswer` error using `advice` for
    /// 401/403 access refusals; returns `self.to_string()` for all other
    /// variants.
    #[must_use]
    pub fn with_advice(&self, advice: Advice) -> String {
        match self {
            Self::ListRefused { repo, status, .. } => status_text(repo, *status, advice),
            _ => self.to_string(),
        }
    }
}

pub(crate) fn refused_text(repo: &str, status: u16, advice: Advice) -> String {
    let advice = match advice {
        Advice::Settings => "save a Hugging Face token in Settings or set HF_TOKEN",
        Advice::Header => "send a Hugging Face access token in the X-Runvil-HF-Token header",
    };
    format!(
        "Hugging Face refused access to {repo} ({status}). If it is gated or private, accept its license on huggingface.co and {advice}."
    )
}

pub(crate) fn status_text(repo: &str, status: u16, advice: Advice) -> String {
    match status {
        code @ (401 | 403) => refused_text(repo, code, advice),
        404 => format!("{repo} was not found on Hugging Face (404)"),
        code => format!("Hugging Face answered {code} for {repo}"),
    }
}
