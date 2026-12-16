# gateway-providers

Layer 0 provider dialect translation, UTF-8-safe Server-Sent Events framing,
and web-search normalization for `runvil-gateway`, with zero workspace crate
dependencies and a single flat root facade (`ProviderError`):

- Bidirectional OpenAI `<->` Anthropic Messages request, non-streaming reply,
  and streaming chunk translation (`AnthropicStream`, `anthropic_request`).
- Bidirectional OpenAI `<->` Google Gemini request, URL path validation,
  non-streaming reply, and streaming chunk translation (`GeminiStream`,
  `gemini_address`, `gemini_request`).
- Shared streaming translation trait and driver (`Provider`,
  `ProviderStream<P>`, `wants_usage`).
- Bounded, UTF-8-safe SSE event framing (`SseSplitter`, `sse_data`,
  `ends_sse_event`, `sse_lines`, `sse_lines_inclusive`).
- Web-search request validation, Brave JSON parsing, HTML/entity text cleaning,
  tracking-parameter stripping, domain/per-host filtering, and API-key error
  redaction (`PreparedSearch`, `RawSearchHit`, `SearchReply`, `SearchHit`,
  `parse_brave_results`, `build_search_reply`, `redact_search_error`,
  `is_search_freshness`).

Raw SSE framing performs one delimiter transition per byte, including when
long events arrive one byte at a time. It retains a trailing CR until the
next byte decides whether it belongs to CRLF, and preserves upstream event
size limits. Taking pending bytes or rejecting an oversized event resets
framing state before the next stream is accepted.

Fixed-seed properties compare emitted bytes, decoded fields, operation
sequences, and cap recovery with an independent line-token scanner.
A finite-state equivalence check explores every reachable delimiter/model
state pair and all byte transitions; it covers LF, CRLF, lone CR and mixed
blank lines. Allocation, caps, buffering and decoding are outside that
finite-state proof and covered by the separate behavior properties.
