# Plan: Runvil Gateway v2, stage 1 (the MVP)

Approved by the owner on 2026-11-17. Written from the spec at `cprevatte/gateway-spec` commit `a550b65`; the ID check follows `0df2f7e` since 2026-11-18 (it adds R-91 and D-99, TypeScript for the front end, which stage 5 follows). Rules for every session are in [CLAUDE.md](CLAUDE.md). A fresh session starts sprint 0 from this file.

## Summary

The MVP proves the new Gateway works with the owner's Runvil Workshop:

- **(a)** Workshop starts the new Gateway and connects to it without errors.
- **(b)** The Gateway downloads a small public model from Hugging Face (under 3 GB).
- **(c)** The owner can chat with that model in Workshop.

It is built in four sprints:

| Sprint | Name | What it delivers |
|---|---|---|
| 0 | Setup | Repo rules, local checks, the outside-only test frame, and the three fakes the MVP needs |
| 1 | Workshop connects | Goal (a) |
| 2 | Download and load | Goal (b), plus installing llama.cpp from its official releases |
| 3 | Chat | Goal (c), checked with Runvil's real chat client |

Each sprint ends with a short list of things the owner tries in Workshop. There is no GitHub Actions for the MVP: every check runs on the laptop before every push.

**The owner's decisions for the MVP (2026-11-17):**

1. **Separate files.** The MVP keeps its settings, llama.cpp and models in `%USERPROFILE%\.runvil\gateway-v2`, so the old Gateway's files are never touched. Only `run\gateway.json`, the two lock files in `run\` and `logs\gateway.log` are shared, because Workshop relies on them. Moving to the contract's locations (C-12.1, C-12.4) and reading old settings files (C-12.3) is stage 2.
2. **Models.**
   - The owner's Workshop test uses `Qwen/Qwen3-4B-GGUF`, file `Qwen3-4B-Q4_K_M.gguf` (2.50 GB, Apache-2.0, sha256 published).
   - Automated real-model tests use `ggml-org/Qwen3-1.7B-GGUF`, file `Qwen3-1.7B-Q4_K_M.gguf` (1.28 GB, Apache-2.0, sha256 published).
3. **One pinned llama.cpp build, for the MVP only.** Sprint 2 picks one official `b<number>` build, tests it on the Arc 140V, and records its tag, asset (`llama-b<number>-bin-win-vulkan-x64.zip`) and published digest in this file. Following the newest build (S-13.4) is stage 3 (spec R-92, D-110): feature 9.
4. **Version `0.4.0-dev`.** Workshop warns below 0.3.1 (C-13.3).

**The owner's answers to the planning questions:**
- **ID check:** uses a "not yet built" list that may only shrink and must be empty before the final release.
- **Harness client pin:** Workshop's pin, `runvil-harness` commit `1664eaf363569d629d8ec65f3e0381bded3449bd`.
- **Tray, Launch at Login, installer speech setting:** internal tests plus a check by hand.
- **Hugging Face 5xx errors:** follow S-17.13 as written; marked open (the owner is taking it to the spec side).
- **Commits:** commit and push to `cprevatte/gateway-v2` after each milestone, nowhere else. No pull requests, issues or comments anywhere.

**The owner's answers for sprint 1 (2026-11-17):**
- **Runtime folder.** The MVP creates no `<home>\.runvil\runtime` folder and no `run\gateway.children.json` (S-1.14, S-1.15 stay on `not-yet-built.txt`). If an MVP feature needs one before stage 2, it goes under `.runvil\gateway-v2` (`runtime\`, `run\gateway.children.json`, and model-server `llama-*.log` files in `gateway-v2\logs`).
- **Start order.** `--version` answers before any file is touched; then the run folder and `gateway.instance.lock`; only the lock holder rotates `gateway.log`. A launch that loses the lock appends to the log without rotating (C-3.3 over S-1.1's step order). **Out of date (spec D-105, 2026-11-21):** S-1.1 now takes the lock before the log is touched; a launch that loses it leaves the running Gateway's log alone and writes early failures to standard error only. To change in sprint 9 (SPEC-UPDATE-2026-11-21.md, section 1).
- **Pulled in:** S-4.17 (404 `route_not_found`, 405 `method_not_allowed`) and S-21.11, S-21.12, S-21.13, S-21.26 (log masking). The Gateway's own key is also masked by its exact value.
- **`/health` body:** `{"status":"ok"}` only. S-4.15's other fields stay on `not-yet-built.txt`. Checked on 2026-11-18 in every public `runvil*` repo the rules allow (Workshop at `623eb7a`, the Harness client at the pinned `1664eaf`): no component reads the Gateway's `/health` body. Workshop checks only for status 200 and drains the body (`gateway-discovery/CONTRACT.md`, `gateway/src/client.rs`). The `{"status":"serving"}` in Workshop's code is the answer of Workshop's own server, not something it expects from the Gateway.
- **S-4.16 (2026-11-18):** kept in the MVP; S-4.17 needs its path list.
- **Quoted secrets in the log (2026-11-18):** read word for word, S-21.11 hides a value "up to the next … quote", so `password="hunter2"` would reach the log. The owner's answer: hide it. A value that starts with a quote is hidden up to its closing quote; with no closing quote, to the end of the line (the safer reading). This applies to the key-name rule (S-21.11). The owner extended it the same day to four more cases, all to be hidden: a quoted value after an option (`--password "hunter 2"`) or after `Bearer` (`Bearer "abc def"`); quotes written with a backslash (`password=\"hunter2\"`, a JSON line inside another); a space beside `=` or `:` (`password= "x"`, `password ="x"`); and mismatched quote kinds (`{"token":'x'}`). Its follow-up answers: spaces beside `=` or `:` are allowed only before a quoted value, so engine lines such as `BOS token = 151643` stay readable; an unclosed quote in the `"name": "value"` form (S-21.12) is hidden to the end of the line too; and a quoted name followed by `=` (`"password"="hunter2"`) is hidden.
- **Partly built IDs (2026-11-18):** an ID that is only partly built stays on `not-yet-built.txt`, marked "partly built" with what is missing, and the ID check enforces it. It comes off only when it is fully built.

**The owner's answers for sprint 2 (2026-11-19):**
- The 503 `model_provisioning` and `model_loading` answers move to milestone 3.1, with the chat route.
- **No processor setting.** No settings key is invented for running on the processor instead of Vulkan. The command-line version (S-13) is added only if Vulkan misbehaves, and the owner is told if it is.
- **Options that depend on the build** (S-11.8 `--flash-attn on`; S-11.11 `--metrics`, `--no-context-shift`, `--slot-save-path`; read from the build's help, S-11.13) are added in sprint 3 (milestone 3.2), before the owner's chat test. The MVP's `runtime` folder is `.runvil\gateway-v2\runtime` (sprint 1's answer), so saved conversations go to `gateway-v2\runtime\llama-slots`.
- **Starting offline** from files already downloaded (S-18.7) waits for a later stage; it stays on `not-yet-built.txt` and LATER.md.
- Hugging Face file names with `:` stay refused; the `gateway.toml` wording stays; the model is still not downloaded when llama.cpp cannot be installed; the low-level Windows code (job object) is approved; the stage numbering in this file is fine.
- The owner skipped sprint 2's Workshop test and tries sprints 2 and 3 together at the end of sprint 3.

**The owner's answers for sprint 3 (2026-11-19):**
- **The Harness client's "unmaintained" notice.** The pinned Harness client brings in `unsafe-libyaml` (through runvil-markdown and serde_yaml_ng), which `cargo deny` flags as no longer maintained (RUSTSEC-2024-0449; no known security hole). The owner allowed it: `deny.toml` ignores that one notice, with the reason (tests only, from the pinned client). Licenses and every other notice are still checked.
- **End of sprint 3 (accepting the conductor's recommendations):** the brief "Downloading … 0%" shown while a restart re-reads the model's file list stays for now (showing "Checking" or nothing is on LATER.md); an error that reaches an early stream keeps the type the Gateway would otherwise have sent (S-4.18's rule, over S-8.2's for a body that is not JSON); sending `tools` through the real Harness client in tests (which would need `runvil-model-client`) is not added. The 20 suspended test model servers and 28 temporary folders left by sprint 2's tests (before milestone 2.3's fix) were stopped by process number and deleted on the owner's OK.
- **Rust version for the Harness client's own tests.** Its checkout asks for Rust 1.99; `cargo xtask harness-tests` builds it with this repo's pinned toolchain instead (the owner's choice), with its tests unchanged.

**The conductor's choices for sprint 1** (internal details the spec leaves open):
- A launch that loses the instance lock waits until the winner's `gateway.json` is live (its `pid` is not ours and `/health` answers 200), checking every 25 ms for up to 30 s, then exits 0; on time-out it logs why and exits non-zero. While waiting it also retries the lock: if the holder was a Gateway that is still dying (C-3.8), Windows may release its lock a little late, and the waiting launch then takes the lock and serves. Workshop's launcher fails if the launched process exits before a live `gateway.json` exists. It never takes `gateway.json.lock`.
- The profile is always `default`, with no state file (C-12.2 and C-7.3 are stage 2).
- `POST /shutdown` answers 202 with an empty body.
- `settings.toml` uses the spec's own key names for the configuration file (SPEC section 2), so the stage-2 move changes nothing.

**Language.** Rust (owner's decision D-31). Nothing in the wire contract forces Rust, and the outside-only tests could check a later version in another language unchanged.

**MVP 1 result (the owner, 2026-11-19): passed** in Workshop, including chat, thinking and the Read tool. Details are under sprint 3 in "For the reviewer".

**Now: MVP 2 (stage 2, the Local page).** Its approved plan is [PLAN-MVP2.md](PLAN-MVP2.md); the next session starts its sprint 4 there.

## Trying the Gateway with Workshop

The `cleanroom` Windows account is the test account. As of 2026-11-17, Workshop is not installed in it, and there is no `.runvil` folder. The owner makes every change to the Workshop install by hand. Automated tests never touch it.

### One-time setup (the owner)

1. Download `Runvil_0.3.0_x64-setup.exe` (21 MB) from https://github.com/cppalliance/runvil/releases/tag/nightly. Runvil's README links to a `workshop-latest` download, but that link answers "not found"; the "nightly" pre-release is the only Windows installer published.
2. Run it. If Windows SmartScreen stops it, choose **More info**, then **Run anyway**.
3. Keep the suggested folder, `%LOCALAPPDATA%\Runvil`.
4. On the components page, tick **Workshop** and **Gateway**, and untick **Speech to Text**. That avoids a 0.6 GB download the MVP doesn't use.
5. Open Workshop once and see it working with its own Gateway. This is the baseline for comparison.
6. If Workshop offers an update while testing, choose not now. An update would put the old Gateway back.
7. Right-click the Runvil Gateway tray icon and make sure **Launch at Login** is unticked.

### Each time the owner tries the new Gateway

1. In Workshop, choose **Quit everything**. In Task Manager, check that no `runvil-gateway.exe` is left running.
2. In File Explorer, paste `%LOCALAPPDATA%\Runvil` into the address bar.
3. The first time only, rename `runvil-gateway.exe` to `runvil-gateway.exe.original`.
4. Copy in the new one from `C:\Users\cleanroom\Documents\gateway-v2\target\release\runvil-gateway.exe`, replacing the copy from the previous sprint if there is one.
5. Start Workshop. It starts the new Gateway by itself.

### Switching back

1. **Quit everything** in Workshop. If Workshop is already closed, end `runvil-gateway.exe` in Task Manager.
2. In `%LOCALAPPDATA%\Runvil`, delete `runvil-gateway.exe` and rename `runvil-gateway.exe.original` back to `runvil-gateway.exe`.
3. Start Workshop.
4. Optional: delete `%USERPROFILE%\.runvil\gateway-v2` to get back about 3 GB.

### Limits to expect during the MVP

- The new Gateway has no tray icon yet. Stop it with **Quit everything** in Workshop, or with Task Manager.
- Workshop's Gateway Settings panel and dictation don't work yet.
- The profile menu shows only "default".

## Time

| Sprint | Sessions | Claude's hours |
|---|---|---|
| 0 | 3–5 | 4–10 |
| 1 | 2–4 | 3–8 |
| 2 | 3–5 | 4–10 |
| 3 | 3–5 | 4–12 |
| **Total** | **11–19** | **~15–40** |

The 50%-context stop rule means more, shorter sessions, and the Claude plan's usage limits may space them out.

The owner's time: about 1 hour of one-time setup, 30–60 minutes of Workshop testing per sprint, and 10–15 minutes per milestone summary. That is about 6–10 hours over 2–4 weeks.

**What could stretch it:**
- Surprises in Workshop's strict connection check.
- Windows file locks and antivirus scans.
- Vulkan problems on the Arc graphics.
- llama.cpp's changing release format.
- Slow builds on 16 GB.
- Compiling the Harness client, which pulls in much of Runvil.
- Tests that fail only sometimes.
- Spec gaps that need the owner's answer.
- Fixes after reviews.

## Order after the MVP

The owner's new order (decided 2026-11-18). Where DECISIONS.md and this plan disagree on this order, this plan wins. **Since 2026-11-21** the work follows ROADMAP-ORDER.md (the owner's order). The spec's R-92 now puts every COMPATIBILITY item (including release packaging, C-13, and the page's contract parts, C-8) in stage 3 and lets the roadmap order only within a stage; the owner is asking the spec side to relax R-92 and to keep Windows only for now (SPEC-QUESTIONS.md 9). Until then, ROADMAP-ORDER.md decides.

| Stage | What it adds |
|---|---|
| 2 | Local models: the Local page and whatever it needs (browse, download, load and unload local models), written in TypeScript. The model hub becomes two separate pages, Local and Remote, each with its own option in the left navigation; this stage builds Local. Plan approved 2026-11-19: [PLAN-MVP2.md](PLAN-MVP2.md) |
| 3 | The remaining drop-in basics: tray, Launch at Login, the contract's file locations, reading old settings files, and the rest of the command line; also switching profiles (C-7.3), keyless local programs and this-computer-only routes (C-10.2, C-10.4), the explicit address (C-1.6), and following the newest llama.cpp build with updates and the processor fallback (S-13) |
| 4 | Secrets, online providers, the Remote page, the cloud model sheet and web search; also embeddings and rerank (C-15.1, C-15.2) |
| 5 | Dictation |
| 6 | Everything else, then ENHANCEMENTS. Nothing from the earlier order is lost: anything not named above is here, including the rest of the Settings page from the owner's gist with browser tests (C-8, S-20, S-2 staging, E-1), release packaging (C-13), CI for Windows, macOS and Linux, a comparison with the old Gateway if the owner allows it, and the rest of SPEC (request clean-up, thinking, tool repair, fitting, media, adapters, logs and monitoring) |

The owner numbered the new order 1 to 5 after the MVP; this table keeps the MVP as stage 1, so the owner's item 1 is stage 2 here, and so on. Stage numbers mentioned elsewhere in this file (in the owner's earlier answers and the questions below) were written for the earlier order; this table replaces it.

## Questions kept for later stages

None of these blocks the MVP. Each goes to the owner before the stage that needs it.

1. **Settings page scope (stage 5).** Its screens call `/admin/system`, `/admin/downloads` and `/admin/config-dirty` (S-20.5), and Workshop opens it at `#/local` (C-8.2). Which screens ship first?
2. **Saved keys and settings round trips (stage 2).** Keys stored encrypted are not in `GET /admin/config`'s `config`, and `PUT /admin/config` removes any secret left out (S-2.6, S-2.7). So reading then saving the settings deletes saved keys. Suggested fix: `GET` shows saved keys as `"***"`.
3. **Where model cards are cleaned (S-3.14, S-20.16).** On the server or in the browser? Suggested: the server.
4. **Speech details (stage 4).** S-23.7 points to "the existing Gateway's Realtime test fixtures" for error codes, and S-23.4 points to runvil-docs for "the finer rules". Under the start-fresh rule neither old source may be used. Workshop's own fixtures may cover part of it; the rest needs the owner. **Answered by the spec (D-119, D-121, 2026-11-21):** the dictation details and error codes are now in the spec's own words (S-23.4, S-23.7, S-23.10), and the speech runtime download stays.
5. **Cloud sheet schema (stage 3).** R-69 and C-14.2 require our schema's `$defs` to equal the existing Gateway's `sheet.schema.json`. That needs the start-fresh rule relaxed for that one published file. **Answered by the spec (2026-11-21):** R-69 now asks our schema to equal the one `runvil-cloud-providers` derives (R-4 allows that repo for it); no old Gateway file is needed.
6. **The key file on Windows (stage 2).** `secret.key` is protected only on Linux and macOS (S-2.13). Lock it to the user's account on Windows too?
7. **A Workshop set up by hand with no key** loses its status bar and profile menu (K-80). Accept? **Answered (2026-11-21):** accepted; kept as built.
8. **Hugging Face 5xx errors.** S-17.13 says 502, but the owner's answer 8 keeps a backend's own status. S-17.13 is followed as written until the spec side decides. **Answered (2026-11-21):** keep as built (502, as S-17.13 says) until the spec side decides. **Settled by the spec (D-111):** 502.
9. **The gist's logos.** It embeds vendor logos (trademarks). Keep them, or show plain two-letter marks?
10. **Smaller points:**
    - S-19.26 against S-19.38: can "Clear" delete a `[[local_model]]` file?
    - S-18.24 and S-19.19 each point to the other for when a remembered folder is dropped.
    - S-20.7's address list lacks the logs and engines screens.
    - Some status tags look inconsistent (S-7.2 against S-7.1; S-16.2 against S-16.3).
    - S-8.11: which slot count applies?
    - Brave caps `count` at 20, but `max_count` allows up to 255.
11. **REQUIREMENTS items that refer to the old Gateway** (for the owner's DECISIONS update): R-4, R-6, R-7, R-16, R-17, R-20, R-26, R-28, R-53, R-69 and C-16.3. Until DECISIONS says otherwise, sessions follow the rules REQUIREMENTS spells out itself (the license list, lints, checks, test safety, ID naming). They drop the parts that say "match the existing Gateway", and pin today's Rust stable. **Answered by the spec (D-101, D-118, 2026-11-21):** start fresh (R-1, R-4 and others); Rust, axum and R-7's libraries stay; C-16.3 and R-28 are removed.

---

## For the reviewer

### Sources

- The spec at `cprevatte/gateway-spec@a550b65`.
- Workshop's code (`cppalliance/runvil-workshop`):
  - It treats failed `/admin/profiles` and `/admin/status` calls as "a state, not an error".
  - It launches `runvil-gateway.exe` from its own install folder (C-3.1).
  - Its NSIS installer defaults to `%LOCALAPPDATA%\Runvil` at user level and offers Gateway and Speech as optional components.
- Hugging Face and GitHub release metadata.
- Not used: `cppalliance/runvil-gateway` (start-fresh rule).

### Contract items in the MVP

**In:**
- C-1.1, C-1.2, C-1.3, C-1.5.
- C-1.4: the Gateway's side of it (executable name; `/health` then `/v1/models` on one kept-alive connection; a wrong key gets 401).
- C-2.1, C-2.2, C-2.3.
- C-3.1, C-3.2 (no tray), C-3.3, C-3.4, C-3.5 (exit 0 without starting a second Gateway; the browser hand-off is stage 2), C-3.6 (`--version` only), C-3.7, C-3.8.
- C-4.1 to C-4.5, C-5.1, C-5.2.
- C-7.1, C-7.2, C-7.4 (minimal).
- C-10.1 (every route except `/health` needs the key), C-10.3.
- C-11.1, C-11.2 (the rows the MVP can produce), C-11.3.
- C-12.5, C-13.3, C-17.1.

**Out:** every other `C-` item. Each goes on `not-yet-built.txt`.

**SPEC items pulled in** (each gets a named test; every other `S-` and `E-` ID goes on `not-yet-built.txt`):
- S-1.1, S-1.2, S-1.7 to S-1.10, S-1.20, S-1.22, S-1.24.
- S-2.15: the generated key, kept in plain text in the MVP settings file until stage 2 adds secrets.
- S-3.1, S-3.5, S-3.15, S-4.18, S-5.13, S-5.16.
- S-6.13, S-6.15, S-6.21 (Qwen3's thinking can be switched).
- S-8.1, S-8.7, S-8.8, S-9.1 to S-9.5 (subset), S-10.3.
- S-13: a minimal subset (the pinned `win-vulkan-x64` asset, GitHub `digest` check, unpack; a `cpu` setting to fall back to).
- S-17.3, S-18.1, S-18.3 to S-18.5, S-18.34, S-21.1.

**First-run settings (MVP only),** in `%USERPROFILE%\.runvil\gateway-v2\settings.toml`:
- A random key.
- Bound to `127.0.0.1:0`.
- One profile, `default`, with `Qwen/Qwen3-4B-GGUF:Q4_K_M` at a 32,768-token context with 8-bit conversation memory (`cache_type_k = "q8_0"`, `cache_type_v = "q8_0"`, S-11.8). That's about 2.5 GB of model plus about 2.4 GB of conversation memory, so roughly 5 GB of the shared 16 GB. (The owner's decision, 2026-11-19, after Workshop's chat agent required 32,768 tokens; it was 16,384 at full-size memory before. A `settings.toml` written earlier keeps its old values: the Gateway never overwrites it.)

### Code layout

| Crate | Owns |
|---|---|
| `gateway` (binary `runvil-gateway`) | Everything the MVP Gateway does, in modules: `startup`, `settings`, `discovery` (`gateway.json`, locks), `http` (routes, key check, Host check, errors), `llama` (install, model servers, job object), `download` (Hugging Face), `chat` (relay, keep-alives), `progress`, `log` |
| `gateway-conformance` | The outside-only `C-` tests and the Harness client suite (R-31). It starts the built executable with a temporary `USERPROFILE` and talks to it only through HTTP, sockets, files and the command line. It refuses to start a Gateway unless every folder it would use is temporary |
| `gateway-fakes` | Three small programs: a fake llama-server (crash, hang, hold a reply until released, record requests), a fake Hugging Face (file list, resumable download, checksums) and fake GitHub releases. The Gateway reaches them only through settings a user could set |
| `xtask` | Architecture checks: no Rust file over 500 lines; the outside-only rule (`gateway-conformance` may not depend on `gateway`); the ID check |

**The ID check.** It reads every `S-`, `C-` and `E-` ID from `../gateway-spec` and records the spec commit it read. It fails when an ID has neither a test naming it nor a line in `not-yet-built.txt`, and when a test names an ID that doesn't exist.

**The test safeguard (R-41)** is compiled into test builds of `gateway`, alongside the suite's own folder check. It is absent from release builds.

**The real-model suite** is opt-in, through `RUNVIL_GATEWAY_TEST_LLAMA_SERVER` and `RUNVIL_GATEWAY_TEST_GGUF`. It runs one test at a time and never at the same time as the fast suite.

**Local checks before every push** (no GitHub Actions for the MVP):
- `cargo nextest run --locked --workspace --all-features`
- `CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets --all-features`
- `cargo fmt --all --check`
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`
- `cargo deny check`
- `cargo test -p xtask`

`.githooks/` runs the formatting check before a commit and the rest before a push.

### Libraries for the MVP

All are within the 15 allowed licenses; `cargo deny` checks every one, direct and indirect.

| Library | License | Used for |
|---|---|---|
| axum | MIT | HTTP server |
| tokio | MIT | Async runtime |
| reqwest with rustls and `system-proxy` | MIT/Apache-2.0 | HTTP client; its crypto (aws-lc) is ISC, Apache-2.0, MIT, BSD-3-Clause and MIT-0. Its `rustls` feature also brings in hyper-rustls, tokio-rustls, rustls-platform-verifier (the operating system's trust store) and webpki-root-certs (CDLA-Permissive-2.0), all within the allowed licenses (milestone 2.1). `system-proxy` (sprint 9, 10.3) reads Windows' Internet settings through windows-registry and macOS' through system-configuration (MIT/Apache-2.0, already in the tree); test builds use no proxy (OVERNIGHT-DECISIONS.md 143) |
| serde | MIT/Apache-2.0 | Data formats |
| serde_json with `preserve_order` and `float_roundtrip` | MIT/Apache-2.0 | JSON that keeps key order (S-5.16); turning the feature on in milestone 3.1 also brought in `foldhash` (Zlib), used by `indexmap`. `float_roundtrip` (sprint 9, 10.3) reads numbers exactly; no new library |
| toml | MIT/Apache-2.0 | Settings file |
| clap with `derive` | MIT/Apache-2.0 | Command line; `derive` (sprint 9, 10.3) brings clap_derive and heck (MIT/Apache-2.0) |
| dotenvy 0.15.7 | MIT | The `.env` file (S-2.3; spec R-7; the owner's answer, 2026-11-21), pinned exactly, no libraries of its own (sprint 9, 10.3) |
| tracing, tracing-subscriber | MIT | Logging |
| thiserror | MIT/Apache-2.0 | Error types |
| sha2 | MIT/Apache-2.0 | Checksums |
| subtle | BSD-3-Clause | Constant-time key comparison |
| rand | MIT/Apache-2.0 | Key generation |
| zip | MIT | llama.cpp archives |
| flate2 (zlib-rs) | MIT/Apache-2.0 | Gzip for the Linux llama.cpp `.tar.gz` builds (the .tar.gz fix); already in the tree through zip |
| tar | MIT/Apache-2.0 | Reading the Linux llama.cpp `.tar.gz` builds (the .tar.gz fix); no xattr; brings filetime (MIT/Apache-2.0) |
| time | MIT/Apache-2.0 | `started_at` timestamps |
| windows-sys | MIT/Apache-2.0 | Job object, process creation flags; the conformance tests' `ctrl-c` helper (console Ctrl+C, the owner's OK 2026-11-21) |
| futures-util | MIT/Apache-2.0 | Stream plumbing |
| bytes, tokio-util | MIT | Stream plumbing |
| tempfile | MIT/Apache-2.0 | Tests |
| harness-gateway-client @ `1664eaf` | BSL-1.0 | Harness suite (git pin). Milestone 3.2: its vocabulary crate `runvil` (BSL-1.0, same pin, already in the tree through it) is named directly too, since the client's functions take its types; the client brings in libraries such as html5ever, brotli and async-compression, all within the allowed licenses; its `unsafe-libyaml` notice is ignored as the owner decided (sprint 3) |
| dirs | MIT/Apache-2.0 | The test safeguard tells the real home folder from a test's `USERPROFILE` (owner approved 2026-11-17; brings in option-ext, MPL-2.0) |

- **Second git source (owner approved 2026-11-17):** the Harness client at `1664eaf` pulls in `runvil-plugin-sys` from `cppalliance/runvil-plugin-api`, so `deny.toml` allows that repository as well as `runvil-harness`.
- **Not added: `tower`** (spec R-7, "for middleware"): nothing built uses middleware; it waits on the "later" list (OVERNIGHT-DECISIONS.md 142).
- **File locks** use Rust's own standard library (stable since 1.89), so no extra library is needed.
- **Tools:** cargo-nextest and cargo-deny (MIT/Apache-2.0), installed in sprint 0.
- **Downloaded program:** llama.cpp official build (MIT).
- **Models:** Qwen3 (Apache-2.0).

### Sprints and milestones

**Every milestone ends the same way:**
- Tests pass.
- A short note on what the Gateway now does.
- A review by a fresh helper that didn't write the code; it reports and does not fix.
- Clear bugs are fixed test-first.
- The local checks pass, then a commit and push to `cprevatte/gateway-v2`.

**Sprint 0: Setup**
- **0.1:** `rust-toolchain.toml` (today's stable), the workspace, lints, `rustfmt.toml`, `clippy.toml`, `deny.toml` (the 15 licenses, crates.io plus the one `runvil-harness` git source), `.githooks/`, `.config/nextest.toml`.
- **0.2:** xtask checks, the ID check and `not-yet-built.txt`, the safeguard, and a conformance harness that starts a stub executable in a temporary home.
- **0.3:** the three fakes.
- **Workshop test:** none. The owner installs Workshop and checks the baseline.

**Sprint 1: Workshop connects**
- **1.1:**
  - First-run settings, binding, `gateway.json` (atomic write, removed on clean exit).
  - `gateway.instance.lock`, coming up while Workshop holds `gateway.json.lock` (R-34).
  - `/health` with raw HTTP/1.0 and keep-alive framing (C-2.2).
  - Key and Host checks, the error envelope, the log with key masking, `--version`.
- **1.2:**
  - An empty `/v1/models`; `/admin/profiles`, `/admin/status`, `/admin/progress` (with heartbeat comments); `/shutdown`.
  - Starting without arguments, detached, with standard streams sent to null.
  - Two launches at once serve exactly one Gateway.
  - Coming back after being killed.
- **Workshop test:**
  - Workshop starts the new Gateway, and the status bar shows it connected with no version warning.
  - **Quit everything** stops it.
  - Ending it in Task Manager brings it back.
- **Result (the owner, 2026-11-18): passed.** Workshop started the new Gateway and connected (status "idle", no version warning), brought it back after the owner ended it in Task Manager, and File > Exit stopped it.

**Sprint 2: Download and load**
- **2.1:** install the pinned official llama.cpp Vulkan build, checking the GitHub `digest`. Record the build in this file.
  - **The pinned build (chosen 2026-11-18):** tag `b12503` (published 2026-11-18T08:28:45Z), asset `llama-b12503-bin-win-vulkan-x64.zip`, 38,603,975 bytes, digest `sha256:6c83027548f989a4d5c9502b31b580dc5e1254998bd49c1d78e85f316900d118`. Tried on this laptop the same day: the download matched the digest, `llama-server.exe --version` answered `version: 1.0.0-dev (build 12503, commit 4577932fa)`, and `--list-devices` showed `Vulkan0: Intel(R) Arc(TM) 140V GPU (8GB)`. The trial copy was in a temporary folder, deleted afterwards. Loading a real model on it is checked in 2.3 and sprint 3.
- **2.2:** Hugging Face download with resume and sha256 check, with its progress shown in `/admin/status` and `/admin/progress`.
- **2.3:**
  - Start and supervise the model server under a Windows job object.
  - `/v1/models` lists the model with `context` and `thinking` once it is ready.
  - Before that, 503 `model_provisioning` or `model_loading`.
  - **Moved to 3.1 (the owner agreed on 2026-11-19):** no MVP route names a model before the chat route, so these 503 answers cannot be seen yet. The model states they need are built; the answers come with the chat route.
  - **Real-model check (2026-11-18):** the opt-in real-model test passed on this laptop with build b12503 and `Qwen3-1.7B-Q4_K_M.gguf` (checked against Hugging Face's SHA-256), both in a temporary folder deleted afterwards: the Gateway started the model server and listed the model with its context and thinking.
- **Workshop test:**
  - Before starting: delete `%USERPROFILE%\.runvil\gateway-v2` (the sprint-1 settings file loads no model; a new one names Qwen3-4B, and Workshop picks up the new key by itself).
  - The progress of both downloads is visible (about 38 MB of llama.cpp, then 2.5 GB of model).
  - The model appears in the picker.
  - A restart doesn't download it again.

**Sprint 3: Chat**
- **3.1:**
  - Streaming chat relay with the field allow-list and key order.
  - Keep-alives during long prompt reading.
  - Errors before and during a stream, with the backend's error text.
  - Switchable thinking.
  - The 503 `model_provisioning` and `model_loading` answers (moved from 2.3).
  - **Done (2026-11-19):** chats are relayed plain or streamed; a streamed chat that waits gets its stream at once with keep-alives (S-8.2, for this route); the model server's errors keep their status and text; thinking can be switched. A start-up model waiting its turn answers `model_loading` (C-11.3 over S-10.3's wording, compatibility first).
- **3.2:** the Harness client suite (C-4, C-5), and the Harness client's own tests run unchanged at the pinned commit. Also the model-server options read from the build's help (S-11.8, S-11.11, S-11.13), the owner's sprint 2 answer.
  - **Done (2026-11-19):** the real Harness client (pinned `1664eaf`) drives the built Gateway in 8 tests (streamed chats, thinking on and off, tool calls, errors and how the client sorts them, a model still loading, a long wait, the model list). Its own 166 tests pass unchanged through `cargo xtask harness-tests` (run by hand, not before every push; about 280 MiB of downloads into a temporary folder). The model server now gets `--flash-attn on`, `--metrics`, `--no-context-shift` and `--slot-save-path` when its help lists them.
- **3.3:** the real-model suite with Qwen3-1.7B on Vulkan; a full MVP review; one plain-language summary for the owner.
  - **Real-model run (2026-11-19):** build `b12503` (Vulkan, Arc 140V; the download matched the digest above) and `ggml-org/Qwen3-1.7B-GGUF` `Qwen3-1.7B-Q4_K_M.gguf` (matched Hugging Face's SHA-256 `d2387ca2…c7b5`), both in a temporary folder deleted afterwards. All 7 real-model tests passed, one at a time, in about 96 s (each model start about 8 s, at an 8,192-token context): the model server starts with `--flash-attn on`, `--metrics`, `--no-context-shift` and `--slot-save-path` and is listed with its context and thinking; a plain and a streamed chat get short replies ending in `[DONE]`; thinking switched on gives reasoning and off (both ways of asking) gives none; a request with a weather tool gets a `get_weather` call with `{"city":"Oslo"}`; a 6,317-token prompt streamed with `keepalive_seconds = 1` got its stream at once and 8 keep-alives before the first token (the real build sends its stream's headers at once, so the keep-alives are S-8.1's, between events); the Harness client completes streamed rounds with thinking off and on; and a 6,310-token prompt at a 2,048-token context gets the model server's own 400 ("request (6310 tokens) exceeds the available context size (2048 tokens), try increasing it"), streamed or not.
  - **First run on the real network (2026-11-19):** the opt-in test (`RUNVIL_GATEWAY_TEST_NETWORK=1`) started the Gateway in a temporary home whose settings name `ggml-org/Qwen3-1.7B-GGUF:Q4_K_M` at a 4,096-token context, with no llama-server it could find. It installed `b12503` from the real GitHub (digest-checked) and downloaded the model from the real Hugging Face, both shown with growing percentages in `/admin/status` and `/admin/progress`; the model was listed and answered a streamed chat 38 s after the start. Stopped with `POST /shutdown` and started again in the same home, it downloaded and installed nothing (files untouched) and listed the model again. Passed on its second run, in 51 s, and again after the review's fixes (it now also checks the download record, follows the second start's load from before it begins, and has a 22-minute deadline of its own), in 55 s. The first run failed only on the test's own check: on the second start the progress briefly says `Downloading <name>` and `0%` while the repo's file list is read again (LATER.md; a question for the owner). The run used the test build, which carries the test safeguard (R-41), not the release build. The home was removed and checked gone; no process was left.
- **Workshop test** (together with sprint 2's, as the owner chose):
  - A chat, and a task that uses tools.
  - Thinking switched on and off.
  - A long prompt doesn't time out.
- **Result (the owner, 2026-11-19): MVP 1 passed.**
  - **Passed:** Workshop starts the new Gateway and connects to it; llama.cpp and Qwen3-4B download; the model appears in the picker; chat works; thinking shows.
  - **Found and fixed:** Workshop's chat needs a context of at least 32,768 tokens. The first-run model now gets 32,768 tokens with half-size (8-bit) conversation memory (commit `4ab8da9`).
  - **Tools:** the Read tool ran through the Gateway ("Ran Read in std"). Write failed because the Workshop nightly of 10 November has an unfinished Write tool, not because of the Gateway.
  - **Not tested by hand:** a long prompt, and a restart without downloading again. Both are covered by the automatic tests (the real-model suite's 6,317-token prompt with keep-alives; the network test's second start, which downloaded nothing).

### Risks

- **Shared memory.** The Arc 140V uses ordinary RAM: about 5 GB for the model and its conversation memory, beside Windows, Workshop and the compiler.
- **Vulkan on the Arc.** Driver problems would fall back to the `cpu` setting. llama.cpp also ships SYCL and OpenVINO builds for Intel, which the spec doesn't cover (later list).
- **llama.cpp's release format.** Numbered builds are now marked "pre-release", and there is a `v1.0.0` release without Windows programs. The library interface changed upstream, so option names may move too.
- **Windows file handling.** Sharing violations; Defender scanning every new executable; mandatory file locks; replacing `gateway.json` while Workshop reads it in a tight loop (retry renames).
- **Console versus no console.** A no-console build must still answer `--version` through a pipe.
- **Compile time** of the Harness client's dependencies on a 16 GB laptop; never run the fast and real suites together.
- **The first push** may ask the owner to sign in to GitHub once in a browser window.
