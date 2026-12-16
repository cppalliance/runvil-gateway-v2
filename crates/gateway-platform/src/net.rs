//! Outbound HTTP client builder, canonical loopback URL detection, shared
//! GitHub release/asset host-allowlist policy, and digest-verified release
//! asset downloading.
//!
//! Release files come only over https from GitHub's own hosts, and redirects
//! are followed only there, at most 5. A token in `GH_TOKEN` or `GITHUB_TOKEN`
//! goes as a bearer token only to `api.github.com` itself, over https on port
//! 443, and never with a file download.
//!
//! A downloaded release file goes into a download folder, emptied first, with
//! progress. Its SHA-256 is worked out while it arrives and compared, in lower
//! case, with the published checksum. A file whose checksum differs is
//! downloaded once more; still different, it is refused and the download folder
//! removed.

use crate::digest::hex_encode;
use crate::error::PlatformError;
use crate::process::empty_dir;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hyper_util::client::proxy::matcher::{Intercept, Matcher};
use reqwest::header::USER_AGENT;
use reqwest::redirect::Policy;
use reqwest::{Client, ClientBuilder, Proxy, RequestBuilder, StatusCode, Url};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// GitHub's official REST API address.
pub const DEFAULT_GITHUB_API: &str = "https://api.github.com";

/// Maximum redirects followed on outbound manual-redirect requests (`S-17.4`,
/// `S-16.12`, `S-23.9`).
pub const MAX_REDIRECTS: usize = 20;

/// Maximum number of redirects followed on GitHub API and asset requests.
const GITHUB_MAX_REDIRECTS: usize = 5;

/// The hosts GitHub serves release files from.
const GITHUB_FILE_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

const GITHUB_API_HOST: &str = "api.github.com";

/// Where the proxy settings send a request for an address: `Some` proxy
/// (with its user and password), or `None` for a direct request.
pub(crate) type ProxyLookup = Arc<dyn Fn(&Url) -> Option<Url> + Send + Sync>;

/// One release asset published on GitHub.
#[derive(Debug, Clone, Deserialize)]
pub struct GitHubAsset {
    /// Its name.
    pub name: String,
    /// Its size in bytes.
    #[serde(default)]
    pub size: u64,
    /// GitHub's checksum, `sha256:<64 hex digits>`, if published.
    #[serde(default)]
    pub digest: Option<String>,
    /// Where it is downloaded from.
    pub browser_download_url: String,
}

impl GitHubAsset {
    /// The published SHA-256 in lower case, when the digest is
    /// `sha256:<64 hex digits>`.
    #[must_use]
    pub fn sha256(&self) -> Option<String> {
        let hex = self.digest.as_deref()?.strip_prefix("sha256:")?;
        (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| hex.to_ascii_lowercase())
    }
}

/// Whether `url` is an `http` or `https` address on this computer:
/// `localhost`, `*.localhost` (single trailing dot allowed, `..localhost`
/// rejected), or any canonical IPv4/IPv6 loopback IP literal.
#[must_use]
pub fn is_loopback_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| {
            let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
            name == "localhost"
                || (name.ends_with(".localhost") && !name.ends_with("..localhost"))
                || host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.to_canonical().is_loopback())
        })
}

/// The `User-Agent` every request carries (GitHub refuses requests without
/// one).
#[must_use]
pub fn user_agent() -> String {
    format!("runvil-gateway/{}", env!("CARGO_PKG_VERSION"))
}

/// The start of every client for places off this computer (GitHub, Hugging
/// Face). A release build follows the computer's proxy settings, read as
/// reqwest's `system-proxy` reads them (spec R-7): the `HTTPS_PROXY`,
/// `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` variables, else Windows'
/// Internet settings; this computer's own addresses always go direct
/// (`through_proxy`). Test builds (any build with
/// debug assertions, R-41) use no proxy, so a test never reads the
/// computer's proxy settings (spec R-42).
pub fn outside_client() -> ClientBuilder {
    let builder = Client::builder();
    if cfg!(debug_assertions) {
        builder.no_proxy()
    } else {
        through_proxy(builder, system_proxy())
    }
}

/// `builder` sending each request as `settings` say, except a request for
/// this computer's own addresses, which always goes direct.
pub(crate) fn through_proxy(builder: ClientBuilder, settings: ProxyLookup) -> ClientBuilder {
    builder.proxy(Proxy::custom(move |url: &Url| {
        if is_loopback_url(url) {
            None
        } else {
            settings(url)
        }
    }))
}

/// The computer's proxy settings, read once when called, as reqwest's own
/// `system-proxy` reads them: the `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY`
/// and `NO_PROXY` variables, else Windows' Internet settings. Only release
/// builds call this; tests never read the computer's settings (spec R-42).
fn system_proxy() -> ProxyLookup {
    let matcher = Matcher::from_system();
    Arc::new(move |url: &Url| named_proxy(&matcher, url))
}

/// The proxy `matcher` names for `url`, as an address carrying the proxy's
/// user and password, if any.
pub(crate) fn named_proxy(matcher: &Matcher, url: &Url) -> Option<Url> {
    let uri: hyper::Uri = url.as_str().parse().ok()?;
    let found = matcher.intercept(&uri)?;
    let mut proxy = Url::parse(&found.uri().to_string()).ok()?;
    if let Some((user, password)) = credentials(&found) {
        // reqwest hands the address back to hyper-util, which reads its
        // escapes again: a `%` of the user or password is written `%25`
        // (the URL library escapes the other characters it must).
        let password = password.replace('%', "%25");
        proxy.set_username(&user.replace('%', "%25")).ok()?;
        proxy
            .set_password(Some(password.as_str()).filter(|text| !text.is_empty()))
            .ok()?;
    }
    Some(proxy)
}

/// The user and password `found` carries: as they are for a SOCKS proxy,
/// read back from the `Basic` header for an HTTP one.
fn credentials(found: &Intercept) -> Option<(String, String)> {
    if let Some((user, password)) = found.raw_auth() {
        return Some((user.to_owned(), password.to_owned()));
    }
    let header = found.basic_auth()?.to_str().ok()?;
    let encoded = header.strip_prefix("Basic ")?;
    let decoded = String::from_utf8(BASE64_STANDARD.decode(encoded).ok()?).ok()?;
    let (user, password) = decoded.split_once(':')?;
    Some((user.to_owned(), password.to_owned()))
}

/// Whether a token may go to `api`: only `api.github.com` over https on
/// port 443 with no embedded credentials.
#[must_use]
pub fn github_token_allowed(api: &str) -> bool {
    Url::parse(api).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some(GITHUB_API_HOST)
            && url.port_or_known_default() == Some(443)
            && url.username().is_empty()
            && url.password().is_none()
    })
}

/// Whether a release file may be fetched from `url`: https on GitHub's own
/// hosts at the default port with no credentials, or, when the API is a
/// stand-in on this computer (`local_api`), an address on this computer.
#[must_use]
pub fn trusted_github_file_url(url: &str, local_api: bool) -> bool {
    Url::parse(url).is_ok_and(|url| trusted_hosts(&url, local_api, &GITHUB_FILE_HOSTS))
}

/// Whether a redirect may be followed to `url`: either a trusted asset host or
/// `api.github.com` (or loopback when `local_api` is `true`).
fn trusted_github_redirect(url: &Url, local_api: bool) -> bool {
    trusted_hosts(url, local_api, &GITHUB_FILE_HOSTS)
        || trusted_hosts(url, local_api, &[GITHUB_API_HOST])
}

fn trusted_hosts(url: &Url, local_api: bool, hosts: &[&str]) -> bool {
    let github = url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| hosts.contains(&host));
    github || (local_api && is_loopback_url(url))
}

/// Redirect policy allowing at most 5 hops and only to GitHub's own API and
/// asset hosts (or loopback when `local_api` is `true`).
#[must_use]
pub fn github_redirect_policy(local_api: bool) -> Policy {
    Policy::custom(move |attempt| {
        if attempt.previous().len() > GITHUB_MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if trusted_github_redirect(attempt.url(), local_api) {
            attempt.follow()
        } else {
            let to = attempt.url().to_string();
            attempt.error(format!(
                "a redirect to {to}, which is not one of GitHub's addresses"
            ))
        }
    })
}

/// The request for `asset`'s file, from its own address: never with the
/// GitHub token.
pub(crate) fn github_asset_request(client: &Client, asset: &GitHubAsset) -> RequestBuilder {
    client
        .get(&asset.browser_download_url)
        .header(USER_AGENT, user_agent())
}

/// Downloads `asset` (from release `tag`) into `folder` (emptied first) and
/// checks it against `sha256` (lower-case hex), trying once more when the
/// checksum differs. `progress` hears the bytes so far and the size expected,
/// never fewer than before: a second download holds at the first one's highest
/// until it passes it. Returns the downloaded file
/// path.
///
/// # Errors
/// Returns `EmptyDir`, `CreateDir`, or `GitHub*` [`PlatformError`] variants on
/// failure; removes `folder` when checksum verification fails after retry.
pub async fn download_github_asset(
    client: &Client,
    tag: &str,
    asset: &GitHubAsset,
    sha256: &str,
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, PlatformError> {
    let file = folder.join(&asset.name);
    let mut actual = String::new();
    let mut highest = 0u64;
    let mut forward = |done: u64, total: u64| {
        highest = highest.max(done);
        progress(highest, total);
    };
    for _ in 0..2 {
        empty_dir(folder)?;
        actual = fetch_asset_once(client, tag, asset, &file, &mut forward).await?;
        if actual == sha256 {
            return Ok(file);
        }
        tracing::warn!(
            "{} checksum mismatch: expected={sha256} actual={actual}",
            asset.name
        );
    }
    let _ = fs::remove_dir_all(folder);
    Err(PlatformError::GitHubChecksumMismatch {
        name: asset.name.clone(),
        expected: sha256.to_owned(),
        actual,
    })
}

/// One download of `asset` into `file`; its SHA-256 in lower-case hex.
async fn fetch_asset_once(
    client: &Client,
    tag: &str,
    asset: &GitHubAsset,
    file: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, PlatformError> {
    let name = &asset.name;
    let mut response = github_asset_request(client, asset)
        .send()
        .await
        .map_err(|source| PlatformError::GitHubDownloadRequest {
            name: name.clone(),
            source,
        })?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND | StatusCode::GONE => {
            return Err(PlatformError::GitHubDownloadMissing {
                tag: tag.to_owned(),
                name: name.clone(),
            });
        }
        status => {
            return Err(PlatformError::GitHubDownloadStatus {
                name: name.clone(),
                status,
            });
        }
    }
    // GitHub lists the size; more bytes than that are refused, so a
    // runaway download cannot fill the disk.
    let total = asset.size;
    let mut out = File::create(file).map_err(|source| PlatformError::GitHubDownloadIo {
        name: name.clone(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    progress(0, total);
    while let Some(chunk) =
        response
            .chunk()
            .await
            .map_err(|source| PlatformError::GitHubDownloadRequest {
                name: name.clone(),
                source,
            })?
    {
        received += chunk.len() as u64;
        if received > total {
            return Err(PlatformError::GitHubDownloadTooLong {
                name: name.clone(),
                total,
            });
        }
        hasher.update(&chunk);
        out.write_all(&chunk)
            .map_err(|source| PlatformError::GitHubDownloadIo {
                name: name.clone(),
                source,
            })?;
        progress(received, total);
    }
    out.sync_all()
        .map_err(|source| PlatformError::GitHubDownloadIo {
            name: name.clone(),
            source,
        })?;
    Ok(hex_encode(&hasher.finalize()))
}

/// Whether `url` has the same scheme, ASCII-case-insensitive host, and
/// effective port as `base`, with a path inside `base`'s path on whole-segment
/// boundaries.
#[must_use]
pub fn same_place(base: &Url, url: &Url) -> bool {
    let inside = |base_path: &str, path: &str| {
        let base_path = base_path.trim_end_matches('/');
        base_path.is_empty()
            || path == base_path
            || path
                .strip_prefix(base_path)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    url.scheme() == base.scheme()
        && url
            .host_str()
            .zip(base.host_str())
            .is_some_and(|(host, base_host)| host.eq_ignore_ascii_case(base_host))
        && url.port_or_known_default() == base.port_or_known_default()
        && inside(base.path(), url.path())
}

/// Resolves the redirect target of `response` (`301`, `302`, `303`, `307`, `308`
/// with a valid `Location` header) against `url`.
#[must_use]
pub fn follow_redirect(url: &Url, response: &reqwest::Response) -> Option<Url> {
    let redirecting = matches!(
        response.status(),
        StatusCode::MOVED_PERMANENTLY
            | StatusCode::FOUND
            | StatusCode::SEE_OTHER
            | StatusCode::TEMPORARY_REDIRECT
            | StatusCode::PERMANENT_REDIRECT
    );
    if !redirecting {
        return None;
    }
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    url.join(location).ok()
}

/// Decodes an `application/x-www-form-urlencoded` field (`+` -> `' '`, valid
/// `%XX` hex -> byte, bare `%` preserved); returns `None` when the decoded
/// bytes are not valid UTF-8.
#[must_use]
pub fn form_decode(text: &str) -> Option<String> {
    decode_with(text, true)
}

/// Decodes an RFC 3986 percent-encoded path segment (valid `%XX` hex -> byte,
/// `+` preserved literally, bare `%` preserved); returns `None` when the
/// decoded bytes are not valid UTF-8.
#[must_use]
pub fn percent_decode(text: &str) -> Option<String> {
    decode_with(text, false)
}

fn decode_with(text: &str, plus_as_space: bool) -> Option<String> {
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
            (b'+', None) if plus_as_space => {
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
#[path = "net-proxy-tests.rs"]
mod proxy_tests;

#[cfg(test)]
#[path = "net-trust-tests.rs"]
mod trust_tests;

#[cfg(test)]
#[path = "net-fetch-tests.rs"]
mod fetch_tests;
