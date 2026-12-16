//! Reading and checking the key.
//!
//! The key is read from `Authorization: Bearer <key>` (the scheme in any
//! letter case, the value trimmed), or, when no `Authorization` header has
//! the `Bearer` scheme, from `x-api-key`. Any other `Authorization` scheme
//! counts as presenting a credential. A presented key is compared in
//! constant time with the Gateway's key, then with the named keys,
//! which judge it by its SHA-256 hash.
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use gateway_secrets::Named;
use subtle::ConstantTimeEq as _;

use super::registry::Credential;

/// The header that can carry the key instead of `Authorization`.
pub(crate) const X_API_KEY: &str = "x-api-key";

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No key was presented.
    Missing,
    /// A key was presented and it is neither the Gateway's nor a named
    /// one that still works (a revoked one included).
    Wrong,
    /// A named key past its expiry.
    Expired,
}

/// A named key's name, in the extensions of a request it let in (who
/// staged a change, E-1.15; the change log, E-1.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyName(pub(crate) String);

/// Checks the request's `headers` against the Gateway's `key`, then, for a
/// key that is not it, against the named keys (`named`).
pub(crate) fn check(
    headers: &HeaderMap,
    key: &str,
    named: impl FnOnce(&[u8]) -> Named,
) -> Result<Credential, Refusal> {
    match presented(headers) {
        Presented::Nothing => Err(Refusal::Missing),
        Presented::Other => Err(Refusal::Wrong),
        Presented::Key(presented) if bool::from(presented.ct_eq(key.as_bytes())) => {
            Ok(Credential::Key)
        }
        Presented::Key(presented) => match named(presented) {
            Named::Valid(id, scope) => Ok(Credential::NamedKey(id, scope)),
            Named::Expired => Err(Refusal::Expired),
            Named::Unknown => Err(Refusal::Wrong),
        },
    }
}

/// What a request presents as its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presented<'h> {
    /// No key at all.
    Nothing,
    /// Only `Authorization` headers of other schemes.
    Other,
    /// This key, trimmed.
    Key(&'h [u8]),
}

/// The key `headers` present.
fn presented(headers: &HeaderMap) -> Presented<'_> {
    let mut other_scheme = false;
    for value in headers.get_all(AUTHORIZATION) {
        let value = trim(value.as_bytes());
        let (scheme, rest) = match value.iter().position(|&byte| byte == b' ' || byte == b'\t') {
            Some(space) => (&value[..space], &value[space..]),
            None => (value, &[][..]),
        };
        if scheme.eq_ignore_ascii_case(b"bearer") {
            return Presented::Key(trim(rest));
        }
        other_scheme = true;
    }
    if let Some(value) = headers.get(X_API_KEY) {
        return Presented::Key(trim(value.as_bytes()));
    }
    if other_scheme {
        Presented::Other
    } else {
        Presented::Nothing
    }
}

/// `bytes` without surrounding spaces and tabs.
fn trim(bytes: &[u8]) -> &[u8] {
    let blank = |byte: &u8| *byte == b' ' || *byte == b'\t';
    let start = bytes
        .iter()
        .position(|byte| !blank(byte))
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|byte| !blank(byte))
        .map_or(start, |last| last + 1);
    &bytes[start..end]
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};

    use super::{Named, Refusal};
    use crate::http::registry::Credential;

    const KEY: &str = "the-key";

    /// `check` with no named keys.
    fn check(headers: &HeaderMap, key: &str) -> Result<(), Refusal> {
        super::check(headers, key, |_| Named::Unknown).map(|_| ())
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn s3_1_bearer_in_any_case_and_trimmed_is_accepted() {
        for value in [
            "Bearer the-key",
            "bearer the-key",
            "BEARER   the-key  ",
            " Bearer\tthe-key",
        ] {
            assert_eq!(
                check(&headers(&[("authorization", value)]), KEY),
                Ok(()),
                "{value}"
            );
        }
    }

    #[test]
    fn s3_1_x_api_key_is_read_when_no_bearer_header() {
        assert_eq!(check(&headers(&[("x-api-key", " the-key ")]), KEY), Ok(()));
        assert_eq!(
            check(
                &headers(&[("authorization", "Basic abc"), ("x-api-key", "the-key")]),
                KEY
            ),
            Ok(())
        );
        assert_eq!(
            check(
                &headers(&[("authorization", "Bearer wrong"), ("x-api-key", "the-key")]),
                KEY
            ),
            Err(Refusal::Wrong)
        );
    }

    #[test]
    fn s3_1_wrong_and_missing_keys_are_told_apart() {
        assert_eq!(check(&headers(&[]), KEY), Err(Refusal::Missing));
        for pairs in [
            &[("authorization", "Bearer wrong")][..],
            &[("authorization", "Bearer")][..],
            &[("authorization", "Bearer the-key2")][..],
            &[("authorization", "Basic the-key")][..],
            &[("authorization", "the-key")][..],
            &[("x-api-key", "")][..],
        ] {
            assert_eq!(
                check(&headers(pairs), KEY),
                Err(Refusal::Wrong),
                "{pairs:?}"
            );
        }
    }

    #[test]
    fn s3_1_s3_16_a_key_that_is_not_the_gateway_s_is_asked_of_the_named_keys() {
        use gateway_secrets::{KeyId, Scope};
        let id = KeyId::parse("0123456789abcdef").unwrap();
        let bearer = headers(&[("authorization", "Bearer  rvgw-abc ")]);
        let mut asked = Vec::new();
        let found = super::check(&bearer, KEY, |presented| {
            asked.push(presented.to_vec());
            Named::Valid(id, Scope::Read)
        });
        assert_eq!(found, Ok(Credential::NamedKey(id, Scope::Read)));
        assert_eq!(asked, [b"rvgw-abc".to_vec()]);
        let header = headers(&[("x-api-key", "rvgw-abc")]);
        assert_eq!(
            super::check(&header, KEY, |_| Named::Expired),
            Err(Refusal::Expired)
        );
        assert_eq!(
            super::check(&header, KEY, |_| Named::Unknown),
            Err(Refusal::Wrong)
        );
        // The Gateway's own key is never asked of them.
        let own = headers(&[("authorization", "Bearer the-key")]);
        assert_eq!(
            super::check(&own, KEY, |_| unreachable!()),
            Ok(Credential::Key)
        );
        assert_eq!(format!("{id:?}"), "KeyId(0123456789abcdef)");
    }
}
