//! Web search HTTP client, redirect policy, and route handler for
//! `POST /v1/tools/web_search`, delegating request validation, Brave JSON
//! parsing, HTML/entity cleaning, and error key redaction to
//! [`gateway_providers`].

use crate::chat::online::allowed;
use crate::chat::upstream::{own_error, read_bounded};
use crate::http::body::read_json;
use crate::http::error::{ApiError, ErrorType, json};
use crate::settings::WebSearch;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use gateway_platform::causes;
use gateway_platform::{MAX_REDIRECTS, follow_redirect as redirect, same_place};
use gateway_providers::{
    PreparedSearch, RawSearchHit, SearchReply, build_search_reply, parse_brave_results,
    redact_search_error,
};
use reqwest::Url;
use serde_json::Value;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

/// The header that carries the key.
const TOKEN: &str = "x-subscription-token";

/// The most of the provider's error answer that is read, in bytes: plenty
/// for the 4,096 characters kept.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// The most results the provider is ever asked for (Brave refuses a search
/// asking for more than 20).
pub(crate) const PROVIDER_MOST: u32 = 20;

/// How long the whole call may take, so the reply still arrives
/// within the client's 30 seconds.
pub(crate) const SEARCH_LIMIT: Duration = Duration::from_secs(25);

/// How long connecting to the provider may take, inside [`SEARCH_LIMIT`].
pub(crate) const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// The most of the provider's answer that is read, in bytes.
pub(crate) const ANSWER_LIMIT: usize = 8 * 1024 * 1024;

/// The search in effect and the client that asks its provider; one per
/// Gateway, in the chat relay.
#[derive(Debug)]
pub(crate) struct Search {
    /// The client for the provider: the system's proxy settings, no
    /// compression asked for, connecting within 10 seconds,
    /// redirects followed by [`ask`] itself, by online chat's rule.
    client: reqwest::Client,
    /// The search `[tools.web_search]` sets up, with its key in effect;
    /// `None` without the section. Replaced whole at apply.
    in_effect: RwLock<Option<Arc<WebSearch>>>,
}

impl Search {
    /// No search yet.
    pub(crate) fn new() -> Result<Self, String> {
        let client = gateway_platform::outside_client()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(CONNECT_LIMIT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| format!("cannot make an HTTP client ({error})"))?;
        Ok(Self {
            client,
            in_effect: RwLock::new(None),
        })
    }

    /// The search in effect, if any.
    pub(crate) fn get(&self) -> Option<Arc<WebSearch>> {
        self.in_effect
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Uses `search` from the next request on.
    pub(crate) fn set(&self, search: Option<WebSearch>) {
        *self
            .in_effect
            .write()
            .unwrap_or_else(PoisonError::into_inner) = search.map(Arc::new);
    }
}

/// Brave's `count` for a search wanting `count` results (S-23.9 step 3):
/// three times as many, at most `max_count` and [`PROVIDER_MOST`], at
/// least 1.
pub(crate) fn provider_count(count: u32, max_count: u32) -> u32 {
    count
        .saturating_mul(3)
        .min(max_count)
        .clamp(1, PROVIDER_MOST)
}

/// The request asking `settings`' provider for `search` with `key`.
pub(crate) fn request(
    client: &reqwest::Client,
    settings: &WebSearch,
    key: &str,
    search: &PreparedSearch,
) -> Result<reqwest::Request, ApiError> {
    let mut url = Url::parse(&format!("{}/web/search", settings.base_url))
        .map_err(|_| transport("the search provider's address cannot be used"))?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("q", &search.query);
        query.append_pair(
            "count",
            &provider_count(search.count, settings.max_count).to_string(),
        );
        for (name, value) in [
            ("freshness", &search.freshness),
            ("safesearch", &search.safesearch),
            ("country", &search.country),
            ("search_lang", &search.search_lang),
        ] {
            if let Some(value) = value.as_deref().filter(|value| !value.is_empty()) {
                query.append_pair(name, value);
            }
        }
        // Brave sends a result's extra snippets only when asked (decision
        // 531, SPEC-QUESTIONS.md row 55).
        query.append_pair("extra_snippets", "true");
    }
    let mut token = HeaderValue::from_str(key).map_err(|_| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorType::Server,
            crate::http::error::ErrorCode::UpstreamUnavailable,
            "web_search: the API key for the search provider cannot be sent in a header",
        )
    })?;
    token.set_sensitive(true);
    client
        .get(url)
        .header(TOKEN, token)
        .build()
        .map_err(|error| transport(&causes(&error.without_url())))
}

/// The provider's results for `search`, asked once with `key`, given up
/// after `limit` ([`SEARCH_LIMIT`] on the route).
pub(crate) async fn ask(
    client: &reqwest::Client,
    settings: &WebSearch,
    key: &str,
    search: &PreparedSearch,
    limit: Duration,
) -> Result<Vec<RawSearchHit>, ApiError> {
    let request = request(client, settings, key, search)?;
    let asking = async {
        let reply = follow(client, &settings.base_url, request).await?;
        let status = reply.status();
        if !status.is_success() {
            return Err(provider_error(reply, key).await);
        }
        let body = read_bounded(reply, ANSWER_LIMIT + 1)
            .await
            .map_err(broke_off)?;
        if body.len() > ANSWER_LIMIT {
            return Err(protocol("the answer is larger than 8 MiB"));
        }
        parse_brave_results(&body).map_err(|error| {
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                ErrorType::Server,
                crate::http::error::ErrorCode::UpstreamProtocol,
                error.to_string(),
            )
        })
    };
    tokio::time::timeout(limit, asking)
        .await
        .unwrap_or_else(|_| {
            Err(transport(&format!(
                "the search provider did not answer within {} seconds",
                limit.as_secs()
            )))
        })
}

/// Whether a redirect to `next` may carry the key, from a provider at
/// `base`: inside `base`'s place; the 502 when the
/// redirect is not followed at all (an address S-16.24 refuses, or another
/// server on this computer or the home network, decision 439).
pub(crate) fn inside(base: Option<&Url>, next: &Url) -> Result<bool, ApiError> {
    if !allowed(base, next) {
        return Err(transport(
            "the search provider redirected to an address that is not allowed",
        ));
    }
    Ok(base.is_some_and(|base| same_place(base, next)))
}

/// Sends `first`, following redirects by online chat's rule: the answer
/// that is not a redirect. The key `first` carries goes along only while
/// each address is inside `base_url`'s place.
async fn follow(
    client: &reqwest::Client,
    base_url: &str,
    first: reqwest::Request,
) -> Result<reqwest::Response, ApiError> {
    let base = Url::parse(base_url).ok();
    let token = first.headers().get(TOKEN).cloned();
    let mut url = first.url().clone();
    let mut request = first;
    let mut carry = true;
    for _ in 0..=MAX_REDIRECTS {
        let reply = client.execute(request).await.map_err(|error| {
            transport(&format!(
                "could not reach the search provider: {}",
                causes(&error.without_url())
            ))
        })?;
        let status = reply.status();
        let Some(next) = redirect(&url, &reply) else {
            if status.is_redirection() {
                return Err(protocol(&format!(
                    "the search provider answered {}, a redirect with no address to follow",
                    status.as_u16()
                )));
            }
            return Ok(reply);
        };
        // Checked on every hop, also once the key is no longer sent.
        let place = inside(base.as_ref(), &next)?;
        carry = carry && place;
        let mut again = client.get(next.clone());
        if let Some(token) = token.clone().filter(|_| carry) {
            again = again.header(TOKEN, token);
        }
        request = again
            .build()
            .map_err(|error| transport(&causes(&error.without_url())))?;
        url = next;
    }
    Err(transport(&format!("more than {MAX_REDIRECTS} redirects")))
}

/// The provider's own error answer `reply` to a request sent with `key`,
/// or the 502 when its body breaks off.
pub(crate) async fn provider_error(reply: reqwest::Response, key: &str) -> ApiError {
    let status = reply.status();
    match read_bounded(reply, ERROR_BODY_LIMIT).await {
        Ok(body) => own_answer(status, &body, key),
        Err(error) => broke_off(error),
    }
}

/// The provider's own error answer `status` with `body`, sent with `key`.
pub(crate) fn own_answer(status: StatusCode, body: &[u8], key: &str) -> ApiError {
    let redacted = redact_search_error(status.as_u16(), body, key);
    own_error(status, redacted.as_bytes())
}

/// The 502 `upstream_transport` for an answer whose body broke off.
pub(crate) fn broke_off(error: reqwest::Error) -> ApiError {
    transport(&format!(
        "the search provider's answer broke off: {}",
        causes(&error.without_url())
    ))
}

/// The 502 `upstream_transport` saying `detail`.
pub(crate) fn transport(detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamTransport,
        format!("web_search: {detail}"),
    )
}

/// The 502 `upstream_protocol` saying `detail`.
pub(crate) fn protocol(detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamProtocol,
        format!("web_search: {detail}"),
    )
}

/// Answers `POST /v1/tools/web_search`.
pub(crate) async fn search(search: &Search, request: Request) -> Response {
    match answer(search, request).await {
        Ok(reply) => json(
            StatusCode::OK,
            serde_json::to_vec(&reply).unwrap_or_default(),
        ),
        Err(error) => error.into_response(),
    }
}

/// C-6.1's reply, or the refusal.
pub(crate) async fn answer(search: &Search, request: Request) -> Result<SearchReply, ApiError> {
    let Some(settings) = search.get() else {
        return Err(not_set_up());
    };
    let (parts, body) = request.into_parts();
    let bytes = read_json(&parts, body).await?;
    let body: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::malformed("web_search: the body is not valid JSON"))?;
    let prepared = PreparedSearch::parse(
        &body,
        settings.default_count,
        settings.max_count,
        &settings.default_freshness,
        &settings.default_safesearch,
    )
    .map_err(|error| ApiError::malformed(error.to_string()))?;
    let Some(key) = settings.api_key.as_deref() else {
        return Err(no_key());
    };
    let found = ask(&search.client, &settings, key, &prepared, SEARCH_LIMIT).await?;
    Ok(build_search_reply(
        &prepared,
        settings.strip_tracking,
        settings.max_per_host,
        found,
    ))
}

/// The 404 without a `[tools.web_search]` section.
fn not_set_up() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::NotFound,
        "web_search: web search is not set up: add a [tools.web_search] section to gateway.toml",
    )
}

/// The 503 with no key in effect.
fn no_key() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        crate::http::error::ErrorCode::UpstreamUnavailable,
        "web_search: no API key is set for the search provider",
    )
}

#[cfg(test)]
#[path = "web_search-ask-tests.rs"]
pub(super) mod ask_tests;

#[cfg(test)]
#[path = "web_search-ask-ask-failure-tests.rs"]
mod failure_tests;

#[cfg(test)]
#[path = "web_search-failure-tests.rs"]
mod failure_tests_2;

#[cfg(test)]
#[path = "web_search-route-tests.rs"]
mod route_tests;
