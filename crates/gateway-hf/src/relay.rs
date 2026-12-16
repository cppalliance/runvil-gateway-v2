//! Per-start HMAC-SHA256 tagged Hugging Face relay (`GET` and `HEAD
//! /admin/hf/relay/{tag}/{path}`): path validation, `Link` header rewriting,
//! response-header allowlisting, and bounded redirect/stream forwarding.

use crate::error::HfError;
use crate::hub::{self, Hub, Unreached};
use hmac::{Hmac, KeyInit as _, Mac as _};
use rand::TryRng as _;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, LINK, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use reqwest::{Client, Method, Response, Url};
use sha2::Sha256;
use std::fmt;
use std::time::Duration;
use subtle::ConstantTimeEq as _;

pub(crate) const KEY_BYTES: usize = 32;

const TAG_DIGITS: usize = 12;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const TOTAL_LIMIT: Duration = Duration::from_secs(30);

const PASSED: [&str; 10] = [
    "content-type",
    "etag",
    "last-modified",
    "cache-control",
    "x-repo-commit",
    "x-linked-etag",
    "x-linked-size",
    "x-error-code",
    "x-error-message",
    "x-total-count",
];

const SANDBOX: &str = "sandbox; default-src 'none'";

/// Per-start Hugging Face relay handle. All fields are private and `Debug`
/// hides both the HMAC key and the active tag.
pub struct Relay {
    tag: String,
    client: Client,
    connect: Duration,
    read: Duration,
    limit: Duration,
}

impl fmt::Debug for Relay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Relay")
            .field("connect", &self.connect)
            .field("read", &self.read)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Relay {
    /// Creates a new [`Relay`] for `address` keyed with 32 random bytes from
    /// the OS CSPRNG.
    ///
    /// # Errors
    /// Returns [`HfError::RelayKey`] if OS randomness fails or
    /// [`HfError::HttpClient`] if the HTTP client cannot be created.
    pub fn new(address: &str) -> Result<Self, HfError> {
        let mut key = [0; KEY_BYTES];
        rand::rngs::SysRng
            .try_fill_bytes(&mut key)
            .map_err(|error| HfError::RelayKey {
                reason: error.to_string(),
            })?;
        Self::with(&key, address, CONNECT_TIMEOUT, READ_TIMEOUT, TOTAL_LIMIT)
    }

    fn with(
        key: &[u8; KEY_BYTES],
        address: &str,
        connect: Duration,
        read: Duration,
        limit: Duration,
    ) -> Result<Self, HfError> {
        Ok(Self {
            tag: tag_of(key, address.trim_end_matches('/')),
            client: hub::client_with(connect, read)?,
            connect,
            read,
            limit,
        })
    }

    /// Relay path prefix `/admin/hf/relay/<tag>` exposed on `/health`.
    #[must_use]
    pub fn path(&self) -> String {
        format!("/admin/hf/relay/{}", self.tag)
    }

    /// Overall per-request timeout for relayed responses.
    #[must_use]
    pub const fn limit(&self) -> Duration {
        self.limit
    }

    /// Constant-time check that `tag` matches this start's relay tag.
    #[must_use]
    pub fn is_current(&self, tag: &str) -> bool {
        bool::from(tag.as_bytes().ct_eq(self.tag.as_bytes()))
    }

    /// Builds the `http://<host>/admin/hf/relay/<tag>` prefix used to rewrite
    /// upstream `Link` headers.
    #[must_use]
    pub fn link_prefix(&self, host: &str) -> String {
        format!("http://{host}/admin/hf/relay/{}", self.tag)
    }

    /// Resolves `<base_url>/<path>?<query>` for `token`, returning `None` if
    /// the resulting URL is malformed, carries a fragment, or leaves `base_url`.
    #[must_use]
    pub fn resolve_target(
        &self,
        base_url: &str,
        token: Option<&str>,
        path: &str,
        query: Option<&str>,
    ) -> Option<(Hub, Url)> {
        let hub = Hub::with_client(self.client.clone(), base_url, token);
        let url = target(&hub, path, query)?;
        Some((hub, url))
    }

    /// Sends a validated relay request up to `deadline` and returns the
    /// upstream response alongside sanitized/rewritten response headers.
    ///
    /// # Errors
    /// Returns [`HfError::RelayUnreached`] if connecting, redirects, or initial
    /// response headers fail or exceed `deadline`.
    pub async fn send(
        hub: &Hub,
        method: Method,
        url: Url,
        accept: &[HeaderValue],
        link_prefix: Option<&str>,
        base_path: &str,
        deadline: tokio::time::Instant,
    ) -> Result<(Response, HeaderMap), HfError> {
        let answered =
            tokio::time::timeout_at(deadline, hub.send_following(method, url, accept)).await;
        let upstream = match answered {
            Ok(Ok(upstream)) => upstream,
            Ok(Err(kind)) => {
                tracing::warn!(
                    "relaying from Hugging Face failed: no answer ({})",
                    kind.kind()
                );
                return Err(HfError::RelayUnreached { kind: kind.kind() });
            }
            Err(_) => {
                let kind = Unreached::ReadTimeout.kind();
                tracing::warn!("relaying from Hugging Face failed: no answer ({kind})");
                return Err(HfError::RelayUnreached { kind });
            }
        };
        let headers = passed_on(upstream.headers(), link_prefix, base_path, upstream.url());
        Ok((upstream, headers))
    }

    /// Classifies an upstream mid-stream read error into its loggable `<kind>`
    /// label (`connect error`, `read timeout`, `request error`, etc.).
    #[must_use]
    pub fn classify_stream_error(error: &reqwest::Error) -> &'static str {
        Unreached::of(error).kind()
    }
}

/// Deterministic [`Relay`] constructor for integration tests.
///
/// # Panics
/// Panics only if `reqwest` cannot initialize a local HTTP client in tests.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn relay_for_tests(
    key: [u8; KEY_BYTES],
    address: &str,
    connect: Duration,
    read: Duration,
    limit: Duration,
) -> Relay {
    #[expect(
        clippy::expect_used,
        reason = "test-only constructor matching existing test setup"
    )]
    Relay::with(&key, address, connect, read, limit).expect("build test Relay")
}

pub(crate) fn tag_of(key: &[u8], address: &str) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else {
        return String::new();
    };
    mac.update(address.as_bytes());
    let mut tag = gateway_platform::hex_encode(&mac.finalize().into_bytes());
    tag.truncate(TAG_DIGITS);
    tag
}

/// Whether `path` (before and after percent-decoding) is free of `.`, `..`, and
/// `\` traversal segments.
#[must_use]
pub fn path_allowed(path: &str) -> bool {
    path.split('/').all(|part| {
        percent_decoded(part)
            .split(|byte| *byte == b'/')
            .all(|piece| piece != b"." && piece != b".." && !piece.contains(&b'\\'))
    })
}

fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let hex = bytes
            .get(at + 1..at + 3)
            .filter(|pair| pair.iter().all(u8::is_ascii_hexdigit))
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        if let (b'%', Some(decoded)) = (byte, hex) {
            out.push(decoded);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    out
}

/// Whether a `Host` header value is a plain `host[:port]` safe to interpolate
/// into a rewritten `Link` header.
#[must_use]
pub fn link_host(host: &str) -> bool {
    let port_ok = |port: &str| {
        (1..=5).contains(&port.len())
            && port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok()
    };
    if let Some(rest) = host.strip_prefix('[') {
        let Some((inside, after)) = rest.split_once(']') else {
            return false;
        };
        return inside.parse::<std::net::Ipv6Addr>().is_ok()
            && (after.is_empty() || after.strip_prefix(':').is_some_and(port_ok));
    }
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.')
        && port.is_none_or(port_ok)
}

pub(crate) fn target(hub: &Hub, path: &str, query: Option<&str>) -> Option<Url> {
    let mut text = format!("{}/{path}", hub.base());
    if let Some(query) = query {
        text.push('?');
        text.push_str(query);
    }
    Url::parse(&text)
        .ok()
        .filter(|url| hub.may_carry_token(url) && url.fragment().is_none())
}

pub(crate) fn rewrite_link(value: &str, prefix: &str, base_path: &str, at: &Url) -> String {
    let base_path = base_path.trim_end_matches('/');
    link_parts(value)
        .into_iter()
        .filter_map(|part| rewrite_part(part, prefix, base_path, at))
        .collect::<Vec<_>>()
        .join(", ")
}

fn link_parts(value: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut in_url, mut in_quotes) = (0, false, false);
    for (at, character) in value.char_indices() {
        match character {
            '<' if !in_quotes => in_url = true,
            '>' if !in_quotes => in_url = false,
            '"' if !in_url => in_quotes = !in_quotes,
            ',' if !in_url && !in_quotes => {
                parts.push(&value[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&value[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn rewrite_part(part: &str, prefix: &str, base_path: &str, at: &Url) -> Option<String> {
    let Some(open) = part.find('<') else {
        return Some(part.to_owned());
    };
    let close = open + part[open..].find('>')?;
    let url = at.join(&part[open + 1..close]).ok()?;
    let path = url.path();
    let path = match path.strip_prefix(base_path) {
        Some(inside) if !base_path.is_empty() && (inside.is_empty() || inside.starts_with('/')) => {
            inside
        }
        _ => path,
    };
    let query = url
        .query()
        .map_or_else(String::new, |query| format!("?{query}"));
    Some(format!(
        "{}<{prefix}{path}{query}>{}",
        &part[..open],
        &part[close + 1..]
    ))
}

pub(crate) fn passed_on(
    upstream: &HeaderMap,
    link_prefix: Option<&str>,
    base_path: &str,
    at: &Url,
) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for name in PASSED {
        for value in upstream.get_all(name) {
            headers.append(HeaderName::from_static(name), value.clone());
        }
    }
    let links: Vec<String> = upstream
        .get_all(LINK)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| link_prefix.map(|prefix| rewrite_link(value, prefix, base_path, at)))
        .filter(|value| !value.is_empty())
        .collect();
    if let Ok(value) = HeaderValue::try_from(links.join(", "))
        && !links.is_empty()
    {
        headers.insert(LINK, value);
    }
    headers.insert(
        HeaderName::from_static("x-runvil-hf-upstream"),
        HeaderValue::from_static("1"),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(SANDBOX),
    );
    headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers
}

#[cfg(test)]
#[path = "relay-tests.rs"]
mod tests;
