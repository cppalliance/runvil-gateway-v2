//! Web search, `POST /v1/tools/web_search` (feature 31; C-6.1, C-6.2,
//! S-23.9), under `chat` beside the online relay whose limits and error
//! rules it shares (decision 487).
//!
//! The route (`route`, `routes`, milestone 16.27): 404 `not_found`
//! without a `[tools.web_search]` section (C-6.2); the request's checks and
//! its defaults (S-23.9 steps 1 and 2, [`request`], milestone 16.25),
//! 400 `malformed_request`; 503 `upstream_unavailable` with no key in
//! effect; the provider asked once within 25 seconds (step 3, [`ask`]);
//! Brave's answer read field by field ([`answer`]) and its results
//! cleaned (step 4, `clean` and `text`) into C-6.1's reply
//! (milestone 16.26). The provider's failures, its own error message
//! (S-4.18) and redirects (`failure`, `ask`, milestone 16.28); a caller
//! going away drops the route's future, and with it the call to the
//! provider. The search in effect ([`Search`]) is set at start-up and
//! replaced at each apply, from `crate::settings::web_search`.
//!
//! Not built yet: reading each result's title, description, age, extra
//! snippets and site name from Brave's answer (their names wait for the
//! owner's question 2).

use crate::settings::WebSearch;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
/// The search in effect and the client that asks its provider; one per
/// Gateway, in the chat relay.
#[derive(Debug)]
pub(crate) struct Search {
    /// The client for the provider: the system's proxy settings, no
    /// compression asked for, connecting within 10 seconds (decision 489),
    /// redirects followed by [`ask`] itself, by online chat's rule.
    client: reqwest::Client,
    /// The search `[tools.web_search]` sets up, with its key in effect;
    /// `None` without the section. Replaced whole at apply (S-2.9).
    in_effect: RwLock<Option<Arc<WebSearch>>>,
}

impl Search {
    /// No search yet.
    pub(crate) fn new() -> Result<Self, String> {
        let client = crate::llama::github::outside_client()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(self::CONNECT_LIMIT)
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

use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use axum::http::StatusCode;
use serde_json::Map;
use serde_json::Value;
/// One result as the provider gave it, before step 4 cleans it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// The link.
    pub(crate) url: String,
    /// The title, when given.
    pub(crate) title: Option<String>,
    /// The description, when given.
    pub(crate) description: Option<String>,
    /// The age, when given.
    pub(crate) age: Option<String>,
    /// The provider's own site name, when given.
    pub(crate) site_name: Option<String>,
    /// The extra snippets that are text, in order.
    pub(crate) extra_snippets: Vec<String>,
}

impl Found {
    /// A result with only its link.
    pub(crate) fn at(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            ..Self::default()
        }
    }
}

/// The results of the provider's answer `body`, or the 502
/// `upstream_protocol` when it is not a JSON object.
pub(crate) fn read(body: &[u8]) -> Result<Vec<Found>, ApiError> {
    let Ok(Value::Object(answer)) = serde_json::from_slice::<Value>(body) else {
        return Err(not_json());
    };
    let results = answer
        .get("web")
        .and_then(|web| web.get("results"))
        .and_then(Value::as_array);
    Ok(results
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(result)
        .collect())
}

/// One result of `web.results`, unless it has no `url` text: its `title`,
/// `description`, `extra_snippets` (the text items), `age` and Brave's own
/// site name `profile.name`. A field that is not text reads as none; with
/// no site name, step 4 gives the link's host (decision 495).
fn result(result: &Map<String, Value>) -> Option<Found> {
    let url = result.get("url")?.as_str()?;
    let text = |name: &str| result.get(name).and_then(Value::as_str).map(str::to_owned);
    let site_name = result
        .get("profile")
        .and_then(|profile| profile.get("name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let extra_snippets = result
        .get("extra_snippets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    Some(Found {
        title: text("title"),
        description: text("description"),
        age: text("age"),
        site_name,
        extra_snippets,
        ..Found::at(url)
    })
}

/// The 502 `upstream_protocol` for an answer that is not Brave's JSON.
fn not_json() -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_protocol",
        "web_search: the answer is not the provider's JSON",
    )
}

use crate::chat::online::allowed;
use crate::chat::upstream::read_bounded;
use crate::download::hub::MAX_REDIRECTS;
use crate::download::hub::redirect;
use crate::download::hub::same_place;
use crate::startup::causes;
use axum::http::HeaderValue;
use reqwest::Url;
use std::time::Duration;
/// The header that carries the key.
const TOKEN: &str = "x-subscription-token";

/// WAITS FOR THE OWNER'S QUESTION 1 (PLAN-31.md): the most results the
/// provider is ever asked for. Brave refuses a search asking for more than
/// 20, so for now (the recommended answer) the provider is never asked for
/// more than 20, whatever `max_count` says. Change this one value if the
/// owner answers otherwise.
pub(crate) const PROVIDER_MOST: u32 = 20;

/// How long the whole call may take (S-23.9), so the reply still arrives
/// within the client's 30 seconds (C-6.1).
pub(crate) const SEARCH_LIMIT: Duration = Duration::from_secs(25);

/// How long connecting to the provider may take, inside
/// [`SEARCH_LIMIT`] (decision 489).
pub(crate) const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// The most of the provider's answer that is read, in bytes (decision 490).
pub(crate) const ANSWER_LIMIT: usize = 8 * 1024 * 1024;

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
    search: &Prepared,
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
            "upstream_unavailable",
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
    search: &Prepared,
    limit: Duration,
) -> Result<Vec<Found>, ApiError> {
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
        self::read(&body)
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
/// `base`: inside `base`'s place (S-16.12, decision 489); the 502 when the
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

use schemars::JsonSchema;
use serde::Serialize;
use std::collections::HashMap;
/// The longest `title`, in characters.
const TITLE: usize = 512;
/// The longest `description`, in characters.
const DESCRIPTION: usize = 4096;
/// The most `extra_snippets` kept.
const SNIPPETS: usize = 8;
/// The longest extra snippet, in characters.
const SNIPPET: usize = 1024;
/// The longest `age`, in characters.
const AGE: usize = 64;
/// The longest link, in characters.
const LINK: usize = 2048;
/// The tracking parameters removed by name; any starting `utm_` too.
const TRACKING: [&str; 4] = ["fbclid", "gclid", "mc_cid", "mc_eid"];

/// C-6.1's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "WebSearchReply")]
pub(crate) struct Reply {
    /// The trimmed query.
    pub(crate) query: String,
    /// The cleaned results.
    pub(crate) results: Vec<Hit>,
}

/// One cleaned result, its fields in C-6.1's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "WebSearchResult")]
pub(crate) struct Hit {
    /// The title; `""` when none.
    pub(crate) title: String,
    /// The link.
    pub(crate) url: String,
    /// The description; `""` when none.
    pub(crate) description: String,
    /// The age, only when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) age: Option<String>,
    /// The site's name, only when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) site_name: Option<String>,
    /// The extra snippets; empty when none.
    pub(crate) extra_snippets: Vec<String>,
}

/// The reply for `search` from the provider's results `found`.
pub(crate) fn reply(search: &Prepared, settings: &WebSearch, found: Vec<Found>) -> Reply {
    let limit = usize::try_from(search.count).unwrap_or(usize::MAX);
    let per_host = usize::try_from(settings.max_per_host).unwrap_or(usize::MAX);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let results = found
        .into_iter()
        .filter_map(|found| hit(found, settings.strip_tracking))
        .filter(|(_, host)| wanted(host, search))
        .filter(|(_, host)| {
            let count = seen.entry(host.clone()).or_default();
            *count += 1;
            *count <= per_host
        })
        .map(|(hit, _)| hit)
        .take(limit)
        .collect();
    Reply {
        query: search.query.clone(),
        results,
    }
}

/// `found` cleaned, with its link's host in lower case; `None` when its
/// link is not kept.
fn hit(found: Found, strip_tracking: bool) -> Option<(Hit, String)> {
    let text = |value: Option<String>, limit: usize| cleaned(&value.unwrap_or_default(), limit);
    let given = |value: String| (!value.is_empty()).then_some(value);
    let title = text(found.title, TITLE);
    let description = text(found.description, DESCRIPTION);
    let extra_snippets = found
        .extra_snippets
        .iter()
        .take(SNIPPETS)
        .map(|snippet| cleaned(snippet, SNIPPET))
        .collect();
    let age = given(text(found.age, AGE));
    let site_name = given(text(found.site_name, usize::MAX));
    let url = match found.url.trim() {
        link if strip_tracking => untracked(link),
        link => link.to_owned(),
    };
    let parsed = Url::parse(&url).ok()?;
    // `example.com.` is `example.com`.
    let host = parsed.host_str()?;
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if !matches!(parsed.scheme(), "http" | "https") || url.chars().count() > LINK {
        return None;
    }
    let hit = Hit {
        title,
        url,
        description,
        age,
        site_name: site_name.or_else(|| given(host.clone())),
        extra_snippets,
    };
    Some((hit, host))
}

/// `link` without its tracking parameters; the `?` goes too when none is
/// left.
fn untracked(link: &str) -> String {
    let (before, fragment) = match link.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (link, None),
    };
    let mut out = match before.split_once('?') {
        None => before.to_owned(),
        Some((path, query)) => {
            let kept: Vec<&str> = query
                .split('&')
                .filter(|pair| {
                    let name = pair.split_once('=').map_or(*pair, |(name, _)| name);
                    !(TRACKING.contains(&name) || name.starts_with("utm_"))
                })
                .collect();
            if kept.is_empty() {
                path.to_owned()
            } else {
                format!("{path}?{}", kept.join("&"))
            }
        }
    };
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

/// Whether `host` passes `search`'s domain lists; an empty host is
/// within no domain.
fn wanted(host: &str, search: &Prepared) -> bool {
    let within = |domain: &String| {
        !host.is_empty()
            && (host == domain
                || host
                    .strip_suffix(domain.as_str())
                    .is_some_and(|start| start.ends_with('.')))
    };
    (search.include_domains.is_empty() || search.include_domains.iter().any(within))
        && !search.exclude_domains.iter().any(within)
}

use crate::chat::upstream::own_error;
use std::fmt::Write as _;
/// The most of the provider's error answer that is read, in bytes: plenty
/// for the 4,096 characters kept.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// What a copy of the key in a message becomes (S-3.15).
const HIDDEN: &str = "<redacted>";

/// The shortest start of the key hidden when the text ends with it.
const SHORTEST_TAIL: usize = 4;

/// The provider's own error answer `reply` to a request sent with `key`
/// (S-4.18), or the 502 when its body breaks off.
pub(crate) async fn provider_error(reply: reqwest::Response, key: &str) -> ApiError {
    let status = reply.status();
    match read_bounded(reply, ERROR_BODY_LIMIT).await {
        Ok(body) => own_answer(status, &body, key),
        Err(error) => broke_off(error),
    }
}

/// The provider's own error answer `status` with `body`, sent with `key`.
pub(crate) fn own_answer(status: StatusCode, body: &[u8], key: &str) -> ApiError {
    let said = provider_message(body).unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    let said = if said.trim().is_empty() {
        format!("the search provider answered {}", status.as_u16())
    } else {
        said
    };
    let said = hidden(said, key);
    // Not JSON, so `own_error` takes it as text: line breaks become spaces
    // and it is cut at 4,096 characters, the type and code by status.
    own_error(status, format!("web_search: {said}").as_bytes())
}

/// `text` with every copy of `key` hidden: as written, JSON-escaped (a
/// JSON body without `error.message` is passed on as text) and
/// percent-encoded with upper- or lowercase hex; then, when `text` ends
/// with the start of one of those (at least [`SHORTEST_TAIL`] characters,
/// where the body read was cut), that start too. A copy changed otherwise
/// (base64, another letter case) is not recognized.
fn hidden(text: String, key: &str) -> String {
    if key.is_empty() {
        return text;
    }
    let forms = forms(key);
    let mut text = text;
    for form in &forms {
        text = text.replace(form.as_str(), HIDDEN);
    }
    // The longest start of any form that the text ends with.
    let tail = forms
        .iter()
        .filter_map(|form| {
            (SHORTEST_TAIL..form.len())
                .rev()
                .filter(|end| form.is_char_boundary(*end))
                .find(|end| text.ends_with(&form[..*end]))
        })
        .max();
    if let Some(tail) = tail {
        text.truncate(text.len() - tail);
        text.push_str(HIDDEN);
    }
    text
}

/// The ways `key` may be written in an answer: as it is, JSON-escaped, and
/// percent-encoded with upper- and lowercase hex.
fn forms(key: &str) -> Vec<String> {
    let escaped = serde_json::to_string(key).unwrap_or_default();
    let escaped = escaped
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(key)
        .to_owned();
    let encoded = |lower: bool| {
        key.bytes().fold(String::new(), |mut text, byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                text.push(char::from(byte));
            } else if lower {
                let _ = write!(text, "%{byte:02x}");
            } else {
                let _ = write!(text, "%{byte:02X}");
            }
            text
        })
    };
    let mut forms = vec![key.to_owned()];
    for form in [escaped, encoded(false), encoded(true)] {
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    forms
}

/// The provider's own message in its error `body`: `error.message` when the
/// body is JSON with one, as S-4.18 names it. A Brave-only field beyond the
/// spec would be read here (the owner's question 2 in PLAN-31.md); none is.
fn provider_message(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(body)
        .ok()?
        .get("error")?
        .get("message")?
        .as_str()
        .map(str::to_owned)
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
        "upstream_transport",
        format!("web_search: {detail}"),
    )
}

/// The 502 `upstream_protocol` saying `detail`.
pub(crate) fn protocol(detail: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_protocol",
        format!("web_search: {detail}"),
    )
}

use crate::settings::is_freshness;
/// The fields C-6.1 lists.
const FIELDS: [&str; 8] = [
    "query",
    "count",
    "freshness",
    "country",
    "search_lang",
    "safesearch",
    "include_domains",
    "exclude_domains",
];

/// The longest `query`, in characters (S-23.9).
const QUERY_LIMIT: usize = 512;

/// The most characters of a refused value a message quotes.
const QUOTED: usize = 64;

/// A request that passed step 1.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Asked {
    /// `query`, trimmed.
    pub(crate) query: String,
    /// `count` as sent, when sent.
    pub(crate) count: Option<f64>,
    /// `freshness`, when sent; `""` means none.
    pub(crate) freshness: Option<String>,
    /// `safesearch`, when sent.
    pub(crate) safesearch: Option<String>,
    /// `country`, when sent.
    pub(crate) country: Option<String>,
    /// `search_lang`, when sent.
    pub(crate) search_lang: Option<String>,
    /// `include_domains`, in lower case.
    pub(crate) include_domains: Vec<String>,
    /// `exclude_domains`, in lower case.
    pub(crate) exclude_domains: Vec<String>,
}

/// A search after step 2: what to ask the provider for and keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prepared {
    /// `query`, trimmed.
    pub(crate) query: String,
    /// How many results the reply may hold: 1 to `max_count`.
    pub(crate) count: u32,
    /// The freshness to ask for, if any.
    pub(crate) freshness: Option<String>,
    /// The safe search to ask for, if any.
    pub(crate) safesearch: Option<String>,
    /// The country to ask for, if any.
    pub(crate) country: Option<String>,
    /// The language to ask for, if any.
    pub(crate) search_lang: Option<String>,
    /// Only results from these domains or their subdomains, when not empty.
    pub(crate) include_domains: Vec<String>,
    /// No results from these domains or their subdomains.
    pub(crate) exclude_domains: Vec<String>,
}

impl Asked {
    /// Step 1: `body` checked, or the refusal's message.
    pub(crate) fn checked(body: &Value) -> Result<Self, String> {
        let Some(body) = body.as_object() else {
            return Err("web_search: the body must be a JSON object".to_owned());
        };
        if let Some(unknown) = body.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!("web_search: unknown field {}", quoted(unknown)));
        }
        let query = match given(body, "query") {
            None => return Err("web_search: query is required".to_owned()),
            Some(query) => query
                .as_str()
                .ok_or("web_search: query must be text")?
                .trim(),
        };
        if query.is_empty() {
            return Err("web_search: query is empty".to_owned());
        }
        if query.chars().count() > QUERY_LIMIT {
            return Err(format!(
                "web_search: query is longer than {QUERY_LIMIT} characters"
            ));
        }
        let count = match given(body, "count") {
            None => None,
            Some(count) => Some(count.as_f64().ok_or("web_search: count must be a number")?),
        };
        let freshness = text(
            body,
            "freshness",
            |value| value.is_empty() || is_freshness(value),
            "is not one of pd, pw, pm, py or a date range",
        )?;
        let safesearch = text(
            body,
            "safesearch",
            |value| matches!(value, "off" | "moderate" | "strict"),
            "is not off, moderate or strict",
        )?;
        let country = text(
            body,
            "country",
            |value| letters(value, 2..=2),
            "is not two letters",
        )?;
        let search_lang = text(
            body,
            "search_lang",
            |value| letters(value, 2..=3),
            "is not two or three letters",
        )?;
        Ok(Self {
            query: query.to_owned(),
            count,
            freshness,
            safesearch,
            country,
            search_lang,
            include_domains: domains(body, "include_domains")?,
            exclude_domains: domains(body, "exclude_domains")?,
        })
    }

    /// Step 2: the search with `search`'s defaults.
    pub(crate) fn with_defaults(self, search: &WebSearch) -> Prepared {
        let most = search.max_count.max(1);
        let count = match self.count {
            None => search.default_count.clamp(1, most),
            // `as` saturates, and NaN gives 0: the whole part, held.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a float to u32 cast saturates, which is the holding wanted"
            )]
            Some(count) => (count.trunc() as u32).clamp(1, most),
        };
        let default = |configured: &str| (!configured.is_empty()).then(|| configured.to_owned());
        let freshness = match self.freshness {
            Some(given) => (!given.is_empty()).then_some(given),
            None => default(&search.default_freshness),
        };
        Prepared {
            query: self.query,
            count,
            freshness,
            safesearch: self
                .safesearch
                .or_else(|| default(&search.default_safesearch)),
            country: self.country,
            search_lang: self.search_lang,
            include_domains: self.include_domains,
            exclude_domains: self.exclude_domains,
        }
    }
}

/// The field `name` of `body`, unless left out or `null`.
fn given<'a>(body: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    body.get(name).filter(|value| !value.is_null())
}

/// The text field `name` of `body` when given, once `ok` accepts it; else
/// the refusal, the value quoted before `why`.
fn text(
    body: &Map<String, Value>,
    name: &str,
    ok: impl Fn(&str) -> bool,
    why: &str,
) -> Result<Option<String>, String> {
    let Some(value) = given(body, name) else {
        return Ok(None);
    };
    let value = value
        .as_str()
        .ok_or_else(|| format!("web_search: {name} must be text"))?;
    if ok(value) {
        Ok(Some(value.to_owned()))
    } else {
        Err(format!("web_search: {name} {} {why}", quoted(value)))
    }
}

/// Whether `value` is ASCII letters only, as many as `length` allows.
fn letters(value: &str, length: std::ops::RangeInclusive<usize>) -> bool {
    length.contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphabetic())
}

/// The domain list `name` of `body`, in lower case; empty when left out.
fn domains(body: &Map<String, Value>, name: &str) -> Result<Vec<String>, String> {
    let Some(list) = given(body, name) else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| format!("web_search: {name} must be a list of domain names"))?;
    list.iter()
        .map(|item| match item.as_str() {
            Some(domain) if is_domain(domain) => Ok(domain.to_ascii_lowercase()),
            Some(domain) => Err(quoted(domain)),
            None => Err(shortened(&item.to_string())),
        })
        .collect::<Result<_, _>>()
        .map_err(|shown| format!("web_search: {name} item {shown} is not a bare domain name"))
}

/// Whether `value` is a bare domain name (decision 491): at most 253
/// characters, at least two labels separated by `.`, each 1 to 63 ASCII
/// letters, digits and hyphens, not starting or ending with a hyphen; so
/// no scheme, port, path, spaces or trailing dot.
fn is_domain(value: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    value.len() <= 253 && value.split('.').count() >= 2 && value.split('.').all(label)
}

/// `value` in double quotes, cut to [`QUOTED`] characters.
fn quoted(value: &str) -> String {
    format!("\"{}\"", shortened(value))
}

/// `value` cut to [`QUOTED`] characters, with `…` when cut.
fn shortened(value: &str) -> String {
    match value.char_indices().nth(QUOTED) {
        Some((at, _)) => format!("{}…", value.get(..at).unwrap_or_default()),
        None => value.to_owned(),
    }
}

use crate::http::body::read_json;
use crate::http::error::json;
use axum::extract::Request;
use axum::response::Response;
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
pub(crate) async fn answer(search: &Search, request: Request) -> Result<Reply, ApiError> {
    let Some(settings) = search.get() else {
        return Err(not_set_up());
    };
    let (parts, body) = request.into_parts();
    let bytes = read_json(&parts, body).await?;
    let body: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::malformed("web_search: the body is not valid JSON"))?;
    let prepared = Asked::checked(&body)
        .map_err(ApiError::malformed)?
        .with_defaults(&settings);
    let Some(key) = settings.api_key.as_deref() else {
        return Err(no_key());
    };
    let found = ask(&search.client, &settings, key, &prepared, SEARCH_LIMIT).await?;
    Ok(reply(&prepared, &settings, found))
}

/// The 404 without a `[tools.web_search]` section (C-6.2, C-11.2).
fn not_set_up() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        ErrorType::InvalidRequest,
        "not_found",
        "web_search: web search is not set up: add a [tools.web_search] section to gateway.toml",
    )
}

/// The 503 with no key in effect (S-23.9).
fn no_key() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "upstream_unavailable",
        "web_search: no API key is set for the search provider",
    )
}

/// The named references decoded (decision 494).
const NAMED: [(&str, char); 13] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("lsquo", '\u{2018}'),
    ("rsquo", '\u{2019}'),
    ("ldquo", '\u{201c}'),
    ("rdquo", '\u{201d}'),
    ("ndash", '\u{2013}'),
    ("mdash", '\u{2014}'),
    ("hellip", '\u{2026}'),
];

/// The longest reference's text between `&` and `;` looked at.
const LONGEST: usize = 10;

/// `raw` cleaned and cut to `limit` characters.
pub(crate) fn cleaned(raw: &str, limit: usize) -> String {
    let collapsed = without_markup(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    decoded(&collapsed).chars().take(limit).collect()
}

/// `raw` with its markup removed.
fn without_markup(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let opens_tag = from
            .chars()
            .nth(1)
            .is_some_and(|next| next.is_ascii_alphabetic() || matches!(next, '/' | '!' | '?'));
        if !opens_tag {
            out.push('<');
            rest = from.get(1..).unwrap_or_default();
            continue;
        }
        // No `>` left means no later `<` can close either: the rest stays
        // as written, in one pass.
        let Some(end) = from.find('>') else {
            rest = from;
            break;
        };
        rest = from.get(end + 1..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

/// `text` with its character references decoded.
fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let after = from.get(1..).unwrap_or_default();
        let meant = after
            .char_indices()
            .take(LONGEST + 1)
            .find(|&(_, c)| c == ';')
            .and_then(|(end, _)| Some((reference(after.get(..end)?)?, end)));
        if let Some((c, end)) = meant {
            out.push(c);
            rest = after.get(end + 1..).unwrap_or_default();
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The character the reference `name` (between `&` and `;`) stands for.
fn reference(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        // `from_str_radix` and `parse` accept a leading `+`; a reference
        // does not.
        if number.contains('+') {
            return None;
        }
        // A control character (tab and newline too: decoding comes after
        // the spaces are collapsed) is left as written.
        return char::from_u32(value).filter(|c| !c.is_control());
    }
    NAMED
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, c)| c)
}

#[cfg(test)]
#[path = "web_search-answer-tests.rs"]
mod answer_tests;

#[cfg(test)]
#[path = "web_search-ask-tests.rs"]
pub(super) mod ask_tests;

#[cfg(test)]
#[path = "web_search-ask-ask-failure-tests.rs"]
mod failure_tests;

#[cfg(test)]
#[path = "web_search-clean-tests.rs"]
mod clean_tests;

#[cfg(test)]
#[path = "web_search-failure-tests.rs"]
mod failure_tests_2;

#[cfg(test)]
#[path = "web_search-request-tests.rs"]
mod request_tests;

#[cfg(test)]
#[path = "web_search-route-tests.rs"]
mod route_tests;

#[cfg(test)]
#[path = "web_search-text-tests.rs"]
mod text_tests;
