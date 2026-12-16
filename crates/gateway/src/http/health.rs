//! Who `GET /health` lets in. The route never refuses for want of
//! a key: it only judges the caller, so its answer gives `version`
//! to a caller with the key (the Gateway's or a named one), the
//! sign-in cookie, or that loopback trust would let in without a key.
//! A missing or wrong key just leaves it out, and is not counted
//! as a wrong key anywhere. Through the public
//! address every request still needs the key, `/health` included, and a
//! wrong one is refused and counted there (the owner's rule for 18.5,
//! decision 620): that check comes before this one.

use axum::extract::Request;
use axum::http::header::AUTHORIZATION;

use super::registry::Credential;
use super::{Caller, HttpPolicy, judge_key, key, signed_in, trusted};

/// Whether the caller of an open route was let in, in the request's
/// extensions when its handler is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LetIn(pub(super) bool);

/// What lets the caller of an open route in, judged without refusing:
/// the key or the sign-in cookie it presents, or nothing (loopback
/// trust); `None` when it is not let in.
pub(super) fn judge(
    policy: &HttpPolicy,
    request: &Request,
    caller: Caller<'_>,
) -> Option<Credential> {
    let headers = request.headers();
    match judge_key(policy, headers) {
        Ok(credential) => Some(credential),
        Err(key::Refusal::Wrong | key::Refusal::Expired) => None,
        Err(key::Refusal::Missing) if signed_in(policy, headers, caller) => {
            Some(Credential::Cookie)
        }
        Err(key::Refusal::Missing) => {
            let presented =
                headers.contains_key(AUTHORIZATION) || headers.contains_key(key::X_API_KEY);
            (!presented && trusted(policy, headers, caller).is_ok()).then_some(Credential::Nothing)
        }
    }
}

#[cfg(test)]
#[path = "health-tests.rs"]
mod tests;
