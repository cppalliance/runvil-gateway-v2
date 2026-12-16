//! Talking to Hugging Face: origin-scoped bearer token forwarding, manual
//! redirect handling, and anonymous retry state on 401 refusals.
//!
//! Every request sends `User-Agent: runvil-gateway/<version>`, allows 15
//! seconds to connect and 60 seconds for each read, and follows redirects
//! itself (301, 302, 303, 307 and 308 with a `Location`, at most 20, the
//! method kept). The token goes only to an address matching `[hf] base_url`'s
//! scheme, host (case-insensitive) and port, with a path inside its path as
//! whole segments; once a redirect leaves that address, `token_allowed` latches
//! to `false` for the rest of the redirect chain so external CDN/file hosts
//! never see the bearer token.

use crate::error::HfError;
use gateway_platform::{
    MAX_REDIRECTS, causes as chain, follow_redirect as redirect, is_loopback_url as on_loopback,
    outside_client, same_place, user_agent,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue, RANGE, USER_AGENT};
use reqwest::redirect::Policy;
use reqwest::{Client, Method, Response, StatusCode, Url};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// How long making a connection may take.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// How long Hugging Face may stay silent in the middle of an answer.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Which advice ends a 401/403 access refusal message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Advice {
    /// Advise saving a token in Settings or setting `HF_TOKEN`.
    #[default]
    Settings,
    /// Advise sending a token in the `X-Runvil-HF-Token` header.
    Header,
}

/// Which redirects a request follows (crate-private).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Redirects {
    /// Any redirect target (Hugging Face API and repo file downloads).
    Any,
    /// Only `https` redirect targets (pinned links in release builds).
    HttpsOnly,
    /// Only loopback redirect targets (pinned links in test/debug stand-ins).
    Loopback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GetError {
    NoAnswer(String),
    Refused(String),
}

fn refused(rule: Redirects, next: &Url) -> Option<&'static str> {
    match rule {
        Redirects::Any => None,
        Redirects::HttpsOnly => (next.scheme() != "https")
            .then_some("a redirect to an address that is not https is not followed"),
        Redirects::Loopback => (!on_loopback(next))
            .then_some("a redirect off this computer is not followed in a test build"),
    }
}

/// Hugging Face client scoped to `[hf] base_url` and an optional bearer token.
/// All fields are private and `Debug` redacts the token.
#[derive(Clone)]
pub struct Hub {
    base: String,
    base_url: Option<Url>,
    token: Option<String>,
    client: Client,
    record: Option<Arc<RetryRecord>>,
    advice: Advice,
}

impl fmt::Debug for Hub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hub")
            .field("base", &self.base)
            .field("token", &self.token.as_ref().map(|_| "<hidden>"))
            .finish_non_exhaustive()
    }
}

/// Builds an HTTP client for Hugging Face (15s connect, 60s read, manual
/// redirects, compression disabled so relayed/downloaded bytes and headers stay
/// exact).
///
/// # Errors
/// Returns [`HfError::HttpClient`] if `reqwest` cannot initialize TLS/client state.
pub fn client() -> Result<Client, HfError> {
    client_with(CONNECT_TIMEOUT, READ_TIMEOUT)
}

pub(crate) fn client_with(connect: Duration, read: Duration) -> Result<Client, HfError> {
    outside_client()
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .connect_timeout(connect)
        .read_timeout(read)
        .redirect(Policy::none())
        .build()
        .map_err(HfError::HttpClient)
}

impl Hub {
    /// Creates a [`Hub`] at `base` (trimming any trailing `/`) with its own HTTP
    /// client, sending `token` only to URLs inside `base`.
    ///
    /// # Errors
    /// Returns [`HfError::HttpClient`] if the HTTP client cannot be created.
    pub fn new(base: &str, token: Option<&str>) -> Result<Self, HfError> {
        Ok(Self::with_client(client()?, base, token))
    }

    /// Creates a [`Hub`] sharing `client`.
    #[must_use]
    pub fn with_client(client: Client, base: &str, token: Option<&str>) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            base_url: Url::parse(base).ok(),
            token: token
                .map(str::trim)
                .filter(|token| !token.is_empty())
                .map(str::to_owned),
            client,
            record: None,
            advice: Advice::Settings,
        }
    }

    /// Configures which [`Advice`] suffix ends 401/403 access refusals.
    #[must_use]
    pub const fn advising(mut self, advice: Advice) -> Self {
        self.advice = advice;
        self
    }

    /// Returns the configured [`Advice`] suffix for access refusals.
    #[must_use]
    pub const fn advice(&self) -> Advice {
        self.advice
    }

    /// Enables anonymous retry tracking for model loads, version listings, and
    /// repo capability checks (retries anonymously on 401, re-trying with the
    /// token only if anonymous access also returns 401).
    #[must_use]
    pub fn retrying_for_load(self) -> Self {
        self.retrying(Retry::Load)
    }

    /// Enables anonymous retry tracking for download jobs (once Hugging Face
    /// rejects the token with 401 and anonymous access succeeds, the token is
    /// never sent again for the rest of the download).
    #[must_use]
    pub fn retrying_for_download(self) -> Self {
        self.retrying(Retry::Download)
    }

    pub(crate) fn retrying(mut self, mode: Retry) -> Self {
        self.record = Some(Arc::new(RetryRecord::new(mode)));
        self
    }

    /// Whether a refused-token retry succeeded anonymously (`ReadWithout`).
    #[must_use]
    pub fn token_read_without(&self) -> bool {
        self.noted() == Noted::ReadWithout
    }

    /// Whether Hugging Face rejected the token (401) and the anonymous retry
    /// failed as well (`FailedToo`).
    #[must_use]
    pub fn token_failed_too(&self) -> bool {
        self.noted() == Noted::FailedToo
    }

    pub(crate) fn noted(&self) -> Noted {
        self.record
            .as_ref()
            .map_or(Noted::Nothing, |record| record.get())
    }

    /// Configured `[hf] base_url` without a trailing `/`.
    #[must_use]
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Whether the bearer token is permitted to be sent to `url`.
    pub(crate) fn may_carry_token(&self, url: &Url) -> bool {
        self.base_url
            .as_ref()
            .is_some_and(|base| same_place(base, url))
    }

    pub(crate) async fn get(&self, url: &str, from: Option<u64>) -> Result<Response, String> {
        self.get_following(url, from, Redirects::Any)
            .await
            .map_err(|error| match error {
                GetError::NoAnswer(reason) | GetError::Refused(reason) => reason,
            })
    }

    pub(crate) async fn get_following(
        &self,
        url: &str,
        from: Option<u64>,
        rule: Redirects,
    ) -> Result<Response, GetError> {
        match &self.record {
            Some(record) if self.token.is_some() => get(self, record, url, from, rule).await,
            _ => self
                .send(url, from, rule, true)
                .await
                .map(|(response, _)| response)
                .map_err(|(error, _)| error),
        }
    }

    async fn send(
        &self,
        url: &str,
        from: Option<u64>,
        rule: Redirects,
        with_token: bool,
    ) -> Result<(Response, bool), (GetError, &'static str)> {
        const OTHER: &str = "request error";
        let mut url = Url::parse(url).map_err(|error| {
            let reason = format!("{url} is not an address ({error})");
            (GetError::NoAnswer(reason), OTHER)
        })?;
        let mut token_allowed = with_token;
        for _ in 0..=MAX_REDIRECTS {
            // Once a redirect leaves `[hf] base_url`, `token_allowed` stays
            // false for every subsequent hop so an external file host never
            // sees the token even if it redirects back.
            token_allowed = token_allowed && self.may_carry_token(&url);
            let mut request = self
                .client
                .get(url.clone())
                .header(USER_AGENT, user_agent());
            if let Some(from) = from.filter(|from| *from > 0) {
                request = request.header(RANGE, format!("bytes={from}-"));
            }
            let token = self.token.as_deref().filter(|_| token_allowed);
            if let Some(token) = token {
                request = request.header(AUTHORIZATION, format!("Bearer {token}"));
            }
            let response = request.send().await.map_err(|error| {
                let kind = match (error.is_timeout(), error.is_connect()) {
                    (true, _) => "timeout",
                    (false, true) => "connection error",
                    (false, false) => OTHER,
                };
                (GetError::NoAnswer(chain(&error)), kind)
            })?;
            let Some(next) = redirect(&url, &response) else {
                return Ok((response, token.is_some()));
            };
            if let Some(reason) = refused(rule, &next) {
                return Err((GetError::Refused(reason.to_owned()), OTHER));
            }
            url = next;
        }
        let reason = format!("more than {MAX_REDIRECTS} redirects");
        Err((GetError::NoAnswer(reason), OTHER))
    }

    pub(crate) async fn send_following(
        &self,
        method: Method,
        url: Url,
        accept: &[HeaderValue],
    ) -> Result<Response, Unreached> {
        let mut url = url;
        let mut token_allowed = true;
        for _ in 0..=MAX_REDIRECTS {
            token_allowed = token_allowed && self.may_carry_token(&url);
            let mut request = self
                .client
                .request(method.clone(), url.clone())
                .header(USER_AGENT, user_agent());
            if accept.is_empty() {
                request = request.header(ACCEPT, "*/*");
            }
            for value in accept {
                request = request.header(ACCEPT, value.clone());
            }
            if let Some(token) = self.token.as_deref().filter(|_| token_allowed) {
                request = request.header(AUTHORIZATION, format!("Bearer {token}"));
            }
            let response = request
                .send()
                .await
                .map_err(|error| Unreached::of(&error))?;
            let Some(next) = redirect(&url, &response) else {
                return Ok(response);
            };
            url = next;
        }
        Err(Unreached::TooManyRedirects)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unreached {
    ConnectError,
    ConnectTimeout,
    ReadTimeout,
    TooManyRedirects,
    InvalidAddress,
    RequestError,
}

impl Unreached {
    pub(crate) fn of(error: &reqwest::Error) -> Self {
        match (error.is_connect(), error.is_timeout()) {
            (true, true) => Self::ConnectTimeout,
            (true, false) => Self::ConnectError,
            (false, true) => Self::ReadTimeout,
            _ if error.is_builder() => Self::InvalidAddress,
            _ => Self::RequestError,
        }
    }

    pub(crate) const fn kind(self) -> &'static str {
        match self {
            Self::ConnectError => "connect error",
            Self::ConnectTimeout => "connect timeout",
            Self::ReadTimeout => "read timeout",
            Self::TooManyRedirects => "too many redirects",
            Self::InvalidAddress => "invalid address",
            Self::RequestError => "request error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Body {
    Whole(Vec<u8>),
    Cut(Vec<u8>),
}

pub(crate) async fn read_at_most(mut response: Response, max: usize) -> Result<Body, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| chain(&error))? {
        let room = max - body.len();
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            return Ok(Body::Cut(body));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Body::Whole(body))
}

/// Percent-encodes `part` as a single URL path segment (every byte outside
/// ASCII alphanumeric and `-._~` encoded as `%XX`).
#[must_use]
pub fn encode_part(part: &str) -> String {
    use std::fmt::Write as _;
    part.bytes().fold(String::new(), |mut text, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
        text
    })
}

pub(crate) fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_part)
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retry {
    Load,
    Download,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Noted {
    #[default]
    Nothing,
    ReadWithout,
    FailedToo,
}

#[derive(Debug)]
pub(crate) struct RetryRecord {
    mode: Retry,
    noted: Mutex<Noted>,
}

impl RetryRecord {
    pub(crate) const fn new(mode: Retry) -> Self {
        Self {
            mode,
            noted: Mutex::new(Noted::Nothing),
        }
    }

    pub(crate) fn get(&self) -> Noted {
        *self.noted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, noted: Noted) {
        *self.noted.lock().unwrap_or_else(PoisonError::into_inner) = noted;
    }

    fn read_without(&self, warn: bool) {
        if warn {
            tracing::warn!(
                "Hugging Face refused the credential (401); read anonymously instead. Update or clear the Hugging Face token."
            );
        }
        if self.mode == Retry::Download && self.get() != Noted::ReadWithout {
            tracing::warn!(
                "Hugging Face rejected the saved token (HTTP 401); downloading without it. Update or remove the token in Settings if it has expired or been revoked."
            );
        }
        self.set(Noted::ReadWithout);
    }

    fn failed_too(&self, kind: &str) {
        tracing::info!(
            "Hugging Face refused the credential (401); the anonymous retry failed too: {kind}"
        );
        self.set(Noted::FailedToo);
    }
}

fn entry_not_found(response: &Response) -> bool {
    response.status() == StatusCode::NOT_FOUND
        && response
            .headers()
            .get("x-error-code")
            .is_some_and(|code| code.as_bytes() == b"EntryNotFound")
}

pub(crate) async fn get(
    hub: &Hub,
    record: &RetryRecord,
    url: &str,
    from: Option<u64>,
    rule: Redirects,
) -> Result<Response, GetError> {
    let send = |with_token: bool| hub.send(url, from, rule, with_token);
    match (record.mode, record.get()) {
        // Once refused, a download never sends the token again.
        (Retry::Download, Noted::ReadWithout | Noted::FailedToo) => send(false)
            .await
            .map(|(answer, _)| answer)
            .map_err(|(error, _)| error),
        (Retry::Load, Noted::ReadWithout) => {
            let (without, _) = send(false).await.map_err(|(error, _)| error)?;
            if without.status() != StatusCode::UNAUTHORIZED {
                return Ok(without);
            }
            drop(without);
            let (again, carried) = send(true).await.map_err(|(error, _)| error)?;
            if carried && again.status() == StatusCode::UNAUTHORIZED {
                record.set(Noted::FailedToo);
            }
            Ok(again)
        }
        (_, Noted::Nothing) | (Retry::Load, Noted::FailedToo) => {
            let (first, carried) = send(true).await.map_err(|(error, _)| error)?;
            if !carried || first.status() != StatusCode::UNAUTHORIZED {
                return Ok(first);
            }
            match send(false).await {
                Ok((again, _)) if again.status().as_u16() < 400 => {
                    record.read_without(true);
                    Ok(again)
                }
                Ok((again, _)) if entry_not_found(&again) => {
                    record.read_without(false);
                    Ok(again)
                }
                Ok((again, _)) => {
                    record.failed_too(&format!("HTTP {}", again.status().as_u16()));
                    Ok(first)
                }
                Err((_, kind)) => {
                    record.failed_too(kind);
                    Ok(first)
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "hub-refused-tests.rs"]
pub(super) mod refused_tests;

#[cfg(test)]
#[path = "hub-refused-logs-tests.rs"]
mod logs_tests;
