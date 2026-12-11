//! Talking to Hugging Face (S-17.4, S-18.1): its address, the token and the
//! redirects.
//!
//! Every request sends `User-Agent: runvil-gateway/<version>`, allows 15
//! seconds to connect and 60 seconds for each read, and follows redirects
//! itself (301, 302, 303, 307 and 308 with a `Location`, at most 20, the
//! method kept). The token goes only to an address with `[hf] base_url`'s
//! scheme, host (letter case aside) and port, with a path inside its path
//! as whole segments; once a redirect leaves that address, the token is not
//! sent again for that request, so a file host never sees it. A pinned
//! link's request (S-18.37) follows a redirect only to an `https` address
//! in the real Gateway, and only to this computer in a test build
//! ([`Redirects`]); one it refuses is never requested. A load's, a
//! download's or a version list's reads may be sent again without a token
//! Hugging Face refuses (`refused`, S-17.6).

use crate::download::list::Advice;
use crate::llama::github::chain;
use crate::llama::github::outside_client;
use crate::llama::github::user_agent;
use reqwest::Client;
use reqwest::Method;
use reqwest::Response;
use reqwest::StatusCode;
use reqwest::Url;
use reqwest::header::ACCEPT;
use reqwest::header::AUTHORIZATION;
use reqwest::header::HeaderValue;
use reqwest::header::LOCATION;
use reqwest::header::RANGE;
use reqwest::header::USER_AGENT;
use reqwest::redirect::Policy;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;
/// How long making a connection may take (S-18.1).
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// How long Hugging Face may stay silent in the middle of an answer
/// (S-18.1).
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// The most redirects one request follows (S-17.4).
pub(crate) const MAX_REDIRECTS: usize = 20;

/// Which redirects a request follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Redirects {
    /// Any (Hugging Face's own requests).
    Any,
    /// Only to `https` addresses (a pinned link in the real Gateway).
    HttpsOnly,
    /// Only to addresses on this computer (a pinned link in a test build,
    /// whose stand-in is on loopback).
    Loopback,
}

/// Why a request got no answer to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GetError {
    /// No answer: worth another try.
    NoAnswer(String),
    /// A redirect the rule does not follow: final.
    Refused(String),
}

/// Whether `url` is an `http` or `https` address on this computer:
/// `localhost` or a name ending `.localhost` (any letter case, one closing
/// `.` allowed), as the page's rule reads them (`web/src/core/card.ts`), or
/// a loopback address (an IPv4 one written as IPv6 too). A name that only
/// looks up to a loopback address is not one.
pub(crate) fn on_loopback(url: &Url) -> bool {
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

/// Why `rule` does not follow a redirect to `next`, if it does not.
fn refused(rule: Redirects, next: &Url) -> Option<&'static str> {
    match rule {
        Redirects::Any => None,
        Redirects::HttpsOnly => (next.scheme() != "https")
            .then_some("a redirect to an address that is not https is not followed"),
        Redirects::Loopback => (!on_loopback(next))
            .then_some("a redirect off this computer is not followed in a test build"),
    }
}

/// Hugging Face at `[hf] base_url`, with the token a request may carry.
/// Its `Debug` never shows the token.
#[derive(Clone)]
pub(crate) struct Hub {
    base: String,
    base_url: Option<Url>,
    token: Option<String>,
    client: Client,
    /// The record of a refused token (S-17.6), for a load's, a download's
    /// or a version list's reads only.
    record: Option<Arc<self::Record>>,
    /// The advice ending a refusal of access (S-18.4).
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

/// An HTTP client for Hugging Face: 15 seconds to connect, 60 seconds for
/// each read, redirects followed by [`Hub::get`] itself (S-17.3, S-17.4).
pub(crate) fn client() -> Result<Client, String> {
    client_with(CONNECT_TIMEOUT, READ_TIMEOUT)
}

/// An HTTP client with these limits. It never asks for a compressed answer
/// nor unpacks one, whatever reqwest's features the workspace turns on, so
/// files, sizes and relayed answers stay as Hugging Face sent them and
/// only the headers the spec lists are sent (S-17.11).
pub(crate) fn client_with(connect: Duration, read: Duration) -> Result<Client, String> {
    outside_client()
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .connect_timeout(connect)
        .read_timeout(read)
        .redirect(Policy::none())
        .build()
        .map_err(|error| format!("cannot set up the HTTP client ({error})"))
}

impl Hub {
    /// Hugging Face at `base` (without a trailing `/`), sending `token`
    /// only where S-17.4 allows, with a client of its own.
    pub(crate) fn new(base: &str, token: Option<&str>) -> Result<Self, String> {
        Ok(Self::with_client(client()?, base, token))
    }

    /// The same, through `client` (shared between requests).
    pub(crate) fn with_client(client: Client, base: &str, token: Option<&str>) -> Self {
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

    /// The same, whose refusals of access end with `advice` (S-18.4: the
    /// header's, when the token is the caller's own).
    #[must_use]
    pub(crate) fn advising(mut self, advice: Advice) -> Self {
        self.advice = advice;
        self
    }

    /// The advice ending a refusal of access (S-17.3, S-18.4).
    pub(crate) fn advice(&self) -> Advice {
        self.advice
    }

    /// The same, whose reads go again without a token Hugging Face refuses
    /// as S-17.6 says for `mode`, with a record of their own.
    pub(crate) fn retrying(mut self, mode: Retry) -> Self {
        self.record = Some(Arc::new(self::Record::new(mode)));
        self
    }

    /// What the record of a refused token notes (S-17.6).
    pub(crate) fn noted(&self) -> Noted {
        self.record
            .as_ref()
            .map_or(Noted::Nothing, |record| record.get())
    }

    /// `[hf] base_url`, without a trailing `/`.
    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    /// Whether the token may go to `url` (S-17.4).
    pub(crate) fn may_carry_token(&self, url: &Url) -> bool {
        self.base_url
            .as_ref()
            .is_some_and(|base| same_place(base, url))
    }

    /// `GET url`, from byte `from` on when given, following redirects
    /// itself. The answer, or why there was none (for S-17.3's
    /// `contacting Hugging Face: <reason>`).
    pub(crate) async fn get(&self, url: &str, from: Option<u64>) -> Result<Response, String> {
        self.get_following(url, from, Redirects::Any)
            .await
            .map_err(|error| match error {
                GetError::NoAnswer(reason) | GetError::Refused(reason) => reason,
            })
    }

    /// [`Hub::get`], following only the redirects `rule` allows; a redirect
    /// it refuses is never requested.
    pub(crate) async fn get_following(
        &self,
        url: &str,
        from: Option<u64>,
        rule: Redirects,
    ) -> Result<Response, GetError> {
        match &self.record {
            Some(record) if self.token.is_some() => self::get(self, record, url, from, rule).await,
            _ => self
                .send(url, from, rule, true)
                .await
                .map(|(response, _)| response)
                .map_err(|(error, _)| error),
        }
    }

    /// One read of `url`, with the token where S-17.4 allows it when
    /// `with_token`, else without any: the answer and whether the request
    /// that got it carried the token; or why there was none and its kind
    /// (S-17.6's `timeout`, `connection error` or `request error`).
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

    /// `method url` with only `accept` (else `*/*`), `User-Agent` and the
    /// token where S-17.4 allows it, following redirects itself with the
    /// method kept (the relay, S-17.11). The answer, or why there was none.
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

/// Why a relayed request got no answer: S-17.11's `<kind>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unreached {
    /// No connection could be made.
    ConnectError,
    /// Making the connection took too long.
    ConnectTimeout,
    /// The answer did not come in time.
    ReadTimeout,
    /// More than 20 redirects.
    TooManyRedirects,
    /// An address that cannot be asked.
    InvalidAddress,
    /// Anything else.
    RequestError,
}

impl Unreached {
    /// The kind of `error`.
    pub(crate) fn of(error: &reqwest::Error) -> Self {
        match (error.is_connect(), error.is_timeout()) {
            (true, true) => Self::ConnectTimeout,
            (true, false) => Self::ConnectError,
            (false, true) => Self::ReadTimeout,
            _ if error.is_builder() => Self::InvalidAddress,
            _ => Self::RequestError,
        }
    }

    /// Its words in S-17.11's message.
    pub(crate) fn kind(self) -> &'static str {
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

/// An answer's body, read with a limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Body {
    /// The whole body.
    Whole(Vec<u8>),
    /// Its first bytes: the body is longer than the limit, and the rest was
    /// not read.
    Cut(Vec<u8>),
}

/// `response`'s body, at most `max` bytes of it, so a huge answer never
/// fills the memory; or why it broke off.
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

/// Whether `url` is in `base`'s place (S-17.4, S-16.12): the same scheme,
/// host (letter case aside) and port (the scheme's own when none is
/// written), with a path inside `base`'s path as whole segments.
pub(crate) fn same_place(base: &Url, url: &Url) -> bool {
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

/// Where `response` to a request for `url` redirects to, if it does.
pub(crate) fn redirect(url: &Url, response: &Response) -> Option<Url> {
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
    let location = response.headers().get(LOCATION)?.to_str().ok()?;
    url.join(location).ok()
}

/// `part` percent-encoded as one path part: every byte but ASCII letters,
/// digits, `-`, `.`, `_` and `~` written `%XX` (S-17.3).
pub(crate) fn encode_part(part: &str) -> String {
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

/// `path` (parts separated by `/`) with each part percent-encoded.
pub(crate) fn encode_path(path: &str) -> String {
    path.split('/')
        .map(encode_part)
        .collect::<Vec<_>>()
        .join("/")
}

use std::sync::Mutex;
use std::sync::PoisonError;
/// How later reads go once the record notes "read without the token".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retry {
    /// A load, a version list or a repo question: without the token first,
    /// with it again only after a 401.
    Load,
    /// A download from the download routes: never with the token again.
    Download,
}

/// What the record notes (S-17.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Noted {
    /// Nothing refused yet.
    #[default]
    Nothing,
    /// "read without the token".
    ReadWithout,
    /// "refused, and the read without it failed too".
    FailedToo,
}

/// One load's, download's or version list's record.
#[derive(Debug)]
pub(crate) struct Record {
    mode: Retry,
    noted: Mutex<Noted>,
}

impl Record {
    /// A record that notes nothing yet.
    pub(crate) fn new(mode: Retry) -> Self {
        Self {
            mode,
            noted: Mutex::new(Noted::Nothing),
        }
    }

    /// What it notes.
    pub(crate) fn get(&self) -> Noted {
        *self.noted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes `noted`.
    fn set(&self, noted: Noted) {
        *self.noted.lock().unwrap_or_else(PoisonError::into_inner) = noted;
    }

    /// Notes "read without the token", with S-17.6's warning when `warn`;
    /// a download logs once that it goes on without the token.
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

    /// Notes "failed too": the read without the token ended as `kind`.
    fn failed_too(&self, kind: &str) {
        tracing::info!(
            "Hugging Face refused the credential (401); the anonymous retry failed too: {kind}"
        );
        self.set(Noted::FailedToo);
    }
}

/// Whether `response` is Hugging Face's 404 for a file that is not there.
fn entry_not_found(response: &Response) -> bool {
    response.status() == StatusCode::NOT_FOUND
        && response
            .headers()
            .get("x-error-code")
            .is_some_and(|code| code.as_bytes() == b"EntryNotFound")
}

/// `GET url` through `hub`, which has a token, with `record`'s rule.
pub(crate) async fn get(
    hub: &Hub,
    record: &Record,
    url: &str,
    from: Option<u64>,
    rule: Redirects,
) -> Result<Response, GetError> {
    let send = |with_token: bool| hub.send(url, from, rule, with_token);
    match (record.mode, record.get()) {
        // Once refused, a download never sends the token again (S-18.14).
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
#[path = "hub-refused-refused-logs-tests.rs"]
mod logs_tests;
