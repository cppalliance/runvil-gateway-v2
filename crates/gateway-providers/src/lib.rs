//! Layer 0 provider dialect translators, bounded UTF-8-safe Server-Sent Events
//! framing, and web-search request/result normalization for `runvil-gateway`.
//!
//! This crate has zero dependencies on other workspace crates, no async runtime
//! or HTTP client dependencies, and exposes a single flat facade over private
//! internal modules.

mod anthropic;
mod error;
mod gemini;
mod sse;
mod translate;
mod web_search;

pub use self::anthropic::{AnthropicStream, request as anthropic_request};
pub use self::error::ProviderError;
pub use self::gemini::{GeminiStream, address as gemini_address, request as gemini_request};
pub use self::sse::{
    SseEvent, SseSplitter, data as sse_data, ends_event as ends_sse_event, lines as sse_lines,
    lines_inclusive as sse_lines_inclusive,
};
pub use self::translate::{Provider, ProviderStream, wants_usage};
pub use self::web_search::{
    PreparedSearch, RawSearchHit, SearchHit, SearchReply, build_reply as build_search_reply,
    is_freshness as is_search_freshness, parse_results as parse_brave_results,
    redact_error as redact_search_error,
};
