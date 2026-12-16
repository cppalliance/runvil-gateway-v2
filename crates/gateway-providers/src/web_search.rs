//! Web search request validation, Brave JSON result parsing, HTML/entity text
//! cleaning, tracking-parameter stripping, domain/per-host filtering, and error
//! key redaction.

use crate::error::ProviderError;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fmt::Write as _;
use url::Url;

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

/// The longest `query`, in characters.
const QUERY_LIMIT: usize = 512;

/// The most characters of a refused value a message quotes.
const QUOTED: usize = 64;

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

/// What a copy of the key in a message becomes.
const HIDDEN: &str = "<redacted>";

/// The shortest start of the key hidden when the text ends with it.
const SHORTEST_TAIL: usize = 4;

/// The named references decoded.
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

/// Whether `text` is a freshness S-23.8 and S-23.9 accept, other than `""`:
/// `pd`, `pw`, `pm`, `py` or `YYYY-MM-DDtoYYYY-MM-DD`.
#[must_use]
pub fn is_freshness(text: &str) -> bool {
    matches!(text, "pd" | "pw" | "pm" | "py")
        || text
            .split_once("to")
            .is_some_and(|(from, to)| is_date(from) && is_date(to))
}

fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// One result as the provider gave it, before step 4 cleans it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawSearchHit {
    /// The link.
    pub url: String,
    /// The title, when given.
    pub title: Option<String>,
    /// The description, when given.
    pub description: Option<String>,
    /// The age, when given.
    pub age: Option<String>,
    /// The provider's own site name, when given.
    pub site_name: Option<String>,
    /// The extra snippets that are text, in order.
    pub extra_snippets: Vec<String>,
}

impl RawSearchHit {
    /// A result with only its link.
    #[must_use]
    pub fn at(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            ..Self::default()
        }
    }
}

/// Parses `web.results` from Brave's JSON response `body`.
///
/// # Errors
/// Returns [`ProviderError::InvalidSearchJson`] when `body` is not a JSON
/// object.
pub fn parse_results(body: &[u8]) -> Result<Vec<RawSearchHit>, ProviderError> {
    let Ok(Value::Object(answer)) = serde_json::from_slice::<Value>(body) else {
        return Err(ProviderError::InvalidSearchJson);
    };
    let results = answer
        .get("web")
        .and_then(|web| web.get("results"))
        .and_then(Value::as_array);
    Ok(results
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .filter_map(parse_one_result)
        .collect())
}

fn parse_one_result(result: &Map<String, Value>) -> Option<RawSearchHit> {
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
    Some(RawSearchHit {
        title: text("title"),
        description: text("description"),
        age: text("age"),
        site_name,
        extra_snippets,
        ..RawSearchHit::at(url)
    })
}

/// A request that passed step 1, before defaults are applied.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Asked {
    pub(crate) query: String,
    pub(crate) count: Option<f64>,
    pub(crate) freshness: Option<String>,
    pub(crate) safesearch: Option<String>,
    pub(crate) country: Option<String>,
    pub(crate) search_lang: Option<String>,
    pub(crate) include_domains: Vec<String>,
    pub(crate) exclude_domains: Vec<String>,
}

/// A validated web search request after applying configured defaults (S-23.9
/// steps 1 and 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSearch {
    /// `query`, trimmed.
    pub query: String,
    /// How many results the reply may hold: 1 to `max_count`.
    pub count: u32,
    /// The freshness to ask for, if any.
    pub freshness: Option<String>,
    /// The safe search to ask for, if any.
    pub safesearch: Option<String>,
    /// The country to ask for, if any.
    pub country: Option<String>,
    /// The language to ask for, if any.
    pub search_lang: Option<String>,
    /// Only results from these domains or their subdomains, when not empty.
    pub include_domains: Vec<String>,
    /// No results from these domains or their subdomains.
    pub exclude_domains: Vec<String>,
}

impl PreparedSearch {
    /// Validates `body` (S-23.9 step 1) and applies the configured defaults
    /// (step 2).
    ///
    /// # Errors
    /// Returns a `Search*` [`ProviderError`] variant if `body` fails schema or
    /// field checks.
    pub fn parse(
        body: &Value,
        default_count: u32,
        max_count: u32,
        default_freshness: &str,
        default_safesearch: &str,
    ) -> Result<Self, ProviderError> {
        Asked::checked(body).map(|asked| {
            asked.with_defaults(
                default_count,
                max_count,
                default_freshness,
                default_safesearch,
            )
        })
    }
}

impl Asked {
    pub(crate) fn checked(body: &Value) -> Result<Self, ProviderError> {
        let Some(body) = body.as_object() else {
            return Err(ProviderError::SearchBodyNotObject);
        };
        if let Some(unknown) = body.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(ProviderError::SearchUnknownField {
                quoted: quoted(unknown),
            });
        }
        let query = match given(body, "query") {
            None => return Err(ProviderError::SearchQueryMissing),
            Some(query) => query
                .as_str()
                .ok_or(ProviderError::SearchQueryNotText)?
                .trim(),
        };
        if query.is_empty() {
            return Err(ProviderError::SearchQueryEmpty);
        }
        if query.chars().count() > QUERY_LIMIT {
            return Err(ProviderError::SearchQueryTooLong { limit: QUERY_LIMIT });
        }
        let count = match given(body, "count") {
            None => None,
            Some(count) => Some(count.as_f64().ok_or(ProviderError::SearchCountNotNumber)?),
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

    pub(crate) fn with_defaults(
        self,
        default_count: u32,
        max_count: u32,
        default_freshness: &str,
        default_safesearch: &str,
    ) -> PreparedSearch {
        let most = max_count.max(1);
        let count = match self.count {
            None => default_count.clamp(1, most),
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
            None => default(default_freshness),
        };
        PreparedSearch {
            query: self.query,
            count,
            freshness,
            safesearch: self.safesearch.or_else(|| default(default_safesearch)),
            country: self.country,
            search_lang: self.search_lang,
            include_domains: self.include_domains,
            exclude_domains: self.exclude_domains,
        }
    }
}

fn given<'a>(body: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    body.get(name).filter(|value| !value.is_null())
}

fn text(
    body: &Map<String, Value>,
    name: &'static str,
    ok: impl Fn(&str) -> bool,
    why: &'static str,
) -> Result<Option<String>, ProviderError> {
    let Some(value) = given(body, name) else {
        return Ok(None);
    };
    let value = value
        .as_str()
        .ok_or(ProviderError::SearchFieldNotText { field: name })?;
    if ok(value) {
        Ok(Some(value.to_owned()))
    } else {
        Err(ProviderError::SearchInvalidField {
            field: name,
            quoted: quoted(value),
            why,
        })
    }
}

fn letters(value: &str, length: std::ops::RangeInclusive<usize>) -> bool {
    length.contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn domains(body: &Map<String, Value>, name: &'static str) -> Result<Vec<String>, ProviderError> {
    let Some(list) = given(body, name) else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or(ProviderError::SearchDomainsNotList { field: name })?;
    list.iter()
        .map(|item| match item.as_str() {
            Some(domain) if is_domain(domain) => Ok(domain.to_ascii_lowercase()),
            Some(domain) => Err(quoted(domain)),
            None => Err(shortened(&item.to_string())),
        })
        .collect::<Result<_, _>>()
        .map_err(|shown| ProviderError::SearchInvalidDomain { field: name, shown })
}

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

fn quoted(value: &str) -> String {
    format!("\"{}\"", shortened(value))
}

fn shortened(value: &str) -> String {
    match value.char_indices().nth(QUOTED) {
        Some((at, _)) => format!("{}…", value.get(..at).unwrap_or_default()),
        None => value.to_owned(),
    }
}

/// C-6.1's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "WebSearchReply")]
pub struct SearchReply {
    /// The trimmed query.
    pub query: String,
    /// The cleaned results.
    pub results: Vec<SearchHit>,
}

/// One cleaned result, its fields in C-6.1's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "WebSearchResult")]
pub struct SearchHit {
    /// The title; `""` when none.
    pub title: String,
    /// The link.
    pub url: String,
    /// The description; `""` when none.
    pub description: String,
    /// The age, only when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age: Option<String>,
    /// The site's name, only when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_name: Option<String>,
    /// The extra snippets; empty when none.
    pub extra_snippets: Vec<String>,
}

/// Builds C-6.1's [`SearchReply`] for `search` from the provider's raw `found`
/// hits (S-23.9 step 4).
#[must_use]
pub fn build_reply(
    search: &PreparedSearch,
    strip_tracking: bool,
    max_per_host: u32,
    found: Vec<RawSearchHit>,
) -> SearchReply {
    let limit = usize::try_from(search.count).unwrap_or(usize::MAX);
    let per_host = usize::try_from(max_per_host).unwrap_or(usize::MAX);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let results = found
        .into_iter()
        .filter_map(|found| hit(found, strip_tracking))
        .filter(|(_, host)| wanted(host, search))
        .filter(|(_, host)| {
            let count = seen.entry(host.clone()).or_default();
            *count += 1;
            *count <= per_host
        })
        .map(|(hit, _)| hit)
        .take(limit)
        .collect();
    SearchReply {
        query: search.query.clone(),
        results,
    }
}

fn hit(found: RawSearchHit, strip_tracking: bool) -> Option<(SearchHit, String)> {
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
    let hit = SearchHit {
        title,
        url,
        description,
        age,
        site_name: site_name.or_else(|| given(host.clone())),
        extra_snippets,
    };
    Some((hit, host))
}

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

fn wanted(host: &str, search: &PreparedSearch) -> bool {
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

/// Extracts and redacts the provider's error message from `body` for HTTP
/// status `status_code`, hiding every literal, JSON-escaped, percent-encoded,
/// and truncated-tail occurrence of `key`.
#[must_use]
pub fn redact_error(status_code: u16, body: &[u8], key: &str) -> String {
    let said = provider_message(body).unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    let said = if said.trim().is_empty() {
        format!("the search provider answered {status_code}")
    } else {
        said
    };
    format!("web_search: {}", hidden(said, key))
}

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

fn provider_message(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(body)
        .ok()?
        .get("error")?
        .get("message")?
        .as_str()
        .map(str::to_owned)
}

/// `raw` cleaned (markup stripped, whitespace collapsed, HTML character
/// references decoded) and truncated to `limit` characters (S-23.9 step 4).
pub(crate) fn cleaned(raw: &str, limit: usize) -> String {
    let collapsed = without_markup(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    decoded(&collapsed).chars().take(limit).collect()
}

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
#[path = "web_search-clean-tests.rs"]
mod clean_tests;

#[cfg(test)]
#[path = "web_search-request-tests.rs"]
mod request_tests;

#[cfg(test)]
#[path = "web_search-text-tests.rs"]
mod text_tests;
