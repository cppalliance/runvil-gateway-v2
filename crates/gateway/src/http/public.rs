//! Requests through the public address's listener: they must
//! name the public address in `Host` and come in with the key
//! only, the Gateway's or a named key, never the sign-in cookie or
//! loopback trust. An address that sent too many wrong keys is refused
//! before its key is looked at (the owner's decision 620,
//! `tunnel/tries.rs`).

use std::time::Instant;

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::header::HOST;
use axum::response::Response;

use super::HttpPolicy;
use super::error::ApiError;
use super::key;
use super::registry::Credential;

/// Whether a request through the public address's listener names the
/// public address while it runs: every `Host` header, and the authority of
/// an absolute request target, must, and there must be at least one (S-3.5,
/// S-3.22).
pub(super) fn host(request: &Request, policy: &HttpPolicy) -> bool {
    let authority = request.uri().authority().map(|at| at.as_str().as_bytes());
    let hosts = request
        .headers()
        .get_all(HOST)
        .iter()
        .map(HeaderValue::as_bytes);
    let mut named = false;
    for name in authority.into_iter().chain(hosts) {
        named = true;
        if !policy.public_tunnel.admits_host(name) {
            return false;
        }
    }
    named
}

/// Admits a request through the public address's listener with the key
/// only, unless its caller is locked for too many
/// wrong keys: then 429 `too_many_wrong_keys`, whatever key it carries.
/// A refused key counts against its caller; a valid one forgets the
/// caller's failures.
pub(super) fn key_only(
    policy: &HttpPolicy,
    request: &Request,
) -> Result<Credential, Box<Response>> {
    let now = Instant::now();
    let caller = policy
        .public_tunnel
        .admit_caller(request.headers(), now)
        .map_err(|left| Box::new(ApiError::too_many_wrong_keys(left).into_response()))?;
    match judged(policy, request) {
        Ok(credential) => {
            policy.public_tunnel.note_success(caller, now);
            Ok(credential)
        }
        Err(error) => {
            if let Some(length) = policy.public_tunnel.note_failure(caller, now) {
                tracing::warn!(
                    "too many wrong API keys through the public address from {caller}: locked for {} seconds",
                    length.as_secs()
                );
            }
            Err(Box::new(error.into_response()))
        }
    }
}

/// What the key a request presents lets in, or the 401.
fn judged(policy: &HttpPolicy, request: &Request) -> Result<Credential, ApiError> {
    match super::judge_key(policy, request.headers()) {
        Ok(credential) => Ok(credential),
        Err(key::Refusal::Wrong) => Err(ApiError::wrong_key()),
        Err(key::Refusal::Expired) => Err(ApiError::expired_key()),
        Err(key::Refusal::Missing) => Err(ApiError::missing_key()),
    }
}
