# Rules for `gateway-secrets`

- `secret.key` is created exclusively through `gateway_platform::create_owner_only` (owner-only DACL on Windows, `0o600` on Unix) and never world- or group-readable.
- Derived AES-256-GCM keys and nonces never reuse key material across records; `secrets.enc` writes go through `gateway_platform::atomic_replace_private`.
- Bearer keys, session cookies, and identity challenges are compared in constant time (`subtle::ConstantTimeEq`).
- `Secret`, `RawSecret`, `Saved`, `NewKey`, `NamedKeys`, `Session`, and `SecretStore` redact secret material in `fmt::Debug`; never log raw secret values.
