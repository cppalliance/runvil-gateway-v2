//! Signing in to the page (C-8.3, S-3.3): the Settings URL
//! `http://127.0.0.1:<port>/auth?key=<key>`, and the sign-in cookie
//! `runvil-gateway-session` that `GET /auth` sets (its route is in
//! [`routes`]).
//!
//! The cookie's value is HMAC-SHA256 of the key, keyed with a secret chosen
//! at each start, written as 64 lower-case hexadecimal digits. It proves
//! the key without holding it, and a cookie made before a restart (or for
//! another key) matches nothing. It counts in place of the key only on a
//! request whose `Sec-Fetch-Site` header is present and `same-origin` or
//! `none`.
//!
//! The area also holds the named API keys ([`named_keys`], S-3.16) and
//! the identity proof ([`identity`], S-3.17).

mod identity;
pub(crate) mod named_keys;
mod routes;

use crate::http::trust::FetchSite;
use crate::http::trust::fetch_site;
use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use hmac::Hmac;
use hmac::KeyInit as _;
use hmac::Mac as _;
use rand::TryRng as _;
use sha2::Sha256;
use std::fmt;
use std::fmt::Write as _;
use subtle::ConstantTimeEq as _;
/// The cookie's name.
pub(crate) const COOKIE_NAME: &str = "runvil-gateway-session";

/// The size of the secret chosen at each start: SHA-256's block.
const SECRET_BYTES: usize = 64;

/// The sign-in secret of this run.
#[derive(Clone)]
pub(crate) struct Session {
    secret: [u8; SECRET_BYTES],
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(<redacted>)")
    }
}

impl Session {
    /// A session with a fresh secret from the operating system's random
    /// source, or why there is none.
    pub(crate) fn new() -> Result<Self, String> {
        let mut secret = [0u8; SECRET_BYTES];
        rand::rngs::SysRng
            .try_fill_bytes(&mut secret)
            .map_err(|error| error.to_string())?;
        Ok(Self { secret })
    }

    /// A session with this secret, for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests(byte: u8) -> Self {
        Self {
            secret: [byte; SECRET_BYTES],
        }
    }

    /// The cookie's value for `key`.
    pub(crate) fn value(&self, key: &str) -> String {
        let mut mac = Hmac::<Sha256>::new(&self.secret.into());
        mac.update(key.as_bytes());
        crate::log::digest::hex_encode(&mac.finalize().into_bytes())
    }

    /// The `Set-Cookie` value for `key` (S-3.3): HttpOnly, `SameSite=Lax`,
    /// the whole site, and no expiry date, so it ends with the browser.
    pub(crate) fn set_cookie(&self, key: &str) -> String {
        format!(
            "{COOKIE_NAME}={}; HttpOnly; SameSite=Lax; Path=/",
            self.value(key)
        )
    }

    /// Whether `headers` carry this run's cookie for `key` on a request
    /// whose `Sec-Fetch-Site` lets it count (S-3.3).
    pub(crate) fn admits(&self, headers: &HeaderMap, key: &str) -> bool {
        if fetch_site(headers) != FetchSite::SameOriginOrNone {
            return false;
        }
        let expected = self.value(key);
        cookies(headers, COOKIE_NAME)
            .any(|presented| bool::from(presented.as_bytes().ct_eq(expected.as_bytes())))
    }
}

/// Every value of the cookie `name` in the `Cookie` headers.
fn cookies<'h>(headers: &'h HeaderMap, name: &'h str) -> impl Iterator<Item = &'h str> + 'h {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(move |pair| {
            let (found, value) = pair.trim().split_once('=')?;
            (found.trim() == name).then_some(value.trim())
        })
}

/// The Settings URL (C-8.3) of a Gateway listening on `port` with `key`.
pub(crate) fn settings_url(port: u16, key: &str) -> String {
    format!("http://127.0.0.1:{port}/auth?key={}", encode(key))
}

/// `text` with every byte other than letters, digits, `-`, `.`, `_` and
/// `~` written as `%XX`.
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

/// The first value of the field `name` in the query string `query`, decoded
/// as a form (`+` is a space, `%XX` a byte); `None` when there is no such
/// field or its value is not UTF-8 once decoded.
pub(crate) fn query_value(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .find_map(|field| {
            let (found, value) = field.split_once('=').unwrap_or((field, ""));
            (decode(found)? == name).then_some(value)
        })
        .and_then(decode)
}

/// `text` decoded as a form field; `None` when it is not UTF-8 once decoded.
pub(crate) fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let escaped = (byte == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (byte, escaped) {
            (_, Some(value)) => {
                decoded.push(value);
                at += 3;
            }
            (b'+', None) => {
                decoded.push(b' ');
                at += 1;
            }
            (other, None) => {
                decoded.push(other);
                at += 1;
            }
        }
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
#[path = "auth-tests.rs"]
mod tests;
