# `gateway-library`

Layer 2 local model library for `runvil-gateway`.

Depends only on `gateway-platform` and `gateway-hf` (zero `unsafe` code, zero
`axum`, zero `linkme`, zero `gateway-llama` coupling) and encapsulates:

- Defensive GGUF binary header, vocabulary, and chat-template parsing
- Per-boot HMAC-SHA256 `loc:` location codes and `<path>` redaction
- 6-app local model scanning (Gateway downloads, hand-placed GGUFs, Hugging Face
  caches, LM Studio, Ollama, Hermes, and custom scan folders)
- Ollama blob link materialization (`<runtime>/ollama-links`)
- Exact, location-code, alias, public-name, and forgiving model name resolution
- Handle-verified disk removal and preview
- Developer/runtime cache sizing, entry breakdown, and safe clearing
- Guarded folder browsing and model-folder suggestions
