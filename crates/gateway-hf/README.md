# gateway-hf

Layer 1 Hugging Face Hub client, resumable file and pinned-link downloader,
quantization/version picker, rate-limited token validator, and HMAC-tagged
streaming relay for `runvil-gateway`.

Depends only on `gateway-platform` in the workspace (zero `axum`, `hyper`,
`linkme`, or `gateway-library` dependencies) and exposes a single flat facade
over private internal modules:

- Token-isolated `Hub` HTTP client guaranteeing bearer tokens are never sent off
  the configured `[hf] base_url` origin/path prefix across redirects, plus
  shared `OwnToken` with redacted `Debug`.
- Paginated repo listing (`list_repo`, `RepoFile`, `Advice`), quantization
  labeling (`file_label`, `preferred_quant`, `looks_like_quant`), and GGUF /
  projector version picking (`HfSource`, `parse_source`, `version_files`,
  `projector`, `grouped_versions`, `build_versions`).
- Resumable SHA-256 file and pinned-link fetching (`Wanted`, `fetch_file`,
  `Pinned`, `ensure_pinned`, `check_pinned_path`) with forward-progress retry
  reset and bounded jitter.
- Download records, cancellation marks, and closure-injected local copy
  counting (`Record`, `RecordFile`, `Copies`, `write_record`, `write_mark`,
  `remove_mark`, `has_mark`).
- Upstream search/model-page/card fetching (`UpstreamAnswer`,
  `fetch_upstream_json`, `fetch_model_card`), repo capability probing
  (`RepoFacts`, `ask_repo_facts`), singleflight/rate-limited token validation
  (`TokenValidator`, `Checked`, `CheckStatus`), and HMAC-tagged streaming relay
  (`Relay`), all returning `HfError`.
