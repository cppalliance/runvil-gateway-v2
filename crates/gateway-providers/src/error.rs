//! Typed error surface for `gateway-providers`.

/// Errors returned by provider translation, SSE framing, and web-search
/// validation/parsing primitives.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProviderError {
    /// An SSE event buffered more bytes than the configured frame limit without
    /// reaching a blank-line boundary.
    #[error("event stream frame exceeded the {limit}-byte limit")]
    EventTooLarge {
        /// Maximum bytes permitted in a single buffered SSE event.
        limit: usize,
    },
    /// A Gemini upstream model name contains traversal segments or resolves
    /// outside `<base_url>/models/`.
    #[error("its upstream name leads outside the endpoint's address")]
    GeminiPathOutsideEndpoint,
    /// The search provider's HTTP body is not a JSON object.
    #[error("web_search: the answer is not the provider's JSON")]
    InvalidSearchJson,
    /// `POST /v1/tools/web_search` request body is not a JSON object.
    #[error("web_search: the body must be a JSON object")]
    SearchBodyNotObject,
    /// `POST /v1/tools/web_search` request body contains an unknown field.
    #[error("web_search: unknown field {quoted}")]
    SearchUnknownField {
        /// Quoted, truncated field name.
        quoted: String,
    },
    /// `query` is missing or `null`.
    #[error("web_search: query is required")]
    SearchQueryMissing,
    /// `query` is not a JSON string.
    #[error("web_search: query must be text")]
    SearchQueryNotText,
    /// `query` is empty after trimming whitespace.
    #[error("web_search: query is empty")]
    SearchQueryEmpty,
    /// `query` exceeds the character limit after trimming.
    #[error("web_search: query is longer than {limit} characters")]
    SearchQueryTooLong {
        /// Maximum character length.
        limit: usize,
    },
    /// `count` is not a JSON number.
    #[error("web_search: count must be a number")]
    SearchCountNotNumber,
    /// A string option (`freshness`, `safesearch`, `country`, `search_lang`) is
    /// not a JSON string.
    #[error("web_search: {field} must be text")]
    SearchFieldNotText {
        /// Field name.
        field: &'static str,
    },
    /// A string option failed format validation.
    #[error("web_search: {field} {quoted} {why}")]
    SearchInvalidField {
        /// Field name.
        field: &'static str,
        /// Quoted, truncated value.
        quoted: String,
        /// Plain-language reason.
        why: &'static str,
    },
    /// `include_domains` or `exclude_domains` is not a JSON array.
    #[error("web_search: {field} must be a list of domain names")]
    SearchDomainsNotList {
        /// Field name.
        field: &'static str,
    },
    /// An entry in `include_domains` or `exclude_domains` is not a bare domain.
    #[error("web_search: {field} item {shown} is not a bare domain name")]
    SearchInvalidDomain {
        /// Field name.
        field: &'static str,
        /// Quoted or shortened item representation.
        shown: String,
    },
}
