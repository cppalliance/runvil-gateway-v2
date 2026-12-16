# Rules for contributors

Binding engineering, architecture, verification, and safety rules for `gateway-v2`.
Clean-room rules are in [clean-room.md](clean-room.md); detailed web/spec/hook
process rules are in [process.md](process.md); historical sprint plans live in
[archive/](archive/). Report briefly and in plain language.

## Workspace Architecture (Strict Acyclic DAG)

Enforced by `cargo xtask tidy` (`crates/xtask/src/dag.rs`):

- **Layer 0** (zero workspace deps):
  - `gateway-platform`: OS/job-object/ACL/path-safety/atomic-write/network/GPU/log primitives.
  - `gateway-providers`: pure Anthropic/Gemini JSON & SSE translators and web-search cleaner.
- **Layer 1** (depends only on `gateway-platform`):
  - `gateway-secrets`: AES-256-GCM secret store, owner-only key ACLs, bearer/cookie/HMAC auth.
  - `gateway-speech`: whisper FFI, Silero VAD, audio DSP, rolling takes, Realtime session engine.
  - `gateway-hf`: Hugging Face Hub client, GGUF quant picker, resumable SHA-256 downloader.
  - `gateway-llama`: `llama-server` supervision, Vulkan-to-CPU fallback, CLI/help builder, `minijinja` template validator, release installer.
- **Layer 2** (depends only on `gateway-platform` and `gateway-hf`):
  - `gateway-library`: defensive GGUF parser, HMAC path redactor, 6-app model scanner, safe remover, cache manager, folder browser.
- **Binary shell**: `gateway` (`runvil-gateway`) owns `linkme` HTTP routes, `HttpPolicy`, `AppState`, settings/TOML staging, tunnel, and startup/tray wiring.
- **Black-box verification**: `gateway-conformance`, `gateway-fakes`, and `xtask` never depend on `gateway`.

## Module & API Surface Invariants

- Every library crate keeps internal modules private (`mod ...;`) and exposes a narrow flat `pub use` facade in `src/lib.rs` (checked by `xtask`).
- Stateful service handles keep all fields private; secret-bearing types redact secrets in `fmt::Debug` and never log raw keys or tokens.
- Library crates use cohesive `thiserror` error enums and never depend on `axum`, `linkme`, or `AppState`.
- Keep `unsafe` quarantined to the explicit file allowlist in `crates/xtask/src/checks.rs`, every block preceded by `// SAFETY:`.
- No `unwrap`, `expect`, `panic!`, `todo!`, or `exit` outside tests and `main`. Silence lints only with `#[expect(..., reason = "...")]`, never `#[allow(...)]`.
- Persist state and marker files only through `gateway_platform` atomic-write helpers, never bare `fs::write`.
- Comments explain non-obvious constraints, ordering invariants, or workarounds (citing upstream URLs); avoid restating names or adding historical sprint breadcrumbs.

## Canonical Verification Commands

Run sequentially from the repository root:

```sh
cargo nextest run --locked --workspace --all-features
CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets --all-features
cargo fmt --all --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo deny check
cargo xtask tidy
```

When HTTP routes, schemas, or `web/` change, also run:

```sh
cargo xtask docs
(cd web && npm run typecheck)
(cd web && npm run test:unit)
cargo xtask web-check
```

## Test, Browser, and Machine Safety

- **Never touch real user state**: never read, modify, or delete the real `~/.runvil`, real Hugging Face cache, Workshop install, other apps' folders, or the real Windows registry. Debug/test builds enforce the `R-41` temporary-folder safeguard on startup; never bypass or weaken it.
- **Process safety**: never kill processes by name; stop only child processes you started, by handle or PID.
- **Suite concurrency**: never run the fast `cargo nextest run` suite and `--profile real` at the same time.
- **Browser lockout guard**: never run `npm test` or any `npx playwright ...` command (`open`, `codegen`, `cr`, `screenshot`, `install`, etc.) unless the owner explicitly runs `node test.ts --owner-approved` (see [process.md](process.md) and [KNOWN-PROBLEMS.md](KNOWN-PROBLEMS.md)).
- **Terminology**: capitalize `Engine`, `Harness`, `Host`, `Pack`, `Plugin`, `Static Set`, and `Dynamic Set` only in their exact Runvil architectural meanings; use "machine" or the HTTP `Host` header for other senses.
