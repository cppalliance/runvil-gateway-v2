//! Asking GitHub for llama.cpp's official releases (S-13.3, S-13.4,
//! S-13.8): one release by its tag here, the release list and the latest
//! release in `releases`.
//!
//! The API address is `https://api.github.com`, or `RUNVIL_GITHUB_API_URL`
//! when that is an address on this computer (a stand-in for tests; any
//! other is refused in test builds and not used in others, `trust`).
//! Release files come only over https from GitHub's own hosts, and
//! redirects are followed only there, at most 5. A token in `GH_TOKEN` or
//! `GITHUB_TOKEN` goes as a bearer token only to `api.github.com` itself,
//! over https on port 443, and never with a file download.

use crate::llama::manage::BODY_START;
use crate::llama::manage::Hold;
use crate::llama::manage::rate_limit;
use reqwest::Client;
use reqwest::StatusCode;
use reqwest::Url;
use reqwest::header::ACCEPT;
use reqwest::header::AUTHORIZATION;
use reqwest::header::USER_AGENT;
use serde::Deserialize;
use std::time::Duration;
use std::time::SystemTime;
/// GitHub's API address.
pub(crate) const DEFAULT_API: &str = "https://api.github.com";

/// llama.cpp's official repository (S-13.3).
pub(crate) const REPO: &str = "ggml-org/llama.cpp";

/// What the requests ask for (S-13.8).
const MEDIA_TYPE: &str = "application/vnd.github+json";

/// How long making a connection may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long GitHub may stay silent in the middle of an answer.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// One release, as far as the install reads it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Release {
    /// Its tag, such as `b12503`.
    pub(crate) tag_name: String,
    /// Whether it is a draft (a draft counts as missing, S-13.4).
    #[serde(default)]
    pub(crate) draft: bool,
    /// When it was published, such as `2026-11-01T12:00:00Z` (null for
    /// a draft).
    #[serde(default)]
    pub(crate) published_at: Option<String>,
    /// Its files.
    #[serde(default)]
    pub(crate) assets: Vec<Asset>,
}

/// One release file.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Asset {
    /// Its name.
    pub(crate) name: String,
    /// Its size in bytes.
    #[serde(default)]
    pub(crate) size: u64,
    /// GitHub's checksum, `sha256:<64 hex digits>`, if published.
    #[serde(default)]
    pub(crate) digest: Option<String>,
    /// Where it is downloaded from.
    pub(crate) browser_download_url: String,
}

impl Asset {
    /// The published SHA-256 in lower case, when the digest is
    /// `sha256:<64 hex digits>` (S-13.11).
    pub(crate) fn sha256(&self) -> Option<String> {
        let hex = self.digest.as_deref()?.strip_prefix("sha256:")?;
        (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| hex.to_ascii_lowercase())
    }
}

/// The GitHub API, and the one HTTP client the install uses.
#[derive(Debug, Clone)]
pub(crate) struct GitHub {
    api: String,
    /// Whether the API is a stand-in on this computer (`trust`).
    local_api: bool,
    token: Option<String>,
    client: Client,
    /// The rate-limit hold a refusal starts, for the lookups that keep
    /// one (S-13.9).
    hold: Option<Hold>,
}

impl GitHub {
    /// GitHub at `api` (`None`: [`DEFAULT_API`]), with `token` sent only
    /// where S-13.8 allows.
    pub(crate) fn new(api: Option<&str>, token: Option<&str>) -> Result<Self, String> {
        let api = self::chosen_api(api, cfg!(debug_assertions))?;
        let local_api = api != DEFAULT_API;
        let token = token
            .map(str::trim)
            .filter(|token| !token.is_empty() && token_allowed(&api))
            .map(str::to_owned);
        let client = outside_client()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .redirect(self::redirects(local_api))
            .build()
            .map_err(|error| format!("cannot set up the HTTP client ({error})"))?;
        Ok(Self {
            api,
            local_api,
            token,
            client,
            hold: None,
        })
    }

    /// The same, starting  when GitHub rate limits it (S-13.9).
    pub(crate) fn with_hold(mut self, hold: Hold) -> Self {
        self.hold = Some(hold);
        self
    }

    /// S-13.8's error for the refused `response`, starting the hold when
    /// it is a rate limit (S-13.9).
    pub(crate) async fn refusal(&self, mut response: reqwest::Response) -> String {
        let status = response.status();
        if let Some(hold) = &self.hold
            && matches!(status.as_u16(), 403 | 429)
        {
            let headers = response.headers().clone();
            let mut start = Vec::new();
            while start.len() < BODY_START {
                match response.chunk().await {
                    Ok(Some(chunk)) => start.extend_from_slice(&chunk),
                    _ => break,
                }
            }
            let now = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            if let Some(length) = rate_limit(status.as_u16(), &headers, &start, now) {
                hold.start(length);
            }
        }
        refused(status)
    }

    /// The HTTP client, for the file downloads (which never carry the
    /// token).
    pub(crate) fn client(&self) -> &Client {
        &self.client
    }

    /// Whether a release file may be downloaded from `url`
    /// (`trust::trusted_file_address`).
    pub(crate) fn trusts_file(&self, url: &str) -> bool {
        self::trusted_file_address(url, self.local_api)
    }

    /// The request for the release tagged `tag`.
    pub(crate) fn release_request(&self, tag: &str) -> Result<reqwest::Request, String> {
        self.request(&format!("{}/repos/{REPO}/releases/tags/{tag}", self.api))
    }

    /// A request for `url` on the API: GitHub's JSON, with the token when
    /// one may go there (S-13.8).
    fn request(&self, url: &str) -> Result<reqwest::Request, String> {
        let mut request = self
            .client
            .get(url)
            .header(ACCEPT, MEDIA_TYPE)
            .header(USER_AGENT, user_agent());
        if let Some(token) = &self.token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        request
            .build()
            .map_err(|error| format!("cannot ask GitHub at {url} ({})", chain(&error)))
    }

    /// The release tagged `tag` (S-13.4): a tag with characters other
    /// than ASCII letters, digits, `.`, `_` and `-` is refused without
    /// asking; a draft, a release not tagged `b<number>`, or one without
    /// build files counts as missing.
    pub(crate) async fn release(&self, tag: &str) -> Result<Release, String> {
        if !self::tag_allowed(tag) {
            return Err(no_release(tag));
        }
        let request = self.release_request(tag)?;
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|error| format!("cannot reach GitHub ({})", chain(&error)))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(no_release(tag));
        }
        if !status.is_success() {
            return Err(self.refusal(response).await);
        }
        let unreadable =
            |reason: String| format!("GitHub's answer for release {tag} cannot be read ({reason})");
        let body = response
            .bytes()
            .await
            .map_err(|error| unreadable(chain(&error)))?;
        let release: Release =
            serde_json::from_slice(&body).map_err(|error| unreadable(error.to_string()))?;
        if !self::usable(&release) || release.tag_name != tag {
            return Err(no_release(tag));
        }
        Ok(release)
    }
}

/// The `User-Agent` every request carries (GitHub refuses requests
/// without one).
pub(crate) fn user_agent() -> String {
    format!("runvil-gateway/{}", env!("CARGO_PKG_VERSION"))
}

/// The start of every client for places off this computer (GitHub, Hugging
/// Face). A release build follows the computer's proxy settings, read as
/// reqwest's `system-proxy` reads them (spec R-7): the `HTTPS_PROXY`,
/// `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` variables, else Windows'
/// Internet settings; this computer's own addresses always go direct
/// (`proxy`, OVERNIGHT-DECISIONS.md 163). Test builds (any build with
/// debug assertions, R-41) use no proxy, so a test never reads the
/// computer's proxy settings (spec R-42; OVERNIGHT-DECISIONS.md 143).
pub(crate) fn outside_client() -> reqwest::ClientBuilder {
    let builder = Client::builder();
    if cfg!(debug_assertions) {
        builder.no_proxy()
    } else {
        self::through(builder, self::computer())
    }
}

/// Whether a token may go to `api`: only `api.github.com` over https on
/// port 443 (S-13.8).
pub(crate) fn token_allowed(api: &str) -> bool {
    Url::parse(api).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some("api.github.com")
            && url.port_or_known_default() == Some(443)
            && url.username().is_empty()
            && url.password().is_none()
    })
}

/// S-13.4's error for a missing release.
pub(crate) fn no_release(tag: &str) -> String {
    format!("no published llama.cpp release is tagged {tag}")
}

/// S-13.8's error for a refused request.
pub(crate) fn refused(status: StatusCode) -> String {
    let code = status.as_u16();
    if matches!(code, 403 | 429) {
        format!(
            "GitHub refused the request ({code}); it may be rate limiting. Set GH_TOKEN to a GitHub token and try again"
        )
    } else {
        format!("GitHub answered {status}")
    }
}

/// `error` and each of its causes, joined by `: `.
pub(crate) fn chain(error: &dyn std::error::Error) -> String {
    crate::startup::causes(error)
}

/// Whether `release` has a build file, `llama-<tag>-bin-<system>.zip` or
/// `.tar.gz` (S-13.4: a release without one counts as missing).
pub(crate) fn has_build_files(release: &Release) -> bool {
    let start = format!("llama-{}-bin-", release.tag_name);
    release.assets.iter().any(|asset| {
        asset.name.len() > start.len()
            && asset.name.starts_with(&start)
            && [".zip", ".tar.gz"]
                .iter()
                .any(|suffix| asset.name.strip_suffix(suffix).is_some())
    })
}

use crate::download::hub::on_loopback;
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use hyper_util::client::proxy::matcher::Intercept;
use hyper_util::client::proxy::matcher::Matcher;
use reqwest::ClientBuilder;
use reqwest::Proxy;
use std::sync::Arc;
/// Where the proxy settings send a request for an address: `Some` proxy
/// (with its user and password), or `None` for a direct request.
pub(crate) type Settings = Arc<dyn Fn(&Url) -> Option<Url> + Send + Sync>;

/// `builder` sending each request as `settings` say, except a request for
/// this computer's own addresses, which always goes direct.
pub(crate) fn through(builder: ClientBuilder, settings: Settings) -> ClientBuilder {
    builder.proxy(Proxy::custom(move |url: &Url| {
        if on_loopback(url) {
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
pub(crate) fn computer() -> Settings {
    let matcher = Matcher::from_system();
    Arc::new(move |url: &Url| named(&matcher, url))
}

/// The proxy `matcher` names for `url`, as an address carrying the proxy's
/// user and password, if any.
pub(crate) fn named(matcher: &Matcher, url: &Url) -> Option<Url> {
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

use reqwest::header::LINK;
/// Releases asked for per page.
pub(crate) const PER_PAGE: u32 = 100;

/// Pages read at most.
pub(crate) const MAX_PAGES: u32 = 10;

/// S-13.4's error when no release qualifies.
pub(crate) const NO_PUBLISHED_RELEASE: &str = "llama.cpp has no published release";

impl GitHub {
    /// The request for page `page` of the release list.
    pub(crate) fn list_request(&self, page: u32) -> Result<reqwest::Request, String> {
        self.list_request_of(PER_PAGE, page)
    }

    /// The request for page `page` of the release list, `per_page`
    /// releases a page.
    pub(crate) fn list_request_of(
        &self,
        per_page: u32,
        page: u32,
    ) -> Result<reqwest::Request, String> {
        self.request(&format!(
            "{}/repos/{REPO}/releases?per_page={per_page}&page={page}",
            self.api
        ))
    }

    /// The release asked for by `tag`, or the latest release (S-13.4).
    pub(crate) async fn chosen_release(&self, tag: Option<&str>) -> Result<Release, String> {
        match tag {
            Some(tag) => self.release(tag).await,
            None => self.latest().await,
        }
    }

    /// The latest release (S-13.4).
    pub(crate) async fn latest(&self) -> Result<Release, String> {
        for page in 1..=MAX_PAGES {
            let (releases, more) = self.list_page(page).await?;
            if let Some(newest) = newest(releases) {
                return Ok(newest);
            }
            if !more {
                break;
            }
        }
        Err(NO_PUBLISHED_RELEASE.to_owned())
    }

    /// Page `page` of the release list, and whether GitHub says another
    /// page follows (its `Link` header's `rel="next"`).
    async fn list_page(&self, page: u32) -> Result<(Vec<Release>, bool), String> {
        let request = self.list_request(page)?;
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|error| format!("cannot reach GitHub ({})", chain(&error)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(self.refusal(response).await);
        }
        let more = response
            .headers()
            .get_all(LINK)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|value| value.contains("rel=\"next\""));
        let unreadable =
            |reason: String| format!("GitHub's release list cannot be read ({reason})");
        let body = response
            .bytes()
            .await
            .map_err(|error| unreadable(chain(&error)))?;
        let releases: Vec<Release> =
            serde_json::from_slice(&body).map_err(|error| unreadable(error.to_string()))?;
        Ok((releases, more))
    }
}

/// Whether `tag` may be asked for: only ASCII letters, digits, `.`, `_`
/// and `-` (S-13.4).
pub(crate) fn tag_allowed(tag: &str) -> bool {
    !tag.is_empty()
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Whether `tag` is `b<number>`.
pub(crate) fn is_build_tag(tag: &str) -> bool {
    tag.strip_prefix('b')
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `release` can be installed: tagged `b<number>`, not a draft,
/// with at least one build file (S-13.4).
pub(crate) fn usable(release: &Release) -> bool {
    !release.draft && is_build_tag(&release.tag_name) && has_build_files(release)
}

/// The newest usable release of `releases` by publication date; of two
/// published at the same moment, the one listed first. A date not in
/// GitHub's form counts as older than any.
pub(crate) fn newest(releases: Vec<Release>) -> Option<Release> {
    let mut best: Option<(Option<String>, Release)> = None;
    for release in releases.into_iter().filter(usable) {
        let at = release.published_at.clone().filter(|at| utc_seconds(at));
        if best.as_ref().is_none_or(|(newest, _)| at > *newest) {
            best = Some((at, release));
        }
    }
    best.map(|(_, release)| release)
}

/// Whether `at` is GitHub's `YYYY-MM-DDTHH:MM:SSZ`, which sorts as text in
/// time order.
fn utc_seconds(at: &str) -> bool {
    let bytes = at.as_bytes();
    bytes.len() == 20
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

use reqwest::redirect::Policy;
use std::sync::Once;
/// The most redirects followed for one request.
pub(crate) const REDIRECTS: usize = 5;

/// The hosts GitHub serves release files from.
const FILE_HOSTS: [&str; 3] = [
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// GitHub's API host, which a redirect may also go to (an API answer
/// moved within the API).
const API_HOST: &str = "api.github.com";

/// The warning about an unused `RUNVIL_GITHUB_API_URL` is given once.
static WARNED: Once = Once::new();

/// Whether `url` is on this computer.
fn on_this_computer(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// The GitHub API address to use, given `RUNVIL_GITHUB_API_URL` as
/// `given` (blank counts as not given). An address on this computer is
/// used as it is (a stand-in). Any other address given is refused in test
/// builds (`test_build`, so a test never reaches off this computer, R-42)
/// and, in other builds, not used: GitHub itself is, with one warning.
pub(crate) fn chosen_api(given: Option<&str>, test_build: bool) -> Result<String, String> {
    let given = given
        .map(str::trim)
        .filter(|given| !given.is_empty())
        .map(|given| given.trim_end_matches('/'));
    let Some(given) = given else {
        return Ok(DEFAULT_API.to_owned());
    };
    if Url::parse(given).is_ok_and(|url| on_this_computer(&url)) {
        return Ok(given.to_owned());
    }
    if test_build {
        return Err(format!(
            "RUNVIL_GITHUB_API_URL ({given}) is not used: test builds ask only a GitHub on this computer"
        ));
    }
    WARNED.call_once(|| {
        tracing::warn!(
            "RUNVIL_GITHUB_API_URL ({given}) is not used for llama.cpp: only an address on this computer is; asking GitHub itself"
        );
    });
    Ok(DEFAULT_API.to_owned())
}

/// Whether a release file may be fetched from `url`: https on GitHub's
/// own file hosts at the default port with no user name or password, or,
/// when the API is a stand-in on this computer (`local_api`), an address
/// on this computer.
pub(crate) fn trusted_file_address(url: &str, local_api: bool) -> bool {
    Url::parse(url).is_ok_and(|url| trusted(&url, local_api, &FILE_HOSTS))
}

/// Whether a redirect may be followed to `url`: as
/// [`trusted_file_address`], GitHub's API host included.
pub(crate) fn trusted_redirect(url: &Url, local_api: bool) -> bool {
    trusted(url, local_api, &FILE_HOSTS) || trusted(url, local_api, &[API_HOST])
}

/// `url` is https on one of `hosts` at the default port with no user name
/// or password, or on this computer when `local_api`.
fn trusted(url: &Url, local_api: bool, hosts: &[&str]) -> bool {
    let github = url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().is_some_and(|host| hosts.contains(&host));
    github || (local_api && on_this_computer(url))
}

/// The redirect rule for every GitHub request: at most [`REDIRECTS`],
/// each only to a trusted address ([`trusted_redirect`]).
pub(crate) fn redirects(local_api: bool) -> Policy {
    Policy::custom(move |attempt| {
        // `previous` holds every address asked so far, the first included.
        if attempt.previous().len() > REDIRECTS {
            attempt.error("too many redirects")
        } else if trusted_redirect(attempt.url(), local_api) {
            attempt.follow()
        } else {
            let to = attempt.url().to_string();
            attempt.error(format!(
                "a redirect to {to}, which is not one of GitHub's addresses"
            ))
        }
    })
}

#[cfg(test)]
#[path = "github-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "github-proxy-tests.rs"]
mod proxy_tests;

#[cfg(test)]
#[path = "github-releases-tests.rs"]
mod releases_tests;

#[cfg(test)]
#[path = "github-trust-tests.rs"]
mod trust_tests;
