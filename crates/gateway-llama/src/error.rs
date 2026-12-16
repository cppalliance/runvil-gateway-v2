//! Cohesive typed error surface for `gateway-llama`.

/// Errors returned by `llama.cpp` discovery, GitHub release installation, extra
/// argument checks, Jinja chat-template validation, and `llama-server` startup.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LlamaError {
    /// Building an HTTP client or async runtime failed.
    #[error("{message}")]
    Setup {
        /// Plain-language setup failure.
        message: String,
    },
    /// GitHub API request, rate-limit refusal, or release lookup failed.
    #[error("{message}")]
    GitHub {
        /// Plain-language GitHub error message.
        message: String,
    },
    /// Release build exceed 1 GB without explicit confirmation (`--confirm-large`
    /// or `confirm_large`).
    #[error("{message}")]
    LargeDownloadUnconfirmed {
        /// Plain-language confirmation prompt.
        message: String,
    },
    /// Installing, unpacking, verifying, or switching a `llama.cpp` release
    /// failed.
    #[error("{message}")]
    Install {
        /// Plain-language installation failure.
        message: String,
    },
    /// `extra_args` failed flag/value/command-budget validation.
    #[error("{message}")]
    InvalidExtraArgs {
        /// Plain-language validation message.
        message: String,
    },
    /// A Jinja `chat_template` failed tokenization, AST parsing, or statement
    /// allowlist validation (`400 invalid_chat_template`).
    #[error("{message}")]
    InvalidChatTemplate {
        /// `Line <n>:...` or model-prefixed template failure message.
        message: String,
    },
    /// Model load was cut short because the Gateway is shutting down.
    #[error("the Gateway is stopping")]
    Stopping,
    /// Model load was cancelled by an explicit unload.
    #[error("the load was cancelled")]
    Cancelled,
    /// Spawning or waiting for `llama-server` readiness failed.
    #[error("{message}")]
    Launch {
        /// Plain-language startup failure (with quoted server log tail when available).
        message: String,
    },
}

impl LlamaError {
    /// Whether this error indicates Gateway shutdown interrupted the start.
    #[must_use]
    pub const fn is_stopping(&self) -> bool {
        matches!(self, Self::Stopping)
    }

    /// Whether this error indicates an explicit unload cancelled the start.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }

    /// Whether this error is a >1 GB unconfirmed release refusal.
    #[must_use]
    pub const fn is_large_unconfirmed(&self) -> bool {
        matches!(self, Self::LargeDownloadUnconfirmed { .. })
    }
}
