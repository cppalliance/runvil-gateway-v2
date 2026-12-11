//! The configuration's revision (E-1.1) and the revision checks on
//! configuration writes (E-1.2).
//!
//! The revision is a digest of a value picked fresh at each start and of
//! the bytes of the configuration's files (the conductor's decision 391): `gateway.toml`, the staged
//! `gateway.toml.next` and its record, the staged keys and the saved keys
//! (each "absent" when missing). So it moves when an edit is staged, when a
//! revert deletes one, when an apply writes, when `gateway.toml` is edited
//! by hand (seen by the next configuration route) and at every start, and
//! never for loads, downloads or profile switches, which write none of
//! these files. Callers compare it for equality only.
//!
//! A read gives the revision before it reads the content, so a change in
//! between leaves it stale and the next write is refused instead of
//! undoing the change. A write names the revision it was made against in
//! `If-Match` (quotes optional; any strong tag of a list may match) or
//! `?revision=` (for Workshop's panel, which cannot send headers); both
//! sent must agree, and `If-Match: *` or an empty revision counts as none. The
//! write checks it under the edit lock, so nothing can change in between.

use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::schema;
use crate::settings::stage::files::base_file;
use crate::settings::stage::files::next_file;
use crate::settings::store::Store;
use crate::settings::store::hex_encode;
use axum::http::HeaderValue;
use axum::http::Response;
use axum::http::StatusCode;
use axum::http::header::ETAG;
use axum::http::header::IF_MATCH;
use axum::http::request::Parts;
use rand::TryRng as _;
use sha2::Digest as _;
use std::fmt;
use std::io;
use std::path::Path;
use std::path::PathBuf;
/// How many hex digits a revision has.
const LENGTH: usize = 32;

/// E-1.2's message when a write names no revision.
const REQUIRED: &str =
    "Send the revision you read: If-Match: \"<revision>\" or ?revision=<revision>.";

/// `?revision=` on a configuration write (E-1.2), for the OpenAPI
/// document.
pub(crate) const QUERY: Parameter = Parameter {
    name: "revision",
    description: "The revision of the read this write was made from, as the read's revision field gives it (or send it in If-Match). A write that names none is refused with 428, and one whose revision is no longer current with 412, so two editors never overwrite each other.",
    required: false,
    schema: schema::<String>,
    example: "3f2a9c0d41b7e6a85c1d2e3f4a5b6c7d",
};

/// `If-Match` on a configuration write (E-1.2), for the OpenAPI document.
pub(crate) const HEADER: Parameter = Parameter {
    name: "If-Match",
    description: "The revision of the read this write was made from, in quotes or not, alone or in a list of which any strong tag may match (or send it as ?revision=); * or an empty one counts as none.",
    required: false,
    schema: schema::<String>,
    example: "\"3f2a9c0d41b7e6a85c1d2e3f4a5b6c7d\"",
};

/// A value picked fresh at each start, so the revision moves at every
/// start (E-1.1).
#[derive(Clone)]
pub(crate) struct Start(String);

impl fmt::Debug for Start {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Start(..)")
    }
}

impl Default for Start {
    fn default() -> Self {
        Self::new()
    }
}

impl Start {
    /// A fresh value from the operating system's random source, or, when
    /// it gives none, from the clock and the process id.
    pub(crate) fn new() -> Self {
        let mut bytes = [0u8; 16];
        if rand::rngs::SysRng.try_fill_bytes(&mut bytes).is_ok() {
            return Self(hex_encode(&bytes));
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        Self(format!("{now}-{}", std::process::id()))
    }

    /// The value `text`, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests(text: &str) -> Self {
        Self(text.to_owned())
    }
}

/// The files whose content makes the revision: the settings file
/// `settings_file`, its staged file and record, and, with the saved keys
/// `store`, the staged keys and the saved keys.
pub(crate) fn files(settings_file: &Path, store: Option<&Store>) -> Vec<PathBuf> {
    let mut found = vec![
        settings_file.to_path_buf(),
        next_file(settings_file),
        base_file(settings_file),
    ];
    if let Some(store) = store {
        found.push(store.next_file());
        found.push(store.file().to_path_buf());
    }
    found
}

/// The revision for `start` and the content of `files`.
pub(crate) fn of(start: &Start, files: &[PathBuf]) -> String {
    let mut digest = sha2::Sha256::new();
    digest.update(start.0.as_bytes());
    for (index, file) in files.iter().enumerate() {
        digest.update(u64::try_from(index).unwrap_or(u64::MAX).to_le_bytes());
        match std::fs::read(file) {
            Ok(bytes) => {
                digest.update(b"present");
                digest.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
                digest.update(&bytes);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => digest.update(b"absent"),
            Err(error) => {
                digest.update(b"unreadable");
                digest.update(error.to_string().as_bytes());
            }
        }
    }
    let mut text = hex_encode(&digest.finalize());
    text.truncate(LENGTH);
    text
}

/// The revisions `If-Match` names in the request `parts`: its strong tags,
/// quoted or not, in a list or alone. `None` when it names none (absent,
/// `*` or empty); a list of weak tags only names revisions that never
/// match (an empty list).
fn if_match(parts: &Parts) -> Result<Option<Vec<String>>, ApiError> {
    let Some(value) = parts.headers.get(IF_MATCH) else {
        return Ok(None);
    };
    let text = value
        .to_str()
        .map_err(|_| ApiError::malformed("If-Match must be plain text"))?;
    let mut strong = Vec::new();
    let mut named = false;
    for tag in text.split(',').map(str::trim) {
        if tag.starts_with("W/") {
            named = true;
            continue;
        }
        let tag = tag
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .unwrap_or(tag);
        if !tag.is_empty() && tag != "*" {
            named = true;
            strong.push(tag.to_owned());
        }
    }
    Ok(named.then_some(strong))
}

/// The revisions the request `parts` names, from `If-Match` or
/// `?revision=` (any of them may match); `None` when it names none (an
/// empty one counts as none) and `required` is false.
///
/// # Errors
///
/// 428 `config_revision_required` when it names none and `required`; 400
/// `malformed_request` when `?revision=` is not among the revisions
/// `If-Match` names, or `If-Match` cannot be read.
pub(crate) fn asked(parts: &Parts, required: bool) -> Result<Option<Vec<String>>, ApiError> {
    let header = if_match(parts)?;
    let query = crate::auth::query_value(parts.uri.query().unwrap_or_default(), "revision")
        .filter(|query| !query.is_empty());
    let named = match (header, query) {
        (Some(header), Some(query)) if !header.contains(&query) => {
            return Err(ApiError::malformed(
                "If-Match and ?revision= name different revisions: send one, or the same in both",
            ));
        }
        (Some(header), _) => Some(header),
        (None, Some(query)) => Some(vec![query]),
        (None, None) => None,
    };
    if named.is_none() && required {
        return Err(ApiError::new(
            StatusCode::PRECONDITION_REQUIRED,
            ErrorType::InvalidRequest,
            "config_revision_required",
            REQUIRED,
        ));
    }
    Ok(named)
}

/// Whether one of the revisions `asked` (when any was named) is `current`.
///
/// # Errors
///
/// 412 `config_revision_stale`, with the current revision.
pub(crate) fn check(asked: Option<&[String]>, current: &str) -> Result<(), ApiError> {
    match asked {
        Some(asked) if !asked.iter().any(|named| named == current) => Err(ApiError::new(
            StatusCode::PRECONDITION_FAILED,
            ErrorType::InvalidRequest,
            "config_revision_stale",
            format!(
                "The settings changed since you read them (now at revision {current}): read them again and redo the change."
            ),
        )
        .with_revision(current.to_owned())),
        _ => Ok(()),
    }
}

/// `response` with `ETag: "<revision>"` (E-1.1).
pub(crate) fn with_etag<B>(mut response: Response<B>, revision: &str) -> Response<B> {
    if let Ok(value) = HeaderValue::from_str(&format!("\"{revision}\"")) {
        response.headers_mut().insert(ETAG, value);
    }
    response
}

#[cfg(test)]
#[path = "revision-tests.rs"]
mod tests;
