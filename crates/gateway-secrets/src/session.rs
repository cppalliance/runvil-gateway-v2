//! Signing in to the page: the Settings URL
//! `http://127.0.0.1:<port>/auth?key=<key>`, and the sign-in cookie
//! `runvil-gateway-session` that `GET /auth` sets.
//!
//! The cookie's value is HMAC-SHA256 of the key, keyed with a secret chosen
//! at each start, written as 64 lower-case hexadecimal digits. It proves
//! the key without holding it, and a cookie made before a restart (or for
//! another key) matches nothing. It counts in place of the key only on a
//! request whose `Sec-Fetch-Site` header is present and `same-origin` or
//! `none`.

use crate::error::SecretsError;
use gateway_platform::hex_encode;
use hmac::{Hmac, KeyInit as _, Mac as _};
use rand::TryRng as _;
use sha2::Sha256;
use std::fmt::{self, Write as _};
use subtle::ConstantTimeEq as _;

/// The cookie's name.
pub const COOKIE_NAME: &str = "runvil-gateway-session";

/// The size of the secret chosen at each start: SHA-256's block.
const SECRET_BYTES: usize = 64;

/// What a request's `Sec-Fetch-Site` header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchSite {
    /// There is none: not a browser, or an old one.
    Absent,
    /// Every header value is `same-origin` or `none` (letter case ignored).
    SameOriginOrNone,
    /// Another value, such as `same-site` or `cross-site`.
    Other,
}

/// Classifies the raw `Sec-Fetch-Site` header values of an HTTP request.
#[must_use]
pub fn classify_fetch_site<'a>(values: impl IntoIterator<Item = &'a [u8]>) -> FetchSite {
    let mut iter = values.into_iter().peekable();
    if iter.peek().is_none() {
        return FetchSite::Absent;
    }
    let acceptable = iter.all(|value| {
        let value = value.trim_ascii();
        value.eq_ignore_ascii_case(b"same-origin") || value.eq_ignore_ascii_case(b"none")
    });
    if acceptable {
        FetchSite::SameOriginOrNone
    } else {
        FetchSite::Other
    }
}

/// The sign-in secret of this run; its secret bytes are private and redacted in
/// [`fmt::Debug`].
#[derive(Clone)]
pub struct Session {
    secret: [u8; SECRET_BYTES],
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(<redacted>)")
    }
}

impl Session {
    /// A session with a fresh secret from the operating system's random source.
    ///
    /// # Errors
    /// Returns [`SecretsError::Random`] if the OS random source fails.
    pub fn new() -> Result<Self, SecretsError> {
        let mut secret = [0u8; SECRET_BYTES];
        rand::rngs::SysRng
            .try_fill_bytes(&mut secret)
            .map_err(|error| SecretsError::Random {
                prefix: "cannot make random bytes",
                reason: error.to_string(),
            })?;
        Ok(Self { secret })
    }

    /// A deterministic session for unit tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(byte: u8) -> Self {
        Self {
            secret: [byte; SECRET_BYTES],
        }
    }

    /// The cookie's value for `key`.
    #[must_use]
    pub fn value(&self, key: &str) -> String {
        let mut mac = Hmac::<Sha256>::new(&self.secret.into());
        mac.update(key.as_bytes());
        hex_encode(&mac.finalize().into_bytes())
    }

    /// The `Set-Cookie` value for `key`: HttpOnly, `SameSite=Lax`,
    /// the whole site, and no expiry date, so it ends with the browser.
    #[must_use]
    pub fn set_cookie(&self, key: &str) -> String {
        format!(
            "{COOKIE_NAME}={}; HttpOnly; SameSite=Lax; Path=/",
            self.value(key)
        )
    }

    /// Whether `cookie_headers` carry this run's cookie for `key` on a request
    /// whose `Sec-Fetch-Site` (`fetch_site`) lets it count.
    #[must_use]
    pub fn admits<'a>(
        &self,
        fetch_site: FetchSite,
        cookie_headers: impl IntoIterator<Item = &'a str>,
        key: &str,
    ) -> bool {
        if fetch_site != FetchSite::SameOriginOrNone {
            return false;
        }
        let expected = self.value(key);
        cookies(cookie_headers, COOKIE_NAME)
            .any(|presented| bool::from(presented.as_bytes().ct_eq(expected.as_bytes())))
    }
}

/// Every value of the cookie `name` in the `Cookie` header strings.
fn cookies<'a>(
    headers: impl IntoIterator<Item = &'a str>,
    name: &'a str,
) -> impl Iterator<Item = &'a str> {
    headers
        .into_iter()
        .flat_map(|value| value.split(';'))
        .filter_map(move |pair| {
            let (found, value) = pair.trim().split_once('=')?;
            (found.trim() == name).then_some(value.trim())
        })
}

/// The Settings URL of a Gateway listening on `port` with `key`.
#[must_use]
pub fn settings_url(port: u16, key: &str) -> String {
    format!("http://127.0.0.1:{port}/auth?key={}", encode(key))
}

/// `text` with every byte other than letters, digits, `-`, `.`, `_` and `~`
/// written as `%XX`.
fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// The first value of the field `name` in the query string `query`, decoded as
use gateway_platform::form_decode as decode;

/// `name`'s first value in a `query` string (without `?`), decoded as for
/// a form (`+` is a space, `%XX` a byte); `None` when there is no such field or
/// its value is not UTF-8 once decoded.
#[must_use]
pub fn query_value(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .find_map(|field| {
            let (found, value) = field.split_once('=').unwrap_or((field, ""));
            (decode(found)? == name).then_some(value)
        })
        .and_then(decode)
}

#[cfg(test)]
#[path = "session-tests.rs"]
mod tests;
