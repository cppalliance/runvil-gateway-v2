//! Hugging Face through the Gateway (S-17): searching its models
//! (`GET /admin/hf/search`, S-17.13), a model's page and its model card
//! (`GET /admin/hf/model/{owner}/{name}` and `.../readme`, S-17.14, the
//! card in `readme`) and a repo's versions with their sizes and what is
//! already on the computer (`GET /admin/hf/model/{owner}/{name}/versions`,
//! S-17.17). Its routes are in [`routes`]. Checking a token (`POST
//! /admin/hf/token/validate`, S-17.9, S-17.10) is in [`validate`], with
//! what it remembers, in memory only. The relay (`GET` and `HEAD
//! /admin/hf/relay/{tag}/{path}`, S-17.11, S-17.12) is in [`relay`].
//!
//! Every request to Hugging Face carries the token of S-17.5 ([`Hf::token`]):
//! the caller's `X-Runvil-HF-Token` header; else, for the sign-in cookie
//! (the owner's page), the Gateway's own token; else none, so a program
//! holding the key never borrows the owner's token (S-3.8). The token goes
//! only to the Hugging Face address (S-17.4, [`crate::download::hub`]) and
//! is never kept or logged (S-3.15). All requests share one HTTP client
//! (15 seconds to connect, 60 seconds for each read, S-17.3). Search and
//! model pages are passed back as Hugging Face sent them ([`upstream`]),
//! within the spec's 30 seconds in all ([`LIMIT`]). Answers are outside
//! input: bodies are read up to size limits far above any real answer, so
//! a huge or broken answer is an error answer, never an exhausted Gateway
//! (OVERNIGHT-DECISIONS.md, entries 31 and 32). Nothing is kept between
//! requests, except the token check's answers and limits (S-17.10).

mod relay;
mod routes;
pub(crate) mod search;
pub(crate) mod token;
mod upstream;
mod validate;

use crate::download::hub;
use crate::download::list::Advice;
use crate::download::list::RepoFile;
use crate::http::error::ApiError;
use crate::http::registry::Credential;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::secret;
use crate::library::shared::Shared;
use axum::http::HeaderMap;
use reqwest::Client;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;
/// How long a search, a model page or a model card may take in all
/// (S-17.13, S-17.14).
pub(crate) const LIMIT: Duration = Duration::from_secs(30);

/// The header a caller sends its own Hugging Face token in (S-17.5).
const TOKEN_HEADER: &str = "x-runvil-hf-token";

/// The token header in the OpenAPI document (E-2.1), for each route that
/// reads it (S-3.8, S-18.13): a secret, so marked `writeOnly`.
pub(crate) const TOKEN_PARAMETER: Parameter = Parameter {
    name: "X-Runvil-HF-Token",
    description: "The caller's own Hugging Face token, for gated or private models; at most 512 characters. Without it, only the Settings page signed in with its cookie uses the Gateway's saved token.",
    required: false,
    schema: secret,
    example: "hf_example",
};

/// The longest token header, in characters, as sent (S-17.5).
const MAX_TOKEN_CHARS: usize = 512;

/// The version list's disk work, by repo and file list.
type DiskWork = Shared<(String, Vec<RepoFile>), self::search::VersionList>;

/// Hugging Face as the routes reach it; one per Gateway.
pub(crate) struct Hf {
    /// `[hf] base_url`.
    base_url: String,
    /// The Gateway's own token, for the sign-in cookie only (S-3.8),
    /// swapped at apply (S-2.25).
    own_token: OwnToken,
    /// The models folder, where the version list looks for copies.
    models_dir: PathBuf,
    /// The Hugging Face cache in use, only read, where the version list
    /// also looks for copies (S-17.18); none when it is refused.
    cache: Option<PathBuf>,
    /// How long a search, a model page or a model card may take in all.
    limit: Duration,
    /// The one HTTP client every request uses.
    client: Client,
    /// The version list's disk work, one at a time per repo and list.
    disk: DiskWork,
    /// The token check's memory and limits (S-17.10).
    checks: self::validate::Checks,
    /// The relay, with this start's tag (S-17.11, S-4.15).
    relay: self::relay::Relay,
}

impl fmt::Debug for Hf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hf")
            .field("base_url", &self.base_url)
            .field("models_dir", &self.models_dir)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Hf {
    /// Hugging Face at `base_url`, with the Gateway's own token (hidden
    /// from the log by start-up and at apply) and the models folder; or why
    /// its HTTP client could not be made.
    pub(crate) fn new(
        base_url: String,
        own_token: OwnToken,
        models_dir: PathBuf,
    ) -> Result<Self, String> {
        let relay = self::relay::Relay::new(&base_url)?;
        Ok(Self {
            relay,
            base_url,
            own_token,
            models_dir,
            cache: None,
            limit: LIMIT,
            client: hub::client()?,
            disk: Shared::new(),
            checks: self::validate::Checks::default(),
        })
    }

    /// The same, with the Hugging Face cache `hf_cache` in use (already
    /// checked readable, S-2.18, S-2.19), where the version list also
    /// counts copies (S-17.18).
    #[must_use]
    pub(crate) fn with_hf_cache(mut self, hf_cache: Option<PathBuf>) -> Self {
        self.cache = hf_cache;
        self
    }

    /// The Gateway's own token, shared with every other holder: setting it
    /// swaps it for all (S-2.25).
    pub(crate) fn own_token(&self) -> OwnToken {
        self.own_token.clone()
    }

    /// `/health`'s `hf_relay` (S-4.15): `None` while the Hugging Face
    /// address in use is exactly Hugging Face's own, else the relay's path
    /// with this start's tag. Downloads from ModelScope are not built
    /// (S-17.1), so the address in use is always `[hf] base_url`.
    pub(crate) fn relay_path(&self) -> Option<String> {
        (self.base_url != crate::settings::DEFAULT_HF_BASE_URL).then(|| self.relay.path())
    }

    /// Hugging Face for a request sending `token`, through the shared
    /// client.
    fn hub(&self, token: Option<&str>) -> hub::Hub {
        hub::Hub::with_client(self.client.clone(), &self.base_url, token)
    }

    /// The token a request with `headers`, let in by `credential`, uses
    /// (S-17.5), or S-17.5's 400 for a bad header.
    pub(crate) fn token(
        &self,
        headers: &HeaderMap,
        credential: Option<&Credential>,
    ) -> Result<Option<String>, ApiError> {
        Ok(Whose::of(headers, credential)?.token(&self.own_token))
    }
}

/// Whose Hugging Face token a request uses (S-3.8, S-17.5, S-18.13). Its
/// `Debug` never shows the caller's token (S-3.15).
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    /// The caller's own, from its `X-Runvil-HF-Token` header.
    Caller(String),
    /// The Gateway's own (the sign-in cookie), read when it is used, so
    /// one applied meanwhile counts (S-2.25).
    Own,
    /// None (the key, or no credential).
    Nobody,
}

impl fmt::Debug for Whose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Caller(_) => "Caller(<hidden>)",
            Self::Own => "Own",
            Self::Nobody => "Nobody",
        })
    }
}

impl Whose {
    /// Whose token a request with `headers`, let in by `credential`, uses:
    /// the caller's non-empty header, else the Gateway's own for the
    /// sign-in cookie, else none; or S-17.5's 400 for a bad header.
    pub(crate) fn of(
        headers: &HeaderMap,
        credential: Option<&Credential>,
    ) -> Result<Self, ApiError> {
        if let Some(token) = caller_token(headers)? {
            return Ok(Self::Caller(token));
        }
        Ok(match credential {
            Some(Credential::Cookie) => Self::Own,
            _ => Self::Nobody,
        })
    }

    /// The token itself now, the Gateway's own read from `own`.
    pub(crate) fn token(&self, own: &OwnToken) -> Option<String> {
        match self {
            Self::Caller(token) => Some(token.clone()),
            Self::Own => own.get(),
            Self::Nobody => None,
        }
    }

    /// The advice ending a download's refusal of access: the header's for
    /// a caller's own token (S-18.4), else S-17.3's.
    pub(crate) fn advice(&self) -> Advice {
        match self {
            Self::Caller(_) => Advice::Header,
            Self::Own | Self::Nobody => Advice::Settings,
        }
    }
}

/// The caller's own token: the `X-Runvil-HF-Token` header with surrounding
/// spaces removed, when it is not empty; S-17.5's 400 when the header is
/// not text or is longer than 512 characters as sent.
fn caller_token(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(value) = headers.get(TOKEN_HEADER) else {
        return Ok(None);
    };
    let text = std::str::from_utf8(value.as_bytes())
        .ok()
        .filter(|text| text.chars().count() <= MAX_TOKEN_CHARS)
        .ok_or_else(|| {
            ApiError::malformed(
                "The X-Runvil-HF-Token header must be text of at most 512 characters.",
            )
        })?;
    let token = text.trim();
    Ok((!token.is_empty()).then(|| token.to_owned()))
}

use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
/// The Gateway's own token, shared by every holder; `None` when there is
/// none.
#[derive(Clone, Default)]
pub(crate) struct OwnToken(Arc<RwLock<Option<String>>>);

impl OwnToken {
    /// A shared token holding `token`.
    pub(crate) fn new(token: Option<String>) -> Self {
        Self(Arc::new(RwLock::new(token)))
    }

    /// The token now.
    pub(crate) fn get(&self) -> Option<String> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Swaps in `token` for every holder.
    pub(crate) fn set(&self, token: Option<String>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = token;
    }
}

impl fmt::Debug for OwnToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OwnToken(..)")
    }
}

use crate::download::hub::Body;
use crate::download::hub::Hub;
use crate::download::hub::Retry;
use crate::download::hub::encode_part;
use crate::download::hub::read_at_most;
use crate::download::list;
use serde_json::Value;
/// How long Hugging Face's model API may take, in all (S-9.18); the file
/// list has the same, so the whole question ends within it.
pub(crate) const MODEL_API_LIMIT: Duration = Duration::from_secs(15);

/// The most bytes of a model page read (decision 511): more reads as
/// `false`.
pub(crate) const MAX_PAGE: usize = 8 * 1024 * 1024;

/// The tags that show an embedding model (S-9.18).
const EMBEDDING_TAGS: [&str; 2] = ["sentence-transformers", "feature-extraction"];

/// The pipeline tags that show an embedding model (S-9.18).
const EMBEDDING_PIPELINES: [&str; 2] = ["sentence-similarity", "feature-extraction"];

/// What Hugging Face says about a repo (S-9.18); `false` where it could
/// not be asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RepoFacts {
    /// The repo has a `.gguf` file.
    pub(crate) gguf: bool,
    /// The repo has a `.gguf` file whose path holds `mmproj`.
    pub(crate) vision: bool,
    /// Its model page shows an embedding model.
    pub(crate) embedding: bool,
}

impl Hf {
    /// What Hugging Face says about `org/repo`, asked with `token` (chosen
    /// by S-17.5's rule).
    pub(crate) async fn ask_about(&self, token: Option<&str>, org: &str, repo: &str) -> RepoFacts {
        ask(self.hub(token), org, repo, MODEL_API_LIMIT).await
    }
}

/// What Hugging Face, through `hub`, says about `org/repo`, each lookup
/// given `limit` in all.
pub(crate) async fn ask(hub: Hub, org: &str, repo: &str, limit: Duration) -> RepoFacts {
    // One record of a refused token for the whole question (S-17.6).
    let hub = hub.retrying(Retry::Load);
    let files = async {
        match tokio::time::timeout(limit, list::list(&hub, org, repo)).await {
            Ok(Ok(files)) => files.into_iter().map(|file| file.path).collect(),
            Ok(Err(error)) => {
                tracing::debug!(
                    "asking about {org}/{repo}: {}",
                    error.text(&format!("{org}/{repo}"), list::Advice::Settings)
                );
                Vec::new()
            }
            Err(_) => {
                tracing::debug!(
                    "asking about {org}/{repo}: the file list took more than {} seconds",
                    limit.as_secs()
                );
                Vec::new()
            }
        }
    };
    let embedding = async {
        tokio::time::timeout(limit, embedding(&hub, org, repo))
            .await
            .unwrap_or(false)
    };
    let (paths, embedding): (Vec<String>, bool) = tokio::join!(files, embedding);
    let ggufs: Vec<String> = paths
        .iter()
        .map(|path| path.to_ascii_lowercase())
        .filter(|path| {
            std::path::Path::new(path)
                .extension()
                .is_some_and(|extension| extension == "gguf")
        })
        .collect();
    RepoFacts {
        gguf: !ggufs.is_empty(),
        vision: ggufs.iter().any(|path| path.contains("mmproj")),
        embedding,
    }
}

/// Whether the model page of `org/repo` shows an embedding model; `false`
/// when it cannot be read.
async fn embedding(hub: &Hub, org: &str, repo: &str) -> bool {
    let url = format!(
        "{}/api/models/{}/{}",
        hub.base(),
        encode_part(org),
        encode_part(repo)
    );
    let Ok(response) = hub.get(&url, None).await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(Body::Whole(body)) = read_at_most(response, MAX_PAGE).await else {
        return false;
    };
    let Ok(page) = serde_json::from_slice::<Value>(&body) else {
        return false;
    };
    let tagged = page["tags"].as_array().is_some_and(|tags| {
        tags.iter()
            .filter_map(Value::as_str)
            .any(|tag| EMBEDDING_TAGS.contains(&tag))
    });
    let pipeline = page["pipeline_tag"]
        .as_str()
        .is_some_and(|tag| EMBEDDING_PIPELINES.contains(&tag));
    tagged || pipeline
}

use self::upstream::Purpose;
use self::upstream::broke_off;
use self::upstream::protect;
use self::upstream::refusal;
use self::upstream::within;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
/// The longest card passed on, in bytes; a longer one is cut there
/// (S-17.14).
pub(crate) const MAX_CARD: usize = 1_048_576;

/// The card's media type (S-17.14).
const MARKDOWN: &str = "text/markdown; charset=utf-8";

/// The header Hugging Face names a refusal's kind in.
const ERROR_CODE: &str = "x-error-code";

/// The model card at `url` within `limit`, cut at `max` bytes; or the
/// answer for no card, or the error answer.
pub(crate) async fn card(hub: &Hub, url: &str, limit: Duration, max: usize) -> Response {
    within(limit, Purpose::Card, fetch(hub, url, max)).await
}

/// The call itself.
async fn fetch(hub: &Hub, url: &str, max: usize) -> Result<Response, ApiError> {
    let response = self::upstream::ask(hub, url).await?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND && no_such_file(response.headers().get(ERROR_CODE)) {
        return Ok(answer(StatusCode::NOT_FOUND, Vec::new(), None));
    }
    if !status.is_success() {
        return Err(refusal(response).await);
    }
    let body = match read_at_most(response, max).await {
        Ok(hub::Body::Whole(body) | hub::Body::Cut(body)) => body,
        Err(reason) => return Err(broke_off(&reason)),
    };
    Ok(answer(StatusCode::OK, body, Some(MARKDOWN)))
}

/// Whether Hugging Face's `code` says the repo has no such file
/// (`EntryNotFound`), which for the card means the repo has none; a
/// missing repo or revision is a refusal like any other.
fn no_such_file(code: Option<&HeaderValue>) -> bool {
    code.is_some_and(|code| code.as_bytes() == b"EntryNotFound")
}

/// The Gateway's own answer: `status`, `body`, its `content_type` when
/// there is one, and the browser protections.
fn answer(status: StatusCode, body: Vec<u8>, content_type: Option<&'static str>) -> Response {
    let mut answer = Response::new(axum::body::Body::from(body));
    *answer.status_mut() = status;
    if let Some(content_type) = content_type {
        answer
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    }
    protect(&mut answer);
    answer
}

#[cfg(test)]
#[path = "hf-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "hf-own_token-tests.rs"]
mod own_token_tests;

#[cfg(test)]
#[path = "hf-question-tests.rs"]
mod question_tests;

#[cfg(test)]
#[path = "hf-readme-tests.rs"]
mod readme_tests;
