# gateway-secrets

Layer 1 encrypted secret storage, browser session authentication, named API key
management, and server identity proof for `runvil-gateway`, depending only on
`gateway-platform` in the workspace and exposing a single flat root facade
(`SecretsError`):

- AES-256-GCM encrypted `gateway.secrets.toml` + owner-only `secret.key`
  storage (`SecretStore`, `Saved`, `Secret`, `Status`, `RawSecret`, `OWN_KEY`,
  `HF_TOKEN`, `hf_token`, `secret_hint`).
- Per-boot HMAC-SHA256 browser session cookies with constant-time verification
  and `Sec-Fetch-Site` classification (`Session`, `FetchSite`, `COOKIE_NAME`,
  `classify_fetch_site`, `settings_url`, `query_value`, `form_decode`).
- SHA-256 hashed named API keys with scope enforcement and debounced background
  `last_used_at` persistence (`NamedKeys`, `KeyId`, `Scope`, `KeyScope`,
  `Named`, `Row`, `NewKey`, `Created`, `Revoked`).
- HMAC-SHA256 challenge-response server identity proof (`parse_challenge`,
  `prove_identity`).
