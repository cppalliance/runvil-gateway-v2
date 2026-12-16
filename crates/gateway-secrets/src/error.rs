//! Typed error surface for `gateway-secrets`.

use std::io;
use std::path::PathBuf;

/// Errors returned by secret-store encryption/persistence, session setup,
/// named API key management, and identity challenge validation.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SecretsError {
    /// Operating system CSPRNG failed to produce random bytes.
    #[error("{prefix}: {reason}")]
    Random {
        /// Context prefix (`cannot make random bytes` or `no random bytes`).
        prefix: &'static str,
        /// Underlying OS RNG failure text.
        reason: String,
    },
    /// `secret.key` is missing when opening an entry or saving without creating.
    #[error("the key file {} is missing", path.display())]
    KeyFileMissing {
        /// Path to `secret.key`.
        path: PathBuf,
    },
    /// `secret.key` exists but does not contain 64 lowercase hex digits.
    #[error("{} is damaged (it should hold 64 hex characters)", path.display())]
    KeyFileDamaged {
        /// Path to `secret.key`.
        path: PathBuf,
    },
    /// `secret.key` could not be read from disk.
    #[error("the key file {} cannot be read: {source}", path.display())]
    KeyFileUnreadable {
        /// Path to `secret.key`.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// Creating `secret.key` or its parent directory failed.
    #[error("cannot make the key file {}: {source}", path.display())]
    KeyFileCreate {
        /// Path to `secret.key`.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// Reading a secret store file failed at the OS level.
    #[error("{}", format_store_read_io(path, source, *kept_as_is))]
    StoreReadIo {
        /// Path to `gateway.secrets.toml` (or `.next`).
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
        /// Whether `save` appends `; it is kept as it is`.
        kept_as_is: bool,
    },
    /// Parsing a secret store TOML file failed.
    #[error("{}", format_store_parse(path, reason, *kept_as_is))]
    StoreParse {
        /// Path to `gateway.secrets.toml` (or `.next`).
        path: PathBuf,
        /// TOML syntax or structure failure reason.
        reason: String,
        /// Whether `save` appends `; it is kept as it is`.
        kept_as_is: bool,
    },
    /// Writing a secret store file failed.
    #[error("cannot write {}: {source}", path.display())]
    StoreWrite {
        /// Path being written.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// AES-256-GCM sealing failed for a setting.
    #[error("cannot encrypt the key of {setting}")]
    SealFailed {
        /// Setting key name.
        setting: String,
    },
    /// `api-keys.toml` could not be read at startup, so writes are refused to
    /// avoid overwriting it.
    #[error("{reason}: fix or remove it, then restart the Gateway")]
    NamedKeysUnreadable {
        /// Startup read failure description.
        reason: String,
    },
    /// Writing `api-keys.toml` failed.
    #[error("{} could not be written: {source}", path.display())]
    NamedKeysWrite {
        /// Path to `api-keys.toml`.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// `POST /admin/identity` body is not a JSON object.
    #[error("the body must be a JSON object with a challenge")]
    ChallengeBodyNotObject,
    /// `POST /admin/identity` body has no `challenge` field.
    #[error("challenge is missing: send a random challenge of 16 to 512 characters")]
    ChallengeMissing,
    /// `POST /admin/identity` `challenge` field is not a string.
    #[error("challenge must be text of 16 to 512 characters")]
    ChallengeNotText,
    /// `POST /admin/identity` `challenge` string is outside 16..=512 chars.
    #[error("challenge must be 16 to 512 characters")]
    ChallengeWrongLength,
}

fn format_store_read_io(path: &std::path::Path, source: &io::Error, kept_as_is: bool) -> String {
    if kept_as_is {
        format!(
            "{} cannot be read: {source}; it is kept as it is",
            path.display()
        )
    } else {
        format!("{} cannot be read: {source}", path.display())
    }
}

fn format_store_parse(path: &std::path::Path, reason: &str, kept_as_is: bool) -> String {
    if kept_as_is {
        format!(
            "{} cannot be read ({reason}); it is kept as it is",
            path.display()
        )
    } else {
        format!("{} cannot be read ({reason})", path.display())
    }
}

impl SecretsError {
    /// Marks a store read/parse error as preserving the existing file (`; it is
    /// kept as it is`).
    #[must_use]
    pub(crate) fn with_kept_as_is(self) -> Self {
        match self {
            Self::StoreReadIo { path, source, .. } => Self::StoreReadIo {
                path,
                source,
                kept_as_is: true,
            },
            Self::StoreParse { path, reason, .. } => Self::StoreParse {
                path,
                reason,
                kept_as_is: true,
            },
            other => other,
        }
    }

    /// Converts this error into an [`io::Error`], preserving any underlying
    /// `io::Error` source kind when available.
    #[must_use]
    pub fn into_io(self) -> io::Error {
        match self {
            Self::KeyFileUnreadable { source, .. }
            | Self::KeyFileCreate { source, .. }
            | Self::StoreReadIo { source, .. }
            | Self::StoreWrite { source, .. }
            | Self::NamedKeysWrite { source, .. } => source,
            other => io::Error::other(other.to_string()),
        }
    }
}
