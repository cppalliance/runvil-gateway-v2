//! Asking GitHub for llama.cpp's official releases (S-13.3, S-13.4,
//! S-13.8): one release by its tag here, the release list and the latest
//! release in `releases`.
//!
//! The API address is `https://api.github.com`, or `RUNVIL_GITHUB_API_URL`
//! when that is an address on this computer (a stand-in for tests; any
//! other is refused in test builds and not used in others).
//! Release files come only over https from GitHub's own hosts, and
//! redirects are followed only there, at most 5. A token in `GH_TOKEN` or
//! `GITHUB_TOKEN` goes as a bearer token only to `api.github.com` itself,
//! over https on port 443, and never with a file download.

use crate::llama::manage::{BODY_START, Hold, rate_limit};
use gateway_platform::GitHubAsset as Asset;
use gateway_platform::{
    DEFAULT_GITHUB_API, causes, github_redirect_policy, github_token_allowed, is_loopback_url,
    outside_client, trusted_github_file_url, user_agent,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, LINK, USER_AGENT};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use std::sync::Once;
use std::time::{Duration, SystemTime};

/// GitHub's API address.
pub(crate) const DEFAULT_API: &str = DEFAULT_GITHUB_API;

/// llama.cpp's official repository (S-13.3).
pub(crate) const REPO: &str = "ggml-org/llama.cpp";

/// What the requests ask for (S-13.8).
const MEDIA_TYPE: &str = "application/vnd.github+json";

/// How long making a connection may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long GitHub may stay silent in the middle of an answer.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

static WARNED_LLAMA_API: Once = Once::new();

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

/// Resolves `RUNVIL_GITHUB_API_URL` (`given`) for `llama.cpp` release queries:
/// unset/blank uses [`DEFAULT_API`]; loopback overrides are accepted;
/// non-loopback overrides fail in `test_build` and fall back to [`DEFAULT_API`]
/// (logging once) in release builds.
pub(crate) fn chosen_api(given: Option<&str>, test_build: bool) -> Result<String, String> {
    let given = given
        .map(str::trim)
        .filter(|given| !given.is_empty())
        .map(|given| given.trim_end_matches('/'));
    let Some(given) = given else {
        return Ok(DEFAULT_API.to_owned());
    };
    if Url::parse(given).is_ok_and(|url| is_loopback_url(&url)) {
        return Ok(given.to_owned());
    }
    if test_build {
        return Err(format!(
            "RUNVIL_GITHUB_API_URL ({given}) is not used: test builds ask only a GitHub on this computer"
        ));
    }
    WARNED_LLAMA_API.call_once(|| {
        tracing::warn!(
            "RUNVIL_GITHUB_API_URL ({given}) is not used for llama.cpp: only an address on this computer is; asking GitHub itself"
        );
    });
    Ok(DEFAULT_API.to_owned())
}

/// The GitHub API, and the one HTTP client the install uses.
#[derive(Debug, Clone)]
pub(crate) struct GitHub {
    api: String,
    /// Whether the API is a stand-in on this computer.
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
        let api = chosen_api(api, cfg!(debug_assertions))?;
        let local_api = api != DEFAULT_API;
        let token = token
            .map(str::trim)
            .filter(|token| !token.is_empty() && github_token_allowed(&api))
            .map(str::to_owned);
        let client = outside_client()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .redirect(github_redirect_policy(local_api))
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

    /// The same, starting `hold` when GitHub rate limits it (S-13.9).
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

    /// Whether a release file may be downloaded from `url`.
    pub(crate) fn trusts_file(&self, url: &str) -> bool {
        trusted_github_file_url(url, self.local_api)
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
            .map_err(|error| format!("cannot ask GitHub at {url} ({})", causes(&error)))
    }

    /// The release tagged `tag` (S-13.4): a tag with characters other
    /// than ASCII letters, digits, `.`, `_` and `-` is refused without
    /// asking; a draft, a release not tagged `b<number>`, or one without
    /// build files counts as missing.
    pub(crate) async fn release(&self, tag: &str) -> Result<Release, String> {
        if !tag_allowed(tag) {
            return Err(no_release(tag));
        }
        let request = self.release_request(tag)?;
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|error| format!("cannot reach GitHub ({})", causes(&error)))?;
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
            .map_err(|error| unreadable(causes(&error)))?;
        let release: Release =
            serde_json::from_slice(&body).map_err(|error| unreadable(error.to_string()))?;
        if !usable(&release) || release.tag_name != tag {
            return Err(no_release(tag));
        }
        Ok(release)
    }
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
            .map_err(|error| format!("cannot reach GitHub ({})", causes(&error)))?;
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
            .map_err(|error| unreadable(causes(&error)))?;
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

#[cfg(test)]
#[path = "github-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "github-releases-tests.rs"]
mod releases_tests;
