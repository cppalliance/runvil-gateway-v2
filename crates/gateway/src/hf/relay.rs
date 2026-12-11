//! The Hugging Face relay (S-17.11, S-17.12): `GET` and `HEAD
//! /admin/hf/relay/{tag}/{path}`, signed up in `routes`, so the Settings
//! page can browse a mirror, or gated and private repos with the owner's
//! token, through the Gateway.
//!
//! The relay reaches only the Hugging Face address in use (`[hf] base_url`,
//! read at start): `<tag>` must be this start's tag of that address
//! (S-4.15: the first 12 lower-case hexadecimal digits of HMAC-SHA256 of
//! the address, keyed with 32 random bytes chosen at each start), and no
//! part of `<path>`, percent-decoded and split at `/` again, may be `.` or
//! `..` or hold a `\`; an address built outside the Hugging Face address is
//! refused all the same. Nothing refused is sent. The caller's body is
//! never read or sent, nor any of its headers but `Accept`; the token of
//! S-17.5 goes only where S-17.4 allows ([`crate::download::hub`]).
//!
//! Hugging Face's answer is streamed back, one piece in memory at a time,
//! with its status and only S-17.12's headers, plus
//! `X-Runvil-HF-Upstream: 1` and the Gateway's own protections (`nosniff`,
//! a sandboxing `Content-Security-Policy`, `X-Frame-Options: DENY`,
//! `Referrer-Policy: no-referrer`), so nothing relayed runs on the
//! Gateway's address and no cookie is set there. `Link` is rewritten so
//! next pages come back through the relay. Limits: 10 seconds to connect,
//! 30 seconds for each read, at most 20 redirects, and 30 seconds for the
//! whole answer, as the other Hugging Face browsing calls (S-17.13,
//! S-17.14); an answer still coming then is cut off.

use crate::download::hub;
use axum::http::HeaderMap;
use axum::http::HeaderName;
use axum::http::HeaderValue;
use axum::http::header::LINK;
use axum::http::header::REFERRER_POLICY;
use axum::http::header::X_CONTENT_TYPE_OPTIONS;
use axum::http::header::X_FRAME_OPTIONS;
use hmac::Hmac;
use hmac::KeyInit as _;
use hmac::Mac as _;
use rand::TryRng as _;
use reqwest::Client;
use reqwest::Url;
use sha2::Sha256;
use std::fmt;
use std::time::Duration;
use subtle::ConstantTimeEq as _;
/// The size of the key chosen at each start (S-4.15).
pub(crate) const KEY_BYTES: usize = 32;

/// How many hexadecimal digits the tag has (S-4.15).
const TAG_DIGITS: usize = 12;

/// How long making a connection may take (S-17.11).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long Hugging Face may stay silent in the middle of an answer
/// (S-17.11).
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Hugging Face's headers passed on (S-17.12).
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

/// The policy of every relayed answer: nothing in it runs, and it is its
/// own origin, never the Gateway's.
const SANDBOX: &str = "sandbox; default-src 'none'";

/// The relay, one per Gateway: this start's tag, its own HTTP client and
/// its limits. Its `Debug` shows neither key nor tag.
pub(crate) struct Relay {
    pub(in crate::hf) tag: String,
    pub(in crate::hf) client: Client,
    /// How long making a connection may take.
    connect: Duration,
    /// How long Hugging Face may stay silent in the middle of an answer.
    read: Duration,
    /// How long the whole answer may take.
    pub(in crate::hf) limit: Duration,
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
    /// The relay for the Hugging Face address `address`, keyed with 32
    /// random bytes chosen now, with S-17.11's limits and S-17.13's 30
    /// seconds in all; or why it could not be set up.
    pub(crate) fn new(address: &str) -> Result<Self, String> {
        let mut key = [0; KEY_BYTES];
        rand::rngs::SysRng
            .try_fill_bytes(&mut key)
            .map_err(|error| format!("cannot choose the relay's key ({error})"))?;
        Self::with(
            &key,
            address,
            CONNECT_TIMEOUT,
            READ_TIMEOUT,
            crate::hf::LIMIT,
        )
    }

    /// The relay for `address` keyed with `key`, with these limits.
    fn with(
        key: &[u8; KEY_BYTES],
        address: &str,
        connect: Duration,
        read: Duration,
        limit: Duration,
    ) -> Result<Self, String> {
        Ok(Self {
            tag: tag_of(key, address.trim_end_matches('/')),
            client: hub::client_with(connect, read)?,
            connect,
            read,
            limit,
        })
    }

    /// The relay with `key` and these limits, for tests.
    #[cfg(test)]
    pub(crate) fn for_tests(
        key: [u8; KEY_BYTES],
        address: &str,
        connect: Duration,
        read: Duration,
        limit: Duration,
    ) -> Self {
        Self::with(&key, address, connect, read, limit).unwrap_or_else(|error| panic!("{error}"))
    }

    /// The relay's path with this start's tag, as `/health` gives it
    /// (S-4.15).
    pub(crate) fn path(&self) -> String {
        format!("/admin/hf/relay/{}", self.tag)
    }

    /// Whether `tag` is this start's tag, exactly.
    pub(in crate::hf) fn is_current(&self, tag: &str) -> bool {
        bool::from(tag.as_bytes().ct_eq(self.tag.as_bytes()))
    }
}

/// The tag of `address` under `key` (S-4.15): the first 12 lower-case
/// hexadecimal digits of HMAC-SHA256 of the address.
pub(crate) fn tag_of(key: &[u8], address: &str) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key) else {
        return String::new();
    };
    mac.update(address.as_bytes());
    let mut tag = crate::log::digest::hex_encode(&mac.finalize().into_bytes());
    tag.truncate(TAG_DIGITS);
    tag
}

/// Whether `path`, as sent, may be relayed (S-17.11): each `/`-separated
/// part is percent-decoded and split at `/` again, and none may be `.` or
/// `..` or hold a `\`.
pub(crate) fn path_allowed(path: &str) -> bool {
    path.split('/').all(|part| {
        percent_decoded(part)
            .split(|byte| *byte == b'/')
            .all(|piece| piece != b"." && piece != b".." && !piece.contains(&b'\\'))
    })
}

/// `text` with each `%XX` turned into its byte; any other `%` kept.
fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let hex = bytes
            .get(at + 1..at + 3)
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

/// Whether `host`, a request's `Host`, is a plain `host[:port]` that may
/// go into a `Link` (S-17.12): a name of letters, digits, `-` and `.`, or
/// an IPv6 address in `[...]`, with at most a port of digits.
pub(crate) fn link_host(host: &str) -> bool {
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

/// The address `<address>/<path>?<query>`, path and query exactly as sent;
/// `None` when it is not an address or leaves the Hugging Face address.
pub(in crate::hf) fn target(hub: &hub::Hub, path: &str, query: Option<&str>) -> Option<Url> {
    let mut text = format!("{}/{path}", hub.base());
    if let Some(query) = query {
        text.push('?');
        text.push_str(query);
    }
    Url::parse(&text)
        .ok()
        .filter(|url| hub.may_carry_token(url) && url.fragment().is_none())
}

/// `value`, a `Link` header, with each `<url>` made to come back through the
/// relay (S-17.12): `<{prefix}<url's path><?query>>`, where a path inside
/// `base_path` (the Hugging Face address's own path) loses it; `url` is read
/// from `at`, where the answer came from. A part whose address cannot be
/// read is dropped; a part without `<...>` is kept as it is; the parts are
/// joined with `, `.
pub(crate) fn rewrite_link(value: &str, prefix: &str, base_path: &str, at: &Url) -> String {
    let base_path = base_path.trim_end_matches('/');
    link_parts(value)
        .into_iter()
        .filter_map(|part| rewrite_part(part, prefix, base_path, at))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The parts of a `Link` value: split at commas outside `<...>` and quotes,
/// each trimmed, empty ones left out.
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

/// One part of a `Link` value, rewritten; none when its address cannot be
/// read.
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

/// The headers of a relayed answer from `upstream` (S-17.12): only the
/// passed ones, `Link` rewritten through `link_prefix` (left out without
/// one), the upstream mark and the Gateway's protections.
pub(in crate::hf) fn passed_on(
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
