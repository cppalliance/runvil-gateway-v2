//! Cohesive typed error surface for `gateway-library`.

use crate::browse::Refusal as BrowseRefusal;
use crate::remove::{Failure as RemoveFailure, Refusal as RemoveRefusal};
use crate::reveal::Blocked as RevealBlocked;
use gateway_platform::PlatformError;

/// Errors returned by `gateway-library` operations.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LibraryError {
    /// Generating the per-boot HMAC key for `loc:` location codes failed.
    #[error("{message}")]
    Codes {
        /// OS RNG failure message.
        message: String,
    },
    /// A blocking disk scan, header read, or cache task failed or timed out.
    #[error("{message}")]
    Task {
        /// Underlying failure or timeout message.
        message: String,
    },
    /// Folder browse request was refused by path policy.
    #[error("{0:?}")]
    Browse(BrowseRefusal),
    /// Pre-unload model removal check refused.
    #[error("{0:?}")]
    RemoveRefused(RemoveRefusal),
    /// Model removal from disk failed or was refused.
    #[error("{0:?}")]
    Remove(RemoveFailure),
    /// Reveal / Show in Explorer request was refused.
    #[error("{0:?}")]
    Reveal(RevealBlocked),
    /// `--scan-dir` on-disk validation failed.
    #[error("{0}")]
    ScanDir(#[from] PlatformError),
    /// Materializing `<runtime>/ollama-links` failed.
    #[error("{message}")]
    OllamaLinks {
        /// Refusal reason.
        message: &'static str,
    },
}

impl LibraryError {
    pub(crate) fn task(message: impl Into<String>) -> Self {
        Self::Task {
            message: message.into(),
        }
    }
}
