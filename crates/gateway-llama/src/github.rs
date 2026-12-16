//! GitHub Releases client for official `ggml-org/llama.cpp` builds (`S-13.3`,
//! `S-13.4`, `S-13.8`), enforcing host-scoped `GH_TOKEN` / `GITHUB_TOKEN`
//! forwarding, trusted file-host checks, and rate-limit hold recording.

use crate::error::LlamaError;
use crate::hold::{BODY_START, Hold, rate_limit};
use gateway_platform::{
    DEFAULT_GITHUB_API, GitHubAsset as Asset, causes, github_redirect_policy, github_token_allowed,
    is_loopback_url, outside_client, trusted_github_file_url, user_agent,
};
use reqwest::header::{ACCEPT, AUTHORIZATION, LINK, USER_AGENT};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;
use std::fmt;
use std::sync::Once;
use std::time::{Duration, SystemTime};

pub(crate) const DEFAULT_API: &str = DEFAULT_GITHUB_API;

/// Official `llama.cpp` GitHub repository slug.
pub const REPO: &str = "ggml-org/llama.cpp";

const MEDIA_TYPE: &str = "application/vnd.github+json";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const PER_PAGE: u32 = 100;
pub(crate) const MAX_PAGES: u32 = 10;
pub(crate) const NO_PUBLISHED_RELEASE: &str = "llama.cpp has no published release";

static WARNED_LLAMA_API: Once = Once::new();

/// One `llama.cpp` GitHub release.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    /// Release tag, such as `b12503`.
    pub tag_name: String,
    /// Draft flag (drafts count as missing).
    #[serde(default)]
    pub draft: bool,
    /// UTC publication timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
    #[serde(default)]
    pub published_at: Option<String>,
    /// Published archive assets.
    #[serde(default)]
    pub assets: Vec<Asset>,
}

pub(crate) fn chosen_api(given: Option<&str>, test_build: bool) -> Result<String, LlamaError> {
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
        return Err(LlamaError::GitHub {
            message: format!(
                "RUNVIL_GITHUB_API_URL ({given}) is not used: test builds ask only a GitHub on this computer"
            ),
        });
    }
    WARNED_LLAMA_API.call_once(|| {
        tracing::warn!(
            "RUNVIL_GITHUB_API_URL ({given}) is not used for llama.cpp: only an address on this computer is; asking GitHub itself"
        );
    });
    Ok(DEFAULT_API.to_owned())
}

/// GitHub Releases client with private fields and redacted `Debug` output.
#[derive(Clone)]
pub struct GitHub {
    api: String,
    local_api: bool,
    token: Option<String>,
    client: Client,
    hold: Option<Hold>,
}

impl fmt::Debug for GitHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHub")
            .field("api", &self.api)
            .field("local_api", &self.local_api)
            .field("token", &self.token.as_ref().map(|_| "<hidden>"))
            .finish_non_exhaustive()
    }
}

impl GitHub {
    /// Creates a [`GitHub`] client for `api` (`None` -> `https://api.github.com`),
    /// attaching `token` solely when `api` is `https://api.github.com:443`.
    ///
    /// # Errors
    /// Returns [`LlamaError`] if `api` is an disallowed non-loopback test URL or
    /// if building the HTTP client fails.
    pub fn new(api: Option<&str>, token: Option<&str>) -> Result<Self, LlamaError> {
        let api = chosen_api(api, cfg!(any(test, debug_assertions)))?;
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
            .map_err(|error| LlamaError::Setup {
                message: format!("cannot set up the HTTP client ({error})"),
            })?;
        Ok(Self {
            api,
            local_api,
            token,
            client,
            hold: None,
        })
    }

    /// Attaches a shared rate-limit [`Hold`] activated on 403/429 responses.
    #[must_use]
    pub fn with_hold(mut self, hold: Hold) -> Self {
        self.hold = Some(hold);
        self
    }

    /// Underlying HTTP client (without bearer token) for release asset fetches
    /// and release-notes queries.
    #[must_use]
    pub const fn client(&self) -> &Client {
        &self.client
    }

    /// Records any rate-limit hold from a non-2xx `response` and formats the
    /// contract refusal message.
    pub async fn refusal(&self, mut response: reqwest::Response) -> LlamaError {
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
        LlamaError::GitHub {
            message: refused(status),
        }
    }

    pub(crate) fn trusts_file(&self, url: &str) -> bool {
        trusted_github_file_url(url, self.local_api)
    }

    pub(crate) fn release_request(&self, tag: &str) -> Result<reqwest::Request, LlamaError> {
        self.request(&format!("{}/repos/{REPO}/releases/tags/{tag}", self.api))
    }

    fn request(&self, url: &str) -> Result<reqwest::Request, LlamaError> {
        let mut request = self
            .client
            .get(url)
            .header(ACCEPT, MEDIA_TYPE)
            .header(USER_AGENT, user_agent());
        if let Some(token) = &self.token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        request.build().map_err(|error| LlamaError::GitHub {
            message: format!("cannot ask GitHub at {url} ({})", causes(&error)),
        })
    }

    /// Fetches the release tagged `tag`.
    ///
    /// # Errors
    /// Returns [`LlamaError::GitHub`] if missing, draft, untagged, or unreachable.
    pub async fn release(&self, tag: &str) -> Result<Release, LlamaError> {
        if !tag_allowed(tag) {
            return Err(LlamaError::GitHub {
                message: no_release(tag),
            });
        }
        let request = self.release_request(tag)?;
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|error| LlamaError::GitHub {
                message: format!("cannot reach GitHub ({})", causes(&error)),
            })?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(LlamaError::GitHub {
                message: no_release(tag),
            });
        }
        if !status.is_success() {
            return Err(self.refusal(response).await);
        }
        let unreadable = |reason: String| LlamaError::GitHub {
            message: format!("GitHub's answer for release {tag} cannot be read ({reason})"),
        };
        let body = response
            .bytes()
            .await
            .map_err(|error| unreadable(causes(&error)))?;
        let release: Release =
            serde_json::from_slice(&body).map_err(|error| unreadable(error.to_string()))?;
        if !usable(&release) || release.tag_name != tag {
            return Err(LlamaError::GitHub {
                message: no_release(tag),
            });
        }
        Ok(release)
    }

    pub(crate) fn list_request(&self, page: u32) -> Result<reqwest::Request, LlamaError> {
        self.list_request_of(PER_PAGE, page)
    }

    /// Builds a paginated `GET /repos/ggml-org/llama.cpp/releases` request.
    ///
    /// # Errors
    /// Returns [`LlamaError::GitHub`] if constructing the request fails.
    pub fn list_request_of(
        &self,
        per_page: u32,
        page: u32,
    ) -> Result<reqwest::Request, LlamaError> {
        self.request(&format!(
            "{}/repos/{REPO}/releases?per_page={per_page}&page={page}",
            self.api
        ))
    }

    /// Fetches either the specific `tag` release or the latest usable release.
    ///
    /// # Errors
    /// Returns [`LlamaError::GitHub`] on failure.
    pub async fn chosen_release(&self, tag: Option<&str>) -> Result<Release, LlamaError> {
        match tag {
            Some(tag) => self.release(tag).await,
            None => self.latest().await,
        }
    }

    /// Fetches the newest usable published `b<number>` release across up to 10
    /// pages.
    ///
    /// # Errors
    /// Returns [`LlamaError::GitHub`] if unreachable or no published release
    /// qualifies.
    pub async fn latest(&self) -> Result<Release, LlamaError> {
        for page in 1..=MAX_PAGES {
            let (releases, more) = self.list_page(page).await?;
            if let Some(newest) = newest(releases) {
                return Ok(newest);
            }
            if !more {
                break;
            }
        }
        Err(LlamaError::GitHub {
            message: NO_PUBLISHED_RELEASE.to_owned(),
        })
    }

    async fn list_page(&self, page: u32) -> Result<(Vec<Release>, bool), LlamaError> {
        let request = self.list_request(page)?;
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|error| LlamaError::GitHub {
                message: format!("cannot reach GitHub ({})", causes(&error)),
            })?;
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
        let unreadable = |reason: String| LlamaError::GitHub {
            message: format!("GitHub's release list cannot be read ({reason})"),
        };
        let body = response
            .bytes()
            .await
            .map_err(|error| unreadable(causes(&error)))?;
        let releases: Vec<Release> =
            serde_json::from_slice(&body).map_err(|error| unreadable(error.to_string()))?;
        Ok((releases, more))
    }
}

pub(crate) fn no_release(tag: &str) -> String {
    format!("no published llama.cpp release is tagged {tag}")
}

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

/// Whether `tag` contains only ASCII letters, digits, `.`, `_`, and `-`.
#[must_use]
pub fn tag_allowed(tag: &str) -> bool {
    !tag.is_empty()
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Whether `tag` has the shape `b<digits>`.
#[must_use]
pub fn is_build_tag(tag: &str) -> bool {
    tag.strip_prefix('b')
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn usable(release: &Release) -> bool {
    !release.draft && is_build_tag(&release.tag_name) && has_build_files(release)
}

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
