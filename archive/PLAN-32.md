# Plan for feature 32: Dictation (live transcription)

Sprint 20, milestones 20.1 to 20.13 (written by the plan helper, 2026-11-29;
accepted by the conductor with the rulings below). Vinnie's voice code is ported from the old Gateway under
the one exception (spec D-153, R-95): only the 226 files in
`C:\Users\cleanroom\Documents\old-gateway-r95\` (commit `52fd92d`), nothing
else. Old paths below are relative to that folder's `crates/gateway/`.

## The conductor's rulings (2026-11-29)

**The owner answered questions 1 to 7 on 2026-11-29: yes to every
recommendation (decision 625).** Builders follow these and never choose
again:
- **Question 1:** the spec: an interim-only profile works, the interim
  model's file loaded a second time for the accurate pass.
- **Question 2:** the spec: only the profile's speech models are listed; no
  `realtime-transcribe` entry, no reserved name.
- **Question 3:** the spec: the key or the page's sign-in is needed
  (`Access::KeyOrCookie`).
- **Question 4:** this Gateway's cross-site rule (S-3.18) as built,
  unchanged.
- **Question 5:** Vinnie's `audio_queue_lag` behaviour is kept; no 2-second
  measure is built; the mismatch goes to SPEC-QUESTIONS.md.
- **Question 6:** `audio_too_short` for a commit with nothing recorded (the
  spec's row); Vinnie's answers where the spec is silent (`invalid_frame`,
  `invalid_field`, `"event_id": null`, the 1011 close).
- **Question 7:** yes: for 20.13 the conductor fetches the speech files
  (about 0.65 GB) and whisper.cpp's `jfk.wav` once, into a temporary folder
  that is deleted afterwards; the recording is on CLAUDE.md's reading list,
  for tests only.
- **Question 8 (the conductor's call):** `endpoints` in `/admin/status` is
  built whole now, as S-10.24 lists it.
- **Question 9 (the conductor's call):** the test-only stand-in switch
  `RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN`, debug builds only.
- The smaller points at the end of section 7 stand as recommended (D8, D9,
  D10, D12).
- **Decision 624's address:** `#/settings/api-keys`, as decision 622 moved
  General's. `demo.spec.ts` expecting "General" is the demo's placeholder
  for the screen sprint 22 builds, not a half-done rename.
- **The conductor's calls during the build (2026-11-29, easy to change):**
  20.1: `/v1/models` leaves out a speech id an alias already uses (S-9.4);
  20.3: `CUDA_VISIBLE_DEVICES` stops at the first entry naming no card, as
  CUDA does (SPEC-QUESTIONS row 72); 20.4: a final worker that cannot
  start returns that error alone; 20.5: the cut-vocabulary warning comes
  once per load and role (row 74), and progress texts say "fast" and
  "accurate", the approved sketch's words. 20.8: Vinnie's replay tests
  (replay helpers, `replay.rs`, `repeats.rs`, `realtime_forced_windows.rs`,
  the 9 `scripted-*` fixtures) need the whole session, so they move to
  20.10 instead of a test-only stand-in session. For 20.10 (from 20.8's
  review): re-export `agreement::token_spans` from `take.rs` (the old
  session route uses it); and `Take::new` opens the voice-activity model
  (blocking), so the session creates its take in `spawn_blocking`.
  Workshop's public code, read anonymously at master `15e879c` (20.9):
  its five realtime fixture files are identical to the copy in Vinnie's
  code; it sends `"model": "realtime-transcribe"` only inside
  `session.update` (covered by the fixtures) and its model menus drop
  `transcription` entries, so question 2's answer (no third name in
  `/v1/models`) is safe.
  Ids restart in every session (`evt_1`, `sess_1`, `item_1`; 20.9):
  Workshop keeps takes by item id per connection (`take-registry.ts`:
  a new connection starts a new generation and forgets old items), so
  that is safe.
  An error event without `param` (S-23.10 "(none)") is safe: Workshop's
  decoder (`realtime-event-decoder.ts`) takes `param` as optional, absent
  or null (20.10).
- **Order:** the sketch (20.2) is drawn first, so the owner's answer can
  arrive during the port; then 20.1, 20.3 and on in order.

## In short (for the owner)

Workshop's microphone button sends sound to the Gateway over a live
connection, and the Gateway sends back the words, with whisper.cpp. Vinnie's
code that does this is copied in and fitted to this repo's rules; everything
around it (settings, downloads, progress, status, access checks) uses what
this repo already has. Nothing for speech is downloaded until a profile that
names speech models starts. The first time, the Gateway fetches the speech
program (a few MB, or NVIDIA's larger build when the card can run it), a
small "is this speech or silence" file (under 1 MB) and the two speech models
(about 0.15 GB and 0.47 GB). About 12,500 lines of Vinnie's code are ported
and about 15,000 lines of the old folder are left out (section 2).

Nine questions need you (section 7). The first build you can try comes
after milestone 20.10.

## 1. What feature 32 must do

- **C-9.1** The live connection `GET /v1/realtime?intent=transcription`
  (a WebSocket), with the key; first event `session.created`.
- **C-9.2** The four client events Workshop sends (`session.update`,
  `input_audio_buffer.append`, `.commit`, `.clear`).
- **C-9.3** The server events, each with exactly its keys (Workshop drops
  any event with a missing or extra key).
- **S-23.1** Always built in; English only; query must be exactly
  `intent=transcription` (else bare 400); not set up or not ready, bare 503;
  8 sessions open, bare 429; the hypothesis event only when asked for.
- **S-23.2** `[stt]` in use: `window_seconds`, `interval_ms`, `vocabulary`
  (cut to fit, with a warning), `whisper_backend`.
- **S-23.3** `[[stt_model]]` in use: the running profile's interim and final
  model; an interim-only profile works (question 1).
- **S-23.4** Getting the files: the speech runtime (whisper.cpp b4938, seven
  builds, the `auto` choice), the voice-activity model, the speech models;
  checksums; nothing into the Hugging Face cache.
- **S-23.5** Loading at start, after the Gateway answers; once per start;
  failure never stops the Gateway and is logged naming the step; a stop
  cancels downloads; the next start resumes.
- **S-23.6** `speech` in `/admin/status`, and the live-transcription row in
  `endpoints`.
- **S-23.7** How a take is transcribed (24 kHz to 16 kHz, split at silences,
  interim passes, accurate passes, 10-second boundaries) and the limits (30 s
  unfinalized, 15 MiB per append, 100 ms minimum, 4 items, 8 sessions).
- **S-23.10** Every refused client event: type, code, `param`, message.
- **S-9.3, C-5.1, C-5.2, S-9.1** Speech models in `GET /v1/models` once
  ready: exactly `id`, `object`, `kind: "transcription"`.
- **C-2.3, S-1.2** Speech loads after publication, beside the start-up
  local models.
- **S-1.24** The stop ends sessions and the speech load within its limits.
- **S-2.9, S-2.27** Speech changes take effect at the next start
  (`restart_required`); believed built (`settings/stage/review/rows.rs`),
  20.1 confirms with a test.
- **S-10.24** Its `speech` field, and `endpoints` (question 8).
- **S-20.22** Profiles page: speech models on the cards and in the tick list
  (sketch first, 20.2).
- **E-1.13** (feature 37) `/admin/stt-models`, with E-1.1, E-1.2, E-1.4,
  E-1.5, E-1.6 for it.
- **Required in every feature (R-7, D-108):** the cross-site check on the
  new routes (S-3.18; WHAT-TO-STEAL item 1: another website cannot open the
  live connection); settings writes only through the staging code (S-2.33);
  limits: the request-head limit on the upgrade, S-23.7's own limits, the
  download limits of S-18.1, a bounded wait for the speech load and the stop.
- **Old bugs (R-93):** `runvil-gateway#21`, `runvil-workshop#16`,
  `runvil-gateway#29`.

**Not in 32.** C-15.4 (`POST /v1/audio/transcriptions`, whole-file
transcription) belongs to feature 42 (ROADMAP-MENU.md: C-15.3 to C-15.7 →
42, "no known caller", on the later list); its line stays. The command queue
(S-18.36, feature 23) is not built, so "shows in the command queue" of
S-23.5 waits for it. Linux and macOS parts are written but cannot be run
here.

**Lines of not-yet-built.txt.** Cleared when fully built: S-23.1, S-23.2,
S-23.3, S-23.7, S-23.10, C-9.1, C-9.2, C-9.3, S-9.1, S-9.3, S-2.27, C-2.3,
C-12.3, E-1.13, E-1.6. Shortened: S-1.2 (links remain), S-10.24 (`speech`,
and `endpoints` if question 8 is yes), C-5.1 (`images` remains), C-5.2 (the
64 KiB part remains), E-1.1, E-1.2, E-1.4, E-1.5 (their E-1.13 part),
S-20.22 (browser tests not yet run). Turned into "partly built": S-23.5
(the command queue, S-18.36), S-23.4 (Linux's GCC 12 check and the Linux and
macOS builds never run here), S-23.6 if `endpoints` waits. C-15.4 stays.

## 2. The old code in brief

41,137 lines in 196 text files plus 30 JSON fixtures. All `unsafe` (60
places) is in `stt/whisper-ffi/src/` (`raw.rs`, `context.rs`, `vad.rs`,
`library.rs`, `params.rs`, `log.rs`); none anywhere else. The old code
already follows nearly the same rules as this repo (500-line files,
`-tests.rs` files, `#[expect]`, no unwrap outside tests), so most of the port
is copying with small edits: `pub` to `pub(crate)`, test names given their
spec ID, old crates' types (`gateway-config`, `gateway-local`,
`gateway-progress`, `gateway-protocol`, `utoipa`, `tokio-util`'s
cancellation token) replaced by this repo's.

The owner's order is to keep the code as small as the spec allows. The
transcript logic itself (`take/`, `segment/`: how interim and accurate text
are merged into finalized, agreed and tentative parts) is what C-9.3's
hypothesis event and S-23.7 need; it cannot be made smaller without
redesigning Vinnie's work, so it is ported whole. The cuts are at the edges.

| Old module | Lines (source / tests) | What it does | Needed by | Verdict |
|---|---|---|---|---|
| `stt/whisper-ffi/src/` raw, library, context, params, vad, error | 1,680 / 560 | Loads the whisper.cpp library and calls it safely | S-23.1, S-23.5 | Port. Its "needs a real runtime" tests move, trimmed, to the real check (20.13) |
| `stt/whisper-ffi/src/log.rs` | 100 / 92 | Sends whisper's own log lines into the Gateway's log, quietening four lines per 32 ms | S-23.5 (the log; S-3.15 masking) | Port |
| `stt/engine/src/` decoder, detector, engine, error, policy, startup, translation, worker | 1,050 / 650 | Two worker threads (interim, final), bounded queues, cancel, shutdown | S-23.5, S-23.7 | Port |
| `stt/engine/src/test_fixtures*` | 1,402 | Scripted decoders with "parking" controls and their own tests | tests only | Port trimmed: the scripted decoder, factory and detector only (about 350); leave out parking scenarios and their tests |
| `stt/engine/tests/` | 732 | Engine contract, feature boundary, start-up clean-up | S-23.5 | Port `engine_contract.rs` (280); leave out `feature_boundary.rs` (checks the old crates' feature flags) and `startup_cleanup.rs` (parking fixtures) |
| `stt/backend-whisper/src/` config, model, warm-up, profile, prompt, guard, silero, words | 950 / 850 | The whisper decoders, per-role settings, vocabulary prompt, the guard against invented text, Silero detection, word times | S-23.2, S-23.7 | Port |
| `stt/backend-whisper/tests/` | 986 | Tests needing the real runtime | none in the quick suite | Leave out; one short real test in 20.13 |
| `stt/api/src/audio.rs`, `guidance.rs` | 440 / 540 | Base64 PCM16, the odd byte, 24 kHz to 16 kHz, commit checks; prompt terms | S-23.7 | Port |
| `stt/api/src/segment*` | 614 / 983 | Splitting a take at silences; 10-second boundaries with 8-second overlap | S-23.7 | Port |
| `stt/api/src/take*` | 4,538 / 3,662 | Kept audio (30 s), interim windows, agreement, accurate passes, merging | S-23.7, C-9.3 | Port |
| `stt/api/src/realtime/wire*` | 1,225 / 328 | Reading client events, writing server events | C-9.2, C-9.3, S-23.10 | Port; drop the `utoipa` types |
| `stt/api/src/realtime/` session, input, item, registry, result_mailbox, route-errors | 1,920 / 1,370 | One session: appends, clear, commit, 4 items, 8 sessions | S-23.1, S-23.7, S-23.10 | Port; drop every `test-fixtures` branch not used here |
| `stt/api/src/realtime/route.rs`, `query.rs` | 538 / 35 | The upgrade and the socket loop | C-9.1, S-23.1 | Port trimmed (about 330): no `RoutePolicy` test hooks, no `utoipa`; registered through this repo's route registry |
| `stt/api/src/` generation, generation-lease, generation-snapshot, admission | 940 / 50 | Publishing the one runtime, counting work in hand so a stop can wait | S-23.5, S-1.24 | Port trimmed (about 600): no scripted publish variants, no model lookup by name |
| `stt/api/src/` service, status, model | 350 | The facade, the status, the model names | S-23.6, S-9.3 | Written fresh, smaller (about 150), in this repo's shapes |
| `stt/api/src/artifacts.rs`, `artifacts-silero.rs` | 400 / 315 | Getting files through the old download crate | S-23.4 | Leave out: written fresh on this repo's downloads (the old download crate may not be read) |
| `stt/api/src/batch.rs` and its tests | 429 / 470 | Whole-file transcription, C-15.4 | feature 42 | Leave out (also drops the WAV library `hound` and multipart) |
| `stt/api/src/test_fixtures*` | 2,095 | Scripted sessions, hour-long runs, replays | tests only | Port trimmed (about 650: session and replay helpers); leave out `hour.rs`, `native.rs`, `warnings.rs`, `generation.rs` |
| `stt/api/tests/it/realtime_fixtures*`, `tests/common` | 992 | Replays Workshop's fixture files | C-9.2, C-9.3, S-23.10 | Port |
| `stt/api/tests/it/realtime_session*`, `realtime_forced_windows.rs` | 1,799 | Session behaviour with scripted decoders | S-23.7 | Port |
| `stt/api/tests/it/replay.rs`, `replay/repeats.rs`, 11 scripted fixtures with snapshots | 538 + JSON | Replays scripted takes against saved results | S-23.7 (proof the port behaves as before) | Port |
| `stt/api/tests/it/replay/metrics.rs`, `native_capture*`, 2 JFK captures, `metrics.json`, `baseline.json` | 962 + JSON | Quality scores and recording from a real runtime | none | Leave out |
| `stt/api/tests/it/` hour, long_speech, native_session, generation, initial_load, service, batch | 1,268 | Hour run, LibriSpeech run, old loading | none | Leave out |
| `app/src/boot/boot_speech_tests*.rs`, `app/src/runner/stt_tests.rs`, `app/tests/it/realtime_stt*` | 3,611 | Whole-old-Gateway tests | S-23.1, S-23.5 | Not portable (they drive the old main program, which may not be read). Used as a checklist; the cases tied to a spec ID are written fresh as outside tests (about 900 lines) |
| `config/src/config/stt.rs` | 498 | `[stt]`, `[[stt_model]]`, recommended models, the Silero pin | S-23.2, S-23.3 | Leave out: already built here (`settings/keys`, `rules.rs`, `first_run.rs`). Only the Silero pin is taken, and S-23.4 gives it too |
| `local/src/artifacts/assets/whisper_rows.rs` | 130 | The seven builds with their checksums | S-23.4 | Port as a small table (about 90) |
| `local/src/artifacts/assets/whisper_auto.rs` | 87 | The `auto` choice | S-23.4 | Written fresh from S-23.4: its helpers are outside R-95, and it differs from the spec (section 5, D9) |
| `.github/workflows/whisper-lib.yml`, `stt-miri.yml` | 748 | Building the runtime; Miri and real-runtime runs | none (no CI for the MVP) | Leave out. Read only for the zip's layout (DLLs at its root) and for where the test recording comes from |
| The four `Cargo.toml`, `build.rs`, `README.md`, `AGENTS.md` | 260 | Old crate set-up | none | Leave out; the binding's rules from `whisper-ffi/AGENTS.md` go into the area's notes |

**Totals.** Ported into the shipped Gateway: about 12,500 lines. Ported
tests and test helpers: about 13,500. Written fresh: about 1,700 shipped,
about 2,500 tests. Left out: about 15,000 lines (whole-file transcription,
most fixture machinery, quality metrics, real-runtime and Miri tests,
workflows, the old settings and download glue, the old main program's tests).

## 3. Where it goes

**Verdict: the conductor's working choice works as it stands, and the owner
has approved the `speech` area (2026-11-29).** The owner also answered that
none of the other old-Gateway files the R-95 code names is read, which this
plan already assumes. One new
top-level area `speech` in the gateway crate. The xtask checks need no
change: crate `gateway` is already on the unsafe allowlist
(`crates/xtask/src/checks.rs`), and every route file already carries an
`#[expect(unsafe_code)]` for the registry. The binding sits in
`speech/whisper/`, the only place in `speech` with real `unsafe`, under one
`#![expect(unsafe_code, reason = "...")]` at the top of `speech/whisper.rs`;
every block keeps its `// SAFETY:` note (clippy's
`undocumented_unsafe_blocks` is already denied). A separate small crate for
the binding was weighed and is not recommended: it adds a crate, a README,
an allowlist edit and public types across crates, for no gain the checks ask
for. It is the fallback if a reviewer wants `unsafe` fenced by crate.

Settings stay in `settings`; downloads reuse `download`; the program-file
unpacking reuses `llama::unpack`. `main.rs` gains `mod speech;`,
`http::Gate` gains `speech`, `startup::places` gains the speech folder.

```
crates/gateway/src/speech.rs            the area: Speech (state, ready, gpu), start, stop
crates/gateway/src/speech/
  routes.rs            GET /v1/realtime (registry entry and its document)
  status.rs            the `speech` object, the endpoints row, model list ids
  files.rs             getting runtime, voice-activity model, speech models (S-23.4)
  files/builds.rs      the seven builds and pins (from whisper_rows.rs)
  files/choice.rs      `auto`, CUDA_VISIBLE_DEVICES, processor features (fresh)
  load.rs              the start-up job, progress texts, failure lines (S-23.5)
  runtime.rs, runtime/lease.rs, admission.rs   (from generation*, admission)
  stand_in.rs          debug builds only: the scripted stand-in (question 9)
  whisper.rs + whisper/{raw,library,context,params,vad,log,error}.rs
  engine.rs + engine/{decoder,detector,engine,error,policy,startup,translation,worker}.rs
  backend.rs + backend/{config,model,warm_up,profile,prompt,guard,silero,words}.rs
  audio.rs, guidance.rs
  segment.rs + segment/{boundary,endpoint}.rs
  take.rs + take/...   as the old `take/` folder, same file split
  realtime.rs + realtime/{query,socket,errors,input,item,registry,result_mailbox}.rs
  realtime/session.rs + session/{items,events,state}.rs
  realtime/wire.rs + wire/{client,server,server_events,vocabulary}.rs
crates/gateway/src/settings/speech.rs              `[stt]` and the profile's speech models in effect
crates/gateway/src/settings/resources/stt_models.rs   E-1.13
crates/gateway-conformance/tests/speech.rs + speech/   outside tests
crates/gateway-conformance/tests/speech/fixtures/realtime/*.json   the five fixture files (one copy)
```

Every ported file is already under 500 lines. Files near the limit that this
work touches and may need a split inside their area (no approval needed;
say so): `settings.rs` 476, `startup.rs` 473, `http.rs` 467,
`startup/services.rs` 435, `startup/places.rs` 414,
`settings/resources/routes.rs` 376, `llama/models/list.rs`.

**What already exists and is reused, not ported a second time.**
- Settings: `[stt]` and `[[stt_model]]` reading and every S-23.2/S-23.3
  check and message (`settings/keys/sections.rs`, `keys/entries.rs`,
  `values.rs`, `rules.rs`); the first-run speech models and the installer's
  choice (`first_run.rs`, `startup/registry.rs`); `/admin/settings/stt`
  (E-1.7); "next start" words (`view/entries.rs`).
- Pinned links with resume, retries, progress, cancel (S-18.37):
  `download::link::ensure`, `link::check_path` for a file on this computer,
  `download::fetch::fetch_job` for a chosen target, `download::hub` for
  Hugging Face's published checksums. Test builds already fetch links only
  from the stand-in in `RUNVIL_GATEWAY_TEST_LINK_ORIGIN`.
- Unpacking a zip safely: `llama::unpack::unpack`.
- `nvidia-smi`: `system::nvidia` (`program`, `ask`, `generations`); tests
  use `fake-gpu-tool` through `RUNVIL_NVIDIA_SMI`.
- Progress summary: `progress::Progress` (`set`, `clear_if`). There is no
  command queue yet (S-18.36).
- `/admin/status`: `progress/routes.rs` (`Status`); `/v1/models`:
  `llama/models/list.rs` (`list_with`, `listed_ids`).
- Access: the route registry (`http/registry.rs`: `Access::KeyOrCookie`,
  `Scope`), the cross-site check (S-3.18, `http/sites.rs`, `trust.rs`),
  the Host check, error envelopes (`http/error.rs`).
- Stop: `startup::stop::Stop` (watch), the 10-second connection limit.
- Places: `startup/places.rs` `Places::all()`; the speech folder
  `<cache_dir>/whisper.cpp` must be added there (the test safeguard).
  `library/caches/rows.rs` already counts it.
- E-1.8/E-1.9 pattern: `settings/resources/named.rs` (the shared engine) and
  `online_models.rs` (the shortest example to copy).
- Test-only hooks in debug builds: `startup/services.rs` `test_opener` is
  the pattern for `stand_in.rs`.

**WebSocket support.** axum 0.8.9 is in use with only `http1` and `tokio`;
the `ws` feature is off. Connections are already served "with upgrades"
(`startup/connections.rs` line 110, written for this), and routes get the
raw request, so the handler can take the upgrade itself. Needed: axum's `ws`
feature on the gateway crate; the upgrade's message limit set just above the
largest legal append (section 5, D12); sessions ended by the speech stop,
since an upgraded connection is no longer counted by the connection drain.
The Gateway runs on one runtime thread: loading the engine and joining its
workers must run in `spawn_blocking` (the old `SttEngine::new` waits up to
120 s on a channel, and `wait_until_idle` waits on a condition variable).

**Stand-in speech runtime for quick tests (question 9).** Outside tests
start the built Gateway through `GatewayCommand` with a `TestHome`; fakes
are separate programs. Simplest that keeps C- tests outside-only: one
test-only setting (R-49), read only in debug builds like
`RUNVIL_GATEWAY_TEST_LINK_ORIGIN`:
`RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN=<sha256 of the stand-in runtime zip>,<sha256 of the stand-in voice-activity file>`.
With it, a test build (a) checks the runtime zip and the voice-activity file
against these two pins instead of the fixed ones, still fetched from the
link stand-in, unpacked, reused and removed on a mismatch exactly as in the
real path; (b) does not open the unpacked library: it builds the engine from
`speech/stand_in.rs`, a scripted decoder whose "model file" is its script (a
small JSON: the words to give back, one more word per second of audio heard;
an optional delay per pass; an optional failure) and a loudness detector.
Tests then steer everything through files a fake serves: no microphone, no
sound, no real download. Without the variable a test build keeps the real
pins and the real binding, which is what the real check (20.13) uses. The
alternative, a fake `whisper.dll` built by the tests, keeps the Gateway free
of the scripted branch but needs about 500 lines of `unsafe` test code, a
second copy of the C layout, a new crate and an allowlist edit.

**Workshop's fixtures.** The old code's copy of Workshop's five files is at
`stt/api/tests/fixtures/realtime/` (`client-events.json`,
`server-events.json`, `effective-sessions.json`, `valid-sequences.json`,
`invalid-sequences.json`). They suffice: they hold every code of S-23.10 and
every event of C-9.3. Whether Workshop's own files have changed since
cannot be confirmed from here; add that to SPEC-QUESTIONS.md unless the
conductor can read Workshop's copies anonymously.

## 4. New libraries

| Library | Version | License | Reason |
|---|---|---|---|
| `libloading` | 0.8.9 (already in Cargo.lock, through the Harness client's tests) | ISC | Opens the downloaded whisper.cpp library at run time (the binding). Becomes a direct library of the gateway crate |
| axum's `ws` feature | axum 0.8.9 | MIT | The WebSocket upgrade (spec R-7 names `axum` "with `ws`"). It brings in the next four |
| `tokio-tungstenite` | 0.29 | MIT | WebSocket framing under axum. Also a test-only library of `gateway-conformance`, as the outside tests' WebSocket client (R-7 names it) |
| `tungstenite` | the version 0.29 asks for | MIT OR Apache-2.0 | With it |
| `sha1` | 0.10 | MIT OR Apache-2.0 | The WebSocket handshake's answer |
| `base64` | 0.22.1, a second copy beside 0.23.1 | MIT OR Apache-2.0 | axum's `ws` asks for 0.22 (`cargo deny` only warns on two versions) |
| `data-encoding`, and `digest`/`block-buffer` 0.10 if `sha1` brings them | as resolved | MIT; MIT OR Apache-2.0 | Indirect, with the above |

No license problem found; all are on CLAUDE.md's list. Versions marked "as
resolved" are from reading axum's own `Cargo.toml`; no build was run, so
20.10 confirms them with `cargo deny check` and names each in its summary.
**Not added:** `hound` (only whole-file transcription and old tests used
it), `utoipa`, `anyhow`, `tempfile`, `tower`, `tokio-util` (already in the
tree indirectly, but its cancellation token is replaced by this repo's stop
watch and "cancelled" closures). Already here and used: `base64` 0.23,
`futures-util`, `thiserror`, `sha2`, `serde`, `serde_json`, `tokio`,
`tracing`, `zip`.

**Not Rust libraries, for LEGAL-LIST.md:** whisper.cpp (MIT), the Silero
voice-activity model (MIT) and the whisper models are fetched at run time.
The CUDA runtime zips also carry NVIDIA's own library files (NVIDIA's
license), as llama.cpp's CUDA builds already do (S-13.17).

## 5. Differences between the old code and the spec

The documents win; none of these is chosen by a builder. Each is a question
in section 7 or a note for SPEC-QUESTIONS.md.

- **D1 A profile with only an interim model.** Old: the live connection
  answers 503 for good, because a session needs a final model
  (`stt/api/src/realtime/route.rs` lines 185 to 191;
  `stt/backend-whisper/src/model.rs` lines 100 to 103). S-23.3: allowed, and
  the interim model then also does the final pass.
- **D2 The model list.** Old: lists the interim model, the final model and a
  third name, `realtime-transcribe`, and fails the load when a speech model
  is itself named that (`stt/api/src/model.rs` lines 79 to 88;
  `artifacts.rs` lines 84 to 92). S-9.3, S-23.3: the speech models' entries;
  no third name, no reserved name.
- **D3 Without a key.** Old: a program on this computer may open the live
  connection with no key under loopback trust (`route.rs` line 167;
  `app/tests/it/realtime_stt/authentication.rs` lines 82 to 90). S-3.2's
  list of keyless routes does not have it, so here it needs the key or the
  sign-in cookie.
- **D4 Which websites.** Old: any `localhost` page may open it, on any port,
  and a refusal is a bare 403 (`authentication.rs` lines 28 to 55). S-23.1
  names three forms on this computer; S-3.18 as built lets through only the
  Gateway's own address (plus the allow-list and the public address) and
  answers 403 `origin_not_allowed` with a message.
- **D5 `audio_queue_lag`.** Old: sent when 8 cancelled interim passes are
  still unfinished at a `clear` or `commit`; never on an append, and nothing
  measures 2 seconds (`realtime/session.rs` lines 88 to 91,
  `session/items.rs` lines 24 to 27, `route-errors.rs` lines 55 to 60).
  S-23.10: on an append when the waiting audio is more than 2 seconds behind.
- **D6 Refusals S-23.10 does not list, or lists differently.** Old sends
  `input_audio_buffer_empty` for a commit with nothing appended
  (`route-errors.rs` lines 61 to 66), where S-23.10's row gives
  `audio_too_short`; `invalid_frame` for a binary frame (`route.rs` lines
  309 to 321); `invalid_field` for a field of the wrong kind
  (`wire/client.rs` lines 65 and 107); and, when the Gateway itself cannot
  go on, an `internal_error` event followed by closing the connection with
  code 1011 (`route.rs` lines 284 to 299).
- **D7 `event_id` in an error.** Old (and Workshop's own fixture,
  `invalid-sequences.json` line 58): `"event_id": null` when the refused
  event's id was not a string. S-23.10: the id is carried "when that was a
  string".
- **D8 Splitting, finer than S-23.7 says.** Old also closes a stretch after
  0.2 seconds of silence when the text so far ends a sentence or the speech
  ran under 1 second, and its boundary is every 10.016 seconds
  (`segment/endpoint.rs` lines 24 to 59). S-23.7 says only "after 2 seconds
  of silence" and "every 10 seconds".
- **D9 The `auto` choice.** Old: on Windows a `CUDA_VISIBLE_DEVICES` that
  starts with a `GPU-` or `MIG-` name counts as hiding every card, and every
  card must be of a listed kind
  (`local/src/artifacts/assets/whisper_auto.rs` lines 10 to 40). S-23.4
  (D-121): names count on every system; it does not say whether one
  unsuitable card among several rules CUDA out.
- **D10 The runtime's checksum.** Old: each zip's SHA-256 is written in the
  code (`whisper_rows.rs`). S-23.4, R-52: "checked against the SHA-256
  GitHub publishes"; R-53: "fetched by their addresses only".
- **D12 Message size.** Old uses the WebSocket library's default (16 MiB
  per frame), so an append over the 15 MiB limit (about 20 MiB as text) drops
  the connection instead of getting S-23.10's `audio_append_too_large`.
- **Kept as they are, spec silent (proposed decisions, easy to change):** a
  client that does not read for 500 ms is dropped (`route.rs` line 36); the
  speech engine gets 120 seconds to start (`engine/src/policy.rs` line 8);
  whisper's log lines go to the Gateway's log; the load's progress texts are
  reworded in this repo's style.

## 6. Milestones, in build order

Each is built test-first, tests named by spec ID, inside tests plus outside
tests (`gateway-conformance`, stand-ins only) where the ID is visible from
outside, ends with every finishing check passing and a "Done" section here,
and is reviewed by a fresh helper (also for unnecessary code). A ported part
not yet called by anything carries one
`#[expect(dead_code, reason = "used from milestone 20.N")]` on its module,
which the milestone that uses it removes. Every old file opened is reported
for OLD-GATEWAY-READS.md. No test uses the microphone, plays sound or
downloads real speech files, except 20.13.

### 20.1, feature 32: settings in effect, status, model list, the route's refusals
Needs no speech runtime. All fresh.
- `settings/speech.rs`: `[stt]` values and the running profile's speech
  models (name, role, source, pin), in `Settings`; `start_up_models` keeps
  leaving speech models out of the local loads.
- The `speech` area's skeleton: `Speech` in `Gate` with `configured`,
  `ready`, `gpu`, "loading"; `speech` in `/admin/status` (S-23.6), the
  `endpoints` list per question 8; `/v1/models` and status `models` take
  ready speech ids from it (none yet; S-9.3, C-5.1, C-5.2).
- `GET /v1/realtime` registered (`Access::KeyOrCookie`, question 3), with its
  document: query check ported from `stt/api/src/realtime/query.rs`; bare 400
  for a wrong query, bare 503 otherwise (S-23.1). `<cache_dir>/whisper.cpp`
  added to `Places::all()`.
- Tests: s23_1 query table (missing, repeated, malformed, extra, wrong
  value); s23_1 503 with no speech model and before ready; s3_18 another
  website's `Origin` is refused before the route (WHAT-TO-STEAL item 1); 401
  without the key; s23_6 the `speech` object for a profile with and without
  speech models; s9_3 no speech model listed before ready; s2_9 a changed
  `[stt]` answers `restart_required`. Route lists: `try-it-guard.test.ts`,
  `tests/access.rs`, `cargo xtask docs`.
- Leaves: everything that needs files or an engine.

### 20.2, feature 32 (page): the sketch of speech models in Profiles
A sketch helper; touches only `sketches/`. Done early so your answer can
arrive during the port. Not in your mock and left out of the approved
Profiles sketch on purpose (decision 538; `sketches/profiles.html` says
"speech models wait for feature 32"):
- the "speech" tag beside a speech model on a profile card (S-20.22);
- speech models in the Edit and New panel's tick list, each with its role
  (interim or final), and how the rule shows (at most one of each; a final
  needs an interim), including the hint for `runvil-gateway#29` (which one
  can be unticked first) and the staged refusal's plain message;
- the new words under the tick list (today's say "Speech models come with
  dictation (feature 32)").
No screen exists or is asked for to add or edit `[[stt_model]]` entries or
`[stt]` (routes only). Add the three items to
`sketches/MISSING-FROM-MOCK.md`, whose line for 32 says "nothing new".

### 20.3, feature 32: which runtime build (S-23.4, second point)
Needs no speech runtime.
- `speech/files/builds.rs`: the seven builds (name, address, SHA-256 pin,
  library file name), ported from `whisper_rows.rs`; only 64-bit.
- `speech/files/choice.rs`, fresh from S-23.4: `cpu` and `cuda` taken as
  asked; `auto` with `nvidia-smi` (reusing `system::nvidia`; new questions
  for the driver version and card identifiers), driver 580 (Windows) or 570
  (Linux), Windows card kinds 8.6, 8.9, 12.0, 12.1, Linux's GCC 12 check,
  `CUDA_VISIBLE_DEVICES` by number, `GPU-` name or its unique start, `MIG-`
  slice, empty, `-1`, a name no card has; one build elsewhere; the six
  processor features with the failure message naming the build and what is
  missing.
- Tests (inside, table per R-37; outside with `fake-gpu-tool` once 20.6
  exists): s23_4 each rule; **`runvil-gateway#21`**:
  `s23_4_a_computer_without_an_nvidia_card_gets_the_cpu_build` (the issue's
  address in a comment).
- Leaves: downloading. Linux and macOS rows are tested as data only.

### 20.4, feature 32: port the binding and the engine
- From `stt/whisper-ffi/src/*` to `speech/whisper/`; from
  `stt/engine/src/*` to `speech/engine/`, with the trimmed scripted decoder,
  factory and detector as test helpers; `stt/engine/tests/engine_contract.rs`
  as inside tests. Add `libloading`.
- Tests: the C layout checks (sizes and offsets, compile-time), the log
  bridge, parameters, error texts, worker queues (8 jobs, overload, cancel,
  shutdown), start-up deadline; named s23_5 / s23_7.
- Left out here: tests that need a real runtime (20.13); parking scenarios.
- Leaves: nothing calls it yet (`expect(dead_code)`).

### 20.5, feature 32: port the whisper back end and the runtime holder; the stand-in
- From `stt/backend-whisper/src/*` to `speech/backend/` (decoders, profiles,
  prompt and vocabulary fitting with its warning, S-23.2; the guard; Silero;
  word times). From `stt/api/src/generation*.rs` and `admission.rs` to
  `speech/runtime*.rs`, `admission.rs`, trimmed. Progress goes to this
  repo's `Progress`.
- Fresh: `speech/stand_in.rs` (debug builds only; question 9); the
  interim-only rule per question 1.
- Tests: guard, profile, prompt, words (pure parts); admission counts and
  shutdown; the stand-in's script; s23_2 a too-long vocabulary is cut with a
  warning (as far as it can be shown without a real model: the cut itself
  needs whisper's word counts, so the real check covers the rest).
- Leaves: wiring.

### 20.6, feature 32: getting the files and loading at start
Fresh, on this repo's downloads. After this, a Gateway with the stand-in
reports speech ready.
- `speech/files.rs` (S-23.4): the runtime zip by its address (through
  `link::fetch_address`, so tests use the stand-in), checked against its pin,
  unpacked with `llama::unpack` into `<cache_dir>/whisper.cpp/b4938-<build>`,
  reused when already there and checked, removed on a mismatch; the
  voice-activity model and the speech models through `link::ensure`; a link
  with no pin checked against Hugging Face's published SHA-256 when it is a
  Hugging Face address, else refused with
  `stt_model "<name>": an https source needs a sha256 pin`; a file on this
  computer used in place, checked against its pin; nothing into the Hugging
  Face cache.
- `speech/load.rs` (S-23.5, C-2.3, S-1.2): started once serving, beside the
  local models, in `spawn_blocking` where it waits; busy in the progress
  summary; never retried; a failure logged at error level naming the step
  (opening the program's files, getting the speech runtime, getting the named
  speech model, loading the speech engine); explicit `cuda` that cannot
  start gives S-23.4's message; a stop cancels downloads at the next chunk
  and the next start resumes; the stop ends the engine within S-1.24's
  limits.
- Now true: `speech.ready` and `gpu`, the endpoints row's `ready` and
  `provisioning`, speech models in `/v1/models` and status `models`.
- Tests, outside with the stand-in, fake Hugging Face and `fake-gpu-tool`:
  c2_3 discovery file within 2 s while speech files are held back; s23_4
  each file fetched, checked, reused on the next start, a wrong checksum
  removed and speech unavailable; which zip `auto` asks for; s23_5 failure
  per step in the log and the Gateway stays up; a stop during the download
  and the resume; s23_5 switching profile or applying `[stt]` loads nothing;
  s9_3_c5_1 the entries' exact keys, c5_2 the list still passes the Harness
  client; s23_6 before, during and after; s1_2 speech beside a local model's
  download (first half of **`runvil-workshop#16`**). The fake that serves
  links may need the release path
  (`/cppalliance/runvil-gateway/releases/download/...`); add only that.
- Leaves: S-23.5's command queue part (S-18.36).

### 20.7, feature 32: port audio, splitting and the text logic
- From `stt/api/src/audio.rs`, `guidance.rs`, `segment*`, and the parts of
  `take/` that need no engine: `pcm.rs`, `text.rs`, `agreement*.rs`,
  `interim.rs`, `live_prefix.rs`, `window.rs`, `window/*`.
- Tests ported with them, named s23_7: base64 and the odd byte, 24 to 16 kHz,
  15 MiB, 100 ms, 30 s kept audio with the retained and requested numbers,
  2 s silence, 250 ms clicks, -60 dBFS, half-second pieces, 10 s boundaries
  with 8 s overlap, agreement never shrinking.
- Leaves: nothing calls it yet (`expect(dead_code)`).

### 20.8, feature 32: port a take's state and the accurate passes
- From `take.rs`, `take/state.rs`, `state/reconcile.rs`, `final_decode.rs`,
  `final_outcome.rs`, `finalization.rs`, `finalization/retry.rs`, with their
  tests; the trimmed session and replay helpers from
  `stt/api/src/test_fixtures/`; `stt/api/tests/it/replay.rs`,
  `replay/repeats.rs`, `realtime_forced_windows.rs` and the 11 scripted
  replay fixtures with their saved results (the proof that the ported logic
  gives the same text as Vinnie's).
- Left out: `hour.rs`, metrics, real-runtime captures and their JSON.
- Leaves: the session.

### 20.9, feature 32: port the live connection's events
- From `stt/api/src/realtime/wire*` to `speech/realtime/wire/`; the five
  fixture files copied once;
  `stt/api/tests/it/realtime_fixtures*` and `wire/tests.rs` as inside tests.
- Tests: c9_2 every client event of `client-events.json` is read; c9_3 every
  server event has exactly its keys (compared with `server-events.json` and
  `effective-sessions.json`); s23_10 one test per table row that is decided
  by reading the event alone (R-37), from `invalid-sequences.json`, with
  type, code, `param`, message and `event_id`.
- Leaves: rows that need a session's state.

### 20.10, feature 32: the session, the route and the outside tests
The first build you can try with Workshop.
- From `stt/api/src/realtime/` session, input, item, registry,
  result_mailbox, `route-errors.rs` and the socket loop of `route.rs`, with
  their tests and `stt/api/tests/it/realtime_session*`. axum's `ws` turned
  on; the message limit of D12; the upgrade served through the registry's
  handler; the speech stop ends open sessions (S-1.24).
- Fresh: the answers to questions 3 to 6 as decided.
- Tests, outside, with `tokio-tungstenite` as the client and the stand-in:
  c9_1 `session.created` first, with the key and with the cookie;
  s3_18_s23_1 another website cannot open it, and this computer's own
  address can; c9_2_c9_3 every sequence of `valid-sequences.json` replayed
  and every event the Gateway sends checked for exact keys; s23_10 the
  remaining rows (lag, 30 s, 100 ms, odd byte, 4 items, failed accurate
  pass) and the two failures of the Gateway's own; s23_7 a ninth session
  gets bare 429 and a place frees when one closes; s23_1 the hypothesis
  event only when asked; s1_24 a stop ends a session within 10 s;
  **`runvil-workshop#16`** `s23_5_dictation_works_while_a_model_downloads`.
- Checks: `cargo deny check` (new libraries), `cargo xtask docs`, the route
  lists.

### 20.11, feature 37 (for 32): `/admin/stt-models` (E-1.13)
Behind the scenes. Copy `settings/resources/online_models.rs` on the shared
engine `named.rs`.
- `GET`, `POST /admin/stt-models`; `GET`, `PUT`, `PATCH`,
  `DELETE /admin/stt-models?name=`; 409 `stt_model_exists`, 404
  `stt_model_not_found`; `pending` and `running`; revision, dry run, the
  problem list; a delete also takes the entry out of every profile and
  answers the profiles changed; secrets: none; takes effect at the next
  start.
- Tests e1_13 (and e1_1, e1_2, e1_4, e1_5, e1_6 for these routes), inside
  and outside; **`runvil-gateway#29`**:
  `e1_13_s23_3_removing_the_interim_model_a_final_needs_is_refused_in_plain_words`
  (a 422 with S-23.3's message, never a raw error), and removing the final
  one first works.

### 20.12, features 32 and 35 (page): the Engines note; Secrets renamed "API Keys"; speech models in Profiles
The first sprint-20 milestone that changes the page.
- **Engines note (your decision 623, no sketch needed):** on Settings >
  Engines, below llama.cpp, a short note listing the engines planned for
  later (SGLang, vLLM, AMD's NPU engine) with a line saying they are coming
  in a later version, in the current look (`web/src/parts/llama-cpp`,
  `web/src/screens/settings`). A unit test for its words and a browser test
  title (`s22_25_...` or the ID the conductor picks, in a browser and in
  Workshop's panel), written, not run by the helper.
- **Settings > Secrets becomes "API Keys" (your decision 624, 2026-11-29;
  no sketch needed).** Only the name changes; the screen is otherwise as it
  is, Security's named keys keep their name, and the routes
  (`/admin/secrets`, E-1.14) and code names (`parts/secrets`,
  `services/secrets.ts`, CSS classes) stay.
  - *Visible words to change (all there are today):* the Settings side-list
    item, `label: "Secrets"` in `web/src/parts/secrets/register.ts` line 13;
    the screen's heading, `"Secrets"` in `web/src/parts/secrets/draw.ts`
    line 242. Checked and found with nothing to change: Security's words
    (`web/src/parts/security/words.ts`) never say "Secrets"; Remote's
    "＋ Add API key" link is not built yet (only comments in
    `web/src/screens/remote/view.ts` and `draw-panel.ts` name Secrets), and
    when it is built it leads to the new address; no message the Gateway
    itself sends names the screen.
  - *The address: recommended `#/settings/api-keys`* (the part's `key` in
    `register.ts` is the address's last piece), as decision 622 moved
    General to `#/settings/general`. Nothing outside the page links to
    `#/settings/secrets` (no Rust code, no other screen), so nothing else
    needs changing; whether the old address still opens the screen follows
    what was done for decision 622. One thing for builders to keep apart:
    `/admin/api-keys` and `api-keys.toml` are Security's named keys, not
    this screen; say so in a comment at the part's `key`.
  - *The demo:* `sketches/gateway-demo.html` is built from the page, so it
    is rebuilt and then says "API Keys"; `sketches/demo/README.md` line 10
    lists the sections by name and is updated. The older approved sketches
    (`settings-secrets-security.html` and the others that say "Secrets") are
    records of what you approved and are left as they are.
  - *Browser tests that read the old word or address* (changed with it; the
    conductor runs them): `web/tests/secrets.spec.ts` (lines 147, 151, 152,
    226, 242), `security.spec.ts` (261, 263), `demo.spec.ts` (54, 59, 72),
    `caches.spec.ts` (153), `llama-cpp.spec.ts` (221). No unit test reads
    the word; one is added for the label and heading, with a browser test
    title for the side-list item, the heading and the address.
  - The spec still calls the screen "Secrets" (S-20.7, S-20.23): the
    conductor records decision 624 and adds a line to SPEC-QUESTIONS.md.
- **Profiles (S-20.22), only the parts you approved in 20.2:** the "speech"
  tag, speech models in the tick list from `GET /admin/stt-models` or
  `/admin/config`, the rule's hint (`runvil-gateway#29`'s page half), the
  new words. `web/src/screens/profiles` (`view.ts`, `edits.ts`,
  `draw-panel.ts`, `controller.ts`), unit tests beside them, browser test
  titles in `web/tests/profiles.spec.ts`. If the sketch is not approved yet,
  this milestone builds the Engines note and the "API Keys" rename, and
  Profiles waits.
- Checks: `npm run typecheck`, `npm run test:unit`, `npm run build`,
  `cargo xtask web-check`. The conductor runs the browser tests.

### 20.13, feature 32: the real-speech check, and wrap-up
Run alone, never beside the quick suite; only when the conductor says.
- **Files (about 0.63 GB plus the runtime zip; far under 3 GB; needs 5 GB
  free; a temporary folder, deleted and checked gone):**
  `whisper-b4938-windows-x86_64.zip` (the CPU build; its size is read from
  the server before fetching), `ggml-base.en.bin` (about 148 MB),
  `ggml-small.en.bin` (about 488 MB), `ggml-silero-v6.2.0.bin` (885,098
  bytes), each from the address S-23.3/S-23.4 gives and checked against its
  pin. The conductor fetches them by hand (question 7), as the real
  llama-server and model are provided today (R-47).
- **Sound without a microphone.** The R-95 folder holds no recording: only a
  7-sample PCM list (`fixtures/audio/pcm16le-24khz.json`) and scripted
  text. The old workflow names the recording Vinnie's tests use:
  whisper.cpp's own sample `jfk.wav` (11 seconds, 16 kHz, public domain
  speech), `https://raw.githubusercontent.com/ggml-org/whisper.cpp/b4938/samples/jfk.wav`,
  SHA-256 `59dfb9a4acb36fe2a2affc14bacbee2920ff435cb13cc314a08c13f66ba7860e`
  (question 7). The test reads the WAV itself (no library), turns it into
  24 kHz and sends it as 100 ms appends.
- **The test** (`gateway-conformance`, a `real` module, skipped unless
  `RUNVIL_GATEWAY_TEST_SPEECH_FILES` names the folder): the debug-built
  Gateway with the real pins and the real binding (no stand-in variable),
  `whisper_backend = "cpu"`, the runtime zip and voice-activity file served
  from a loopback stand-in, the two models given as files on this computer
  with their pins; speech becomes ready; `speech.gpu` false; a session with
  the hypothesis event gets growing text and a `completed` transcript
  holding "ask not what your country can do for you"; `usage.seconds` about
  11; a long `[stt] vocabulary` is cut with the warning; a 30-second single
  append does not stall `/health` for long (the one-thread risk, section 7).
  A second short real test loads the binding alone (system information,
  layout).
- **Wrap-up:** not-yet-built.txt lines (section 1), ISSUES-SURVEY.md rows
  for the three bugs, HANDOFF.md, the "later" list (the left-out old parts
  worth keeping in mind), LEGAL-LIST.md note, the summary with "Waiting for
  you".

## 7. Risks, and what needs the owner

**Risks.**
- Size: about 26,000 lines move in (half of them tests). Each port
  milestone is mostly copying, but 20.7, 20.8 and 20.10 are the largest and
  may each need a second builder turn.
- One runtime thread: Vinnie's code runs speech detection and resampling
  inside the session's own task. On this Gateway's single thread a very
  large append could hold up other requests for up to about a second.
  Measured in 20.13; if it shows, appends are processed on a blocking thread
  (a later, small change).
- The Windows CUDA build is known to crash at a clean stop after falling
  back to the processor (a comment in `whisper_auto.rs`, whisper.cpp issue
  2373). `auto` avoids the case; an explicit `cuda` may meet it.
- Linux and macOS: the build table, the GCC 12 check and the library names
  are written but never run here.
- Test builds never fetch links from the internet (by design), so the real
  check serves real files from a stand-in; the real download from GitHub and
  Hugging Face is first exercised by the release build in your hands.
- Workshop's own fixture files may have moved on since the old copy.
- Several files this work touches are near 500 lines and will be split.
- The old code's Miri runs are not carried over; the binding's safety rests
  on the ported layout checks, the review and the real check.

**Waiting for you** (each with the recommendation):
1. A profile with only an interim speech model: the old code refuses
   dictation for good; the spec says it works, the interim model doing both
   jobs. Recommended: follow the spec the simple way, loading that model's
   file a second time for the accurate pass (it uses its memory twice).
2. The old Gateway lists a third speech name, `realtime-transcribe`, in the
   model list and refuses a speech model with that name; the spec lists only
   the profile's speech models. Recommended: follow the spec, unless
   Workshop's code is seen to look for that name (the conductor checks
   Workshop's code first).
3. Dictation without a key from a program on this computer: the old Gateway
   allows it; the spec's list of keyless routes does not. Recommended: the
   key (or the page's sign-in) is needed; Workshop always sends it.
4. Which web pages may open the live connection: the old Gateway lets any
   page on `localhost`, any port; this Gateway's cross-site rule lets only
   its own address (and sites you allow). Recommended: this Gateway's rule,
   unchanged, for this route too; Workshop is unaffected (its server sends
   no page address).
5. "Audio queue lag": the old code sends this error in a different
   situation (too many cancelled passes still unfinished, at a clear or a
   commit) and never measures the spec's 2 seconds. Recommended: keep
   Vinnie's behaviour now, record the mismatch in SPEC-QUESTIONS.md for the
   spec side, and build no new 2-second measure.
6. Refusals the spec's table lacks or names differently: a commit with
   nothing recorded (`input_audio_buffer_empty` in the old code,
   `audio_too_short` in the spec); a non-text frame; a field of the wrong
   kind; `"event_id": null` where the spec leaves the id out; the Gateway
   closing a session it cannot continue. Recommended: the spec's
   `audio_too_short` for the empty commit; Vinnie's answers for the cases
   the spec does not cover, since Workshop's own test files expect the
   `null`; all noted in SPEC-QUESTIONS.md.
7. The real-speech check: may the conductor fetch, once, into a temporary
   folder, the CPU speech program, the two recommended speech models, the
   voice-activity file (about 0.65 GB in all) and whisper.cpp's public
   sample recording `jfk.wav` (352 KB) from the whisper.cpp project?
   Recommended: yes; the recording is the one Vinnie's own tests use.
8. `/admin/status` has no `endpoints` list yet (it belongs to an earlier
   feature's leftovers), and dictation must add a row to it. Recommended:
   build the short list whole now (four rows), about 40 lines.
9. A test-only switch, ignored by the release build, that lets the quick
   tests use a scripted stand-in instead of real whisper
   (`RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN`). Recommended: yes; the other way
   needs a fake speech library with about 500 lines of low-level test code.

Smaller points settled by recommendation unless you say otherwise: the
runtime's checksums are the ones written in the code, as in the old Gateway
(they are the values GitHub publishes; no call to GitHub about the old
Gateway's repo), confirmed once in 20.13 (D10); the `auto` choice follows
the spec's wording on every system, and with several cards all visible ones
must be suitable (D9); Vinnie's finer splitting rules are kept (D8); the
WebSocket message limit is raised to 24 MiB so an over-size append gets its
error instead of a dropped connection (D12).

## Done: the sketch of speech models in Profiles (milestone 20.2)

Drawn first (the conductor's ruling on the order), 2026-11-29:
`sketches/profiles-speech.html`, in the approved Profiles sketch's look, with
nine cases to jump to: the "speech" tag on a card; the tick list with each
speech model's role in plain words; the hint when the fast model is unticked
while an accurate one is ticked (`runvil-gateway#29`); a fast model alone;
an accurate one with no fast one; a second fast one; saved and waiting for
Apply; the Gateway's own refusal; no speech models. **The owner approved it as drawn
(2026-11-29, decision 626)**, its four recommendations with it (HANDOFF.md
lists them), so 20.12 builds the Profiles part. `sketches/MISSING-FROM-MOCK.md` has
the three page parts. No Gateway code changed. Sprint 20 was then paused by
the owner (weekly usage); 20.1 is next.

## Done: settings in effect, status, model list, the route's refusals (milestone 20.1)

Built 2026-11-29, test-first; nothing from later milestones. What the
Gateway now does:
- Reads `[stt]` (window, interval, vocabulary, which runtime build) and every
  `[[stt_model]]` (name, role, source, pin) into the settings in effect, and
  knows the speech models of the profile chosen at start; the start-up local
  loads still leave speech models out (`settings/speech.rs`).
- Has the new `speech` area's beginning: `Speech` in the Gateway's shared
  state (set up, ready, on a graphics card, loading). Nothing loads speech
  yet, so it is never ready.
- `/admin/status` now has `speech` (S-23.6) and the whole `endpoints` list:
  chat completions, embeddings, rerank and live transcription (S-10.24,
  ruling 8). `/v1/models` and the status `models` list the speech models once
  ready, each with exactly `id`, `object` and `kind: "transcription"` (none
  yet), leaving out a speech name another entry already has (S-9.4), and
  `GET /v1/models/{id}` finds a ready one by its exact name (S-9.6).
- `GET /v1/realtime` is signed up (key or the page's sign-in, ruling 3; another
  website refused, S-3.18), with its document: a query other than exactly
  `intent=transcription` gets a bare 400 (check ported from Vinnie's
  `query.rs`), anything else a bare 503 (S-23.1).
- `<cache_dir>/whisper.cpp` is a place the test safeguard checks.
- An applied change to `[stt]` or `[[stt_model]]` answers `restart_required`
  and loads nothing (S-2.9, S-23.5).

Files: new `speech.rs`, `speech/routes.rs`, `speech/realtime.rs`,
`speech/realtime/query.rs`, `settings/speech.rs` (with their tests), and
`gateway-conformance/tests/speech.rs`; changed `settings.rs`, `http/gate.rs`,
`progress/routes.rs` (and its example), `llama/models/list.rs`,
`llama/models/routes.rs`, `llama/models/one.rs`, `startup.rs`,
`startup/services.rs`, `startup/places.rs`, `startup/places/files.rs`, the
route and place lists in tests, `config/apply.rs` (outside), the Try it guard,
`docs/openapi.json`, `web/src/types`, `not-yet-built.txt` (S-23.1 and S-23.6
now "partly built"; `endpoints` and `speech` gone from S-10.24's line).

Left: everything that needs files or an engine (20.3 on). `GET
/v1/models/{id}` calls a speech model not ready yet unknown (404 "does not
exist") rather than "not ready"; a loading local model
counts for its row by its entry's `kind` only (S-9.16's file rules are read
by the load).

## Done: which runtime build (milestone 20.3)

Built 2026-11-29, test-first. Nothing downloads yet. The Gateway now has:
- The seven speech runtime builds (`speech/files/builds.rs`): each with its
  name, address, SHA-256 pin and library file name. The pins are copied
  from Vinnie's `whisper_rows.rs` (D10). Only 64-bit builds.
- The choice of build (`speech/files/choice.rs`, written fresh from S-23.4).
  `cpu` and `cuda` are taken as asked. `auto` takes the CUDA build only when
  `nvidia-smi` lists a card that `CUDA_VISIBLE_DEVICES` leaves visible and
  every visible card suits it (D9). Suiting means a driver of 580 or newer
  (Windows) or 570 or newer (Linux); on Windows, card kind 8.6, 8.9, 12.0 or
  12.1; on Linux, GCC 12's C++ runtime. `CUDA_VISIBLE_DEVICES` can name cards
  by number, `GPU-` name, unique start or `MIG-` slice. The list ends at the
  first entry that names no card, as CUDA reads it (the conductor's ruling).
  So an empty value, `-1` or a name no card has hides every card. macOS and Linux ARM have one build
  each. Any other system gets a refusal. A processor missing any of the six
  features gets a refusal naming the build and the features.
- Two new `nvidia-smi` questions in `system/nvidia.rs`: each card's id, its
  driver and its kind (`--query-gpu=uuid,driver_version,compute_cap`), and
  the MIG slices (`-L`, asked only when `CUDA_VISIBLE_DEVICES` names one).

Files: new `speech/files.rs`, `speech/files/builds.rs`,
`speech/files/choice.rs` and their tests. Changed: `speech.rs` (`mod files`,
dead until 20.6), `system/nvidia.rs` and its tests, `not-yet-built.txt`
(S-23.4 now "partly built").

Left for 20.6: downloading, checking and unpacking into
`<cache_dir>/whisper.cpp/b4938-<build>`; the D-121 message when an explicit
`cuda` cannot start; outside tests with `fake-gpu-tool`. The Linux and macOS
parts are tested only with made-up inputs.

## Done: the binding and the engine (milestone 20.4)

Built 2026-11-29, test-first; nothing calls it yet (`expect(dead_code)`
until 20.5). The Gateway now has, ported from Vinnie's code:
- `speech/whisper/` (the binding): opens the downloaded whisper.cpp library
  with `libloading` (on Windows its own libraries are looked for only beside
  it and in System32), finds every function it needs or refuses the file,
  loads a speech model, runs a decoding pass with its settings and abort
  flag, reads segments, tokens and token times, runs the Silero detector
  one 32 ms chunk at a time on the processor, and sends whisper's own log
  lines into the Gateway's log (target `whisper_cpp`; the detector's lines
  on every chunk drop to trace). All `unsafe` is here, under one
  `#![expect(unsafe_code)]` in `speech/whisper.rs`, every block with its
  SAFETY note; the binding's rules (from `whisper-ffi/AGENTS.md`) are in
  that file's notes; the C layout (sizes and offsets, b4938, 64-bit) is
  checked at compile time.
- `speech/engine/` (the engine): two worker threads, interim and final,
  each owning its decoder, at most 8 waiting passes each (the next is
  refused), a cancelled pass skipped, 2 minutes for both models to load, a
  shutdown that waits for a running pass, a drop that does not. `new` and
  `shutdown` block, so 20.6 calls them in `spawn_blocking`.

Files: new `speech/whisper.rs`, `speech/whisper/{raw,library,context,params,vad,log,error}.rs`,
`speech/engine.rs`, `speech/engine/{decoder,detector,error,policy,worker}.rs`,
`speech/engine/scripted.rs` (test helpers) and their tests; changed
`speech.rs`, `Cargo.toml` and `crates/gateway/Cargo.toml` (`libloading`
0.8.9, ISC), `Cargo.lock`, `not-yet-built.txt` (S-23.5 and S-23.7 now
"partly built"). The old `engine.rs` and `startup.rs` are merged into
`speech/engine.rs`, `translation.rs` into `engine/error.rs`.

Left out as unneeded (no later old file calls them): the model's own
settings (`ContextParams`, flash attention), three threshold setters, the
detector's many-chunk call and its public reset, the system line as text,
automatic language detection (English only), the start-up timeout
classifier, the test-only "stuck role" constructor, the separate
start-up-cleanup and many-shutdown-failures errors, the scripted helpers'
parking controls. Left for 20.13: every test needing a real runtime.

## Done: the whisper back end, the runtime holder and the stand-in (milestone 20.5)

Built 2026-11-29, test-first. Nothing calls it yet (marked unused until
20.6). The Gateway now has, ported from Vinnie's code:
- `speech/backend.rs` and `speech/backend/`: the whisper decoders, one per
  role. Each reads its model file once, showing "Reading the fast speech
  model (42%)" in the progress summary ("fast" and "accurate", the
  Profiles sketch's words) while the load still holds it. It then
  loads the model and runs one discarded warm-up pass. Also here: each role's
  settings (`profile`); the prompt (`prompt`), where the `[stt] vocabulary`
  is cut to the model's prompt room with a warning in the log, once per
  role for the runtime's life (S-23.2); the
  guard against invented interim text (`guard`); the Silero detector
  (`silero`); and word end times (`words`). An interim-only profile loads the
  interim model's file again for the final pass (question 1), so every
  runtime has both workers; a factory now always gives a decoder, and the
  engine's "no final worker" case is gone.
- `speech/admission.rs`: counts open sessions and running passes. A stop
  refuses new ones, cancels the open ones and waits for them (S-1.24).
- `speech/runtime.rs` and `runtime/lease.rs`: the one published runtime
  (workers, vocabulary, voice-activity model, admission) and a session's
  borrow of it. A second publication is refused (its workers stopped).
  The stop waits for sessions and passes, then joins the workers.
- `speech/stand_in.rs` (fresh, question 9): reads the test-only switch
  `RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN` (two pins), only in a debug build; a
  release build ignores it (tested as with the link-origin switch).
  `stand_in/scripted.rs`, debug builds only, has the scripted decoder. Its
  model file is a JSON script: words (one more per second heard), an optional
  delay (ended early when the pass is cancelled) and an optional failure.
  It also has a loudness detector, reusing `EnergyDetector`, which is now
  in debug builds only (it was tests only).

Files: new `speech/{backend,admission,runtime,stand_in}.rs`,
`speech/backend/{guard,profile,prompt,silero,warm_up,words}.rs`,
`speech/runtime/lease.rs`, `speech/stand_in/scripted.rs`, and their test
files. Changed: `speech.rs`, `speech/engine.rs`, `engine/{decoder,worker,detector,scripted}.rs`
and the engine tests (a factory always gives a decoder; `EnergyDetector`
for debug builds; the scripted helpers shared), and
`speech/whisper.rs` and `whisper/log.rs` (the log capture shared with the
speech tests).

Left out as unneeded: the scripted publish variants, lookup of a model by
name, the runtime's own status and model list (`Speech` has both), the
"load only once" claim (20.6's start-up runs the load once), the cancelled
publish clean-up (20.6 has the stop), the "skip warm-up" test switch, and
the prompt tests that need a real model (20.13), the admission's "is open"
question, the lease's "has a final pass", and the factory's own graphics-card
flag (20.6 asks the library). Left for 20.6: building
and publishing the runtime at start, with the stand-in in test builds.

## Done: getting the files and loading at start (milestone 20.6)

Built 2026-11-29, test-first. What the Gateway now does:
- Once it is answering, when the profile chosen at start names speech
  models, a speech load runs beside the start-up local models (S-1.2,
  C-2.3, S-23.5). It fetches the speech runtime's zip only from its
  build's own address, checks it against the zip's pin, and unpacks it
  into `<cache_dir>/whisper.cpp/b4938-<build>`. Then it gets the
  voice-activity model and each speech model, and starts the speech engine
  (S-23.4).
- The runtime folder is checked first. When it has the mark naming the
  build's pin (written last, after a whole unpack) and the library at its
  root, it is used and nothing is fetched. Otherwise the zip is fetched
  through the existing pinned-link download into
  `<cache_dir>/whisper.cpp/.runvil-links/<16 hex>/`: resumed, retried and
  checked against its pin. It is then unpacked into the emptied folder,
  the mark is written, and the zip is deleted (review ruling).
- A Hugging Face link with no pin is checked against Hugging Face's own
  SHA-256. Any other unpinned link is refused with
  `stt_model "<name>": an https source needs a sha256 pin`. A file on this
  computer is used where it is, checked against its pin. Nothing goes into
  the Hugging Face cache.
- A failure is logged at error level as `speech failed to load while
  <step>: <reason>`, and it is never retried. The four steps are opening
  the program's files, getting the speech runtime, getting the speech model
  "<name>", and loading the speech engine. An explicit `cuda` engine
  failure gives D-121's message. The Gateway keeps serving.
- While it runs, the progress summary shows "Getting / Downloading the
  speech runtime", "the voice-activity model", "the fast/accurate speech
  model", then "Starting the speech engine". At the end it clears only its
  own text, matched by its own prefixes. A local model's download (when
  it fails or is cancelled) and its load now clear only their own texts
  too, so speech's text survives them (S-1.2, review ruling).
- `speech.ready` and `gpu`, the live-transcription row, and the speech
  models in `/v1/models` and the status `models` now follow the load.
- A stop cancels the downloads at their next chunk; the `.part` file
  stays, so the next start resumes. The stop ends the published engine,
  waiting up to the stop's 10 seconds, at the same time as the model
  servers stop (S-1.24). A load that ends after a stop never makes speech
  ready; its engine is ended.
- The job runs on a named thread of its own, its downloads on that
  thread's own runtime, not in `spawn_blocking`. So the one runtime thread
  never waits, and an engine stuck while starting cannot hold up the exit
  (the conductor agreed).
- Test builds with the stand-in switch check the stand-in pins and run the
  stand-in engine. Its `gpu` is true when the chosen build is a CUDA or
  Metal one.
- Also fixed: llama.cpp's automatic install now clears only its own
  progress text (decision 195). It used to wipe the speech load's text.

Files: new `speech/load.rs`, `speech/load-tests.rs` and
`speech/files-tests.rs`. Changed `speech/files.rs` (the fetching and
unpacking), `speech.rs` (the setup, the runtime, the stop; dead-code marks
only where the sessions still need the code), `speech/stand_in.rs`,
`startup.rs`, `startup/services.rs`, `startup/stop.rs`, `llama.rs`,
`llama/load.rs` and `download.rs` (with `download-tests.rs`).
Fake Hugging Face: serves `<org>/<repo>/releases/download/<tag>/<name>`
(`gateway-fakes/src/hf/server.rs`, `hf.rs`, new `tests/hf_release.rs`).
Outside: new `gateway-conformance/tests/speech/{kit,load,failures}.rs`;
in `tests/speech.rs`, the status test waits for the quick failed load.
`not-yet-built.txt`: S-9.3, S-23.3, S-23.6 and C-2.3 are gone. S-1.2,
S-23.2, S-23.4, S-23.5, C-5.1 and C-5.2 are shortened.

Left: the sessions (20.7 to 20.10); S-23.5's command queue (S-18.36).
The library is expected at the zip's root (each build's library name);
only 20.13's real run checks that. On C-2.3: the plan's "2 s" was the
spec's test idea. The contract is Workshop's 30 s, and the test checks
that limit. The runtime's download is held throughout, which proves
publication waits for nothing of speech. A 2 s check failed once (2.8 s,
with the other 12 speech tests starting Gateways at once).

## Done: audio, splitting and the text logic (milestone 20.7)

Built 2026-11-29, test-first (the ported tests failed to build before their
code came in). Nothing calls it yet (marked unused until 20.8; the audio and
the prompt terms until 20.10). Ported from Vinnie's code, the Gateway now has:
- `speech/audio.rs`: base64 PCM16 at 24 kHz, the odd byte kept for the next
  append, turned into 16 kHz, the 15 MiB append limit, the 30-second limit
  (with the retained and requested milliseconds), the 100 ms commit minimum.
- `speech/guidance.rs`: the session prompt's terms, up to the glossary's
  room (it reuses the back end's 800-character limit, now shared).
- `speech/segment.rs`, `segment/{boundary,endpoint}.rs`: splitting at
  silences: 2 seconds of silence (0.2 s after a finished sentence or a burst
  under 1 s, D8), clicks under 250 ms dropped, a short stretch reaching the
  half-second final window, a boundary every 10.016 s whose next pass
  repeats the 8 seconds before it. The -60 dBFS silence was already ported
  (`EnginePolicy::is_silence`); its test now checks both sides of it.
- `speech/take.rs` and `take/{pcm,text,interim,live_prefix,window,agreement}`,
  `take/agreement/{final_overlap,projection}.rs`, `take/window/{echo,evidence}.rs`:
  the take's kept audio and its 30-second limit, the interim text in
  finalized, agreed and tentative parts (agreed text never shrinks), the
  echo cut and the alignment of overlapping passes.

Panics replaced (reachable paths unchanged): the resampler's phase `match`
with an `unreachable!` arm is an `if` on phases 0 and 2 (phase 1 emits
nothing, as before); `RollingPcm::end` saturates instead of an
`unreachable!` on a length that always fits; `copy_range` refuses a range
outside the kept audio with the 30-second error instead of `panic!` (callers
never ask for one); a forced boundary's overlap start saturates instead of
an `unreachable!` (a stride is always longer than its overlap); the seven
`debug_assert!`s are gone (they checked only for debug builds).

Left out as unneeded: the resampler's position helpers and their test, the
segmenter's speech record and its test, `snapshot_from`, the budget probe,
`retained_samples`, `retained_hypothesis_count`, `set_consumed_for_test`
(all for Vinnie's hour run and fixtures). Moved to 20.8 (they need the take):
`Take::interim_window` with `InterimAudioWindow` and its five tests, and the
window test that needs the final outcomes. The agreement's re-exports for
20.8 are marked unused. 142 tests ported, all named `s23_7_`.

Files: new `speech/{audio,guidance,segment,take}.rs` with
`audio-tests.rs`, `guidance-tests.rs`, `segment-tests.rs`,
`segment/{boundary,endpoint,endpoint-tests,pause-tests}.rs`, and under
`speech/take/`: `pcm.rs`, `pcm-tests.rs`, `text.rs`, `interim.rs`,
`live_prefix.rs`, `window.rs`, `window-tests.rs`,
`window/{echo,evidence,commit-tests,live_prefix-tests}.rs`, `agreement.rs`,
`agreement/{final_overlap,final_overlap-tests,projection}.rs`. Changed:
`speech.rs` (the modules; the other unused marks now say 20.10),
`backend.rs` and `backend/prompt.rs` (the shared prompt limit),
`engine-tests.rs`, `not-yet-built.txt` (S-23.7's line).

## Done: a take's state and the accurate passes (milestone 20.8)

Built 2026-11-29, test-first (the ported tests failed to build before
their code came in). Nothing calls it yet (the take and the splitting are
marked unused until 20.10). Ported from Vinnie's code, the Gateway now has:
- `speech/take.rs`: the take itself. It opens its own Silero detector from
  the runtime (a detector that does not open is logged and the take does
  not start; one that fails mid-take fails the take and keeps the text
  finalized before). It hands each closed stretch to the accurate passes,
  gives the interim window (`interim_window`, moved here from 20.7) and the
  interim snapshot, and completes the text at commit.
- `take/state.rs` and `state/reconcile.rs`: the settled text, the first
  failure, and how accurate results are merged: a forced 10-second window
  waits for the next one and their 8-second overlap is lined up (or
  estimated, logged as a warning); a natural stretch rewrites the interim
  text it replaces and keeps up to 5 shown words after it; skipped ranges
  take the accepted interim text that covers them.
- `take/final_decode.rs`, `final_outcome.rs`: the accurate pass over one
  range (skipped under half a second, with no speech heard, or silent) and
  the completion's assembly.
- `take/finalization.rs`, `finalization/retry.rs`: the take's accurate-pass
  task, at most 4 closed stretches queued; more are held in order, and
  when the 30-second limit would refuse new audio the oldest held stretch
  is released, its accepted interim text becoming final.

Panics replaced: the two "ordered range must remain resident" panics (a
closed range's audio no longer held, which never happens since ranges come
in audio order) now log an error and end the accurate-pass task, as the
panic did; the take then reports "final transcription pipeline exited" at
commit, as before. The `debug_assert!` on the forced flush is gone: that
flush always succeeded, so its never-used failure (`OutcomeCapacity`) went
too. The runtime always has a final worker (20.5), so the decode no longer
returns "no worker" and `WorkerUnavailable` went.

Moved to 20.10 (conductor's ruling: they drive a whole session and its
hypothesis event): the replay and session helpers from
`stt/api/src/test_fixtures/` (`replay.rs`, `replay-script.rs`,
`session.rs`, `segment.rs`, the root's session fixture),
`tests/it/replay.rs`, `replay/repeats.rs`, `realtime_forced_windows.rs`,
and the 9 `scripted-*` replay fixtures with their saved results. The 2
`jfk-native*` captures stay out, with `metrics.json` and `baseline.json`.

Left out as unneeded: the take's metrics, `uncommitted_snapshot`,
`speech_runs`, the budget probe (all for Vinnie's hour run and fixtures);
the test that a runtime whose detector does not open is refused (20.5 has
it). 85 tests, all named `s23_7_`.

Files: new `speech/take-tests.rs`, and under `speech/take/`: `state.rs`,
`state-tests.rs`, `state/{reconcile,alignment-tests,adversaries-tests,live_prefix-tests,rewrite-tests}.rs`,
`final_decode.rs`, `final_outcome.rs`, `finalization.rs`,
`finalization-tests.rs`, `finalization/{retry,release-tests,short-tests,speech-tests}.rs`,
`detector-tests.rs`, `interim-tests.rs`. Changed: `speech/take.rs`,
`take/interim.rs`, `take/agreement.rs` (marks removed),
`take/window-tests.rs` (the moved window test), `speech/segment.rs` (a
test-only setter), `speech.rs` (marks now say 20.10),
`not-yet-built.txt` (S-23.7's line).

## Done: the live connection's events (milestone 20.9)

Built 2026-11-29, test-first (the ported tests failed to build before
their code came in). Nothing calls it yet (marked unused until 20.10).
Ported from Vinnie's code, the Gateway now has, in
`speech/realtime/wire.rs` and `wire/{client,vocabulary,server,server_events}.rs`:
- Reading a client event (C-9.2), read whole before anything changes, and
  every refusal S-23.10's table decides from the event alone, with its
  type, code, `param`, message and the refused event's `event_id`
  (`null` when it was not a non-empty string; an empty `""` is refused
  too, the conductor's ruling). A field of the wrong kind is
  `invalid_field` (decision 625, question 6).
- The session's settings (`EffectiveSession`: new, apply an update, prompt,
  hypothesis wanted) and every server event of C-9.3, written with
  exactly its keys; the `error` event; the session, event and item ids
  (plain counters per session, each kind apart). A failure not tied to an
  item, and a session the Gateway ends, send S-23.10's fixed
  `internal_error` "Transcription failed" (review fix; Vinnie named the
  cause).
- A failed item has S-23.10's fixed text with no `: <cause>` (the
  conductor's ruling; Vinnie added the cause), and a failed accurate pass
  before the commit is a `failed` event with `precommit_transcription_failed`,
  as Workshop's own file expects. 20.10 sends these from the result
  mailbox.

Workshop's five test files are kept once, in
`crates/gateway-conformance/tests/speech/fixtures/realtime/`; the inside
tests read them from there.

Left out as unneeded: reading server events back and its checks (only
Vinnie's tests did), the `error` server event as a type, the null
wrappers (`()` writes `null`), reading an update a second time (the
session applies the update it read), the id counter for tests, the
fixture-folder and Base64-count checks of the fixture tests. The
hypothesis choice is a yes/no instead of a two-value type. Moved to 20.10
(they need a session): the Base64, 15 MiB, lag, 30-second, precommit and
commit rows, and replaying `valid-sequences.json`.

Tests: 36 (24 `s23_10_`, 2 `c9_2_`, 10 `c9_3_`): one per read-alone row
of S-23.10's table (22), plus `invalid_field` and an update refused whole. Files: new `speech/realtime/wire.rs`, under
`speech/realtime/wire/`: `client.rs`, `client-tests.rs`, `vocabulary.rs`,
`server.rs`, `server-tests.rs`, `keys-tests.rs`, `server_events.rs`,
`fixture-tests.rs`; the five fixture files. Changed: `speech/realtime.rs`,
`take/interim.rs` (a test-only snapshot helper for the wire's tests),
`not-yet-built.txt` (S-23.10, C-9.2, C-9.3 partly built).

## Done: the session and the route, part A (milestone 20.10)

Built 2026-11-29 (inside tests; the outside tests are part B). Ported from
Vinnie's code, the Gateway now has:
- `GET /v1/realtime?intent=transcription` upgrades to a live session once
  speech is ready (C-9.1). Before that, in order: the query's bare 400,
  speech not set up or not ready a bare 503, a request that is not an
  upgrade a bare 400 (review fix), 8 sessions open a bare 429 (S-23.1,
  S-23.7). Messages may reach
  24 MiB (D12). axum's `ws` feature is on.
- The session (`speech/realtime/session.rs`, `session/{state,items,events}.rs`,
  `input.rs`, `item.rs`, `result_mailbox.rs`, `registry.rs`, `errors.rs`,
  `socket.rs`): `session.created` first, the client events of C-9.2, the
  interim passes every `interval_ms` (hypothesis only when asked, a plain
  client's deltas holding back two agreed words), 4 committed items at
  once, items' results as they finish, every S-23.10 refusal with the
  answers ruled (empty commit `audio_too_short`; Vinnie's `audio_queue_lag`
  at 8 unfinished cancelled passes; `invalid_frame`; a session the Gateway
  cannot continue gets `internal_error` then close 1011).
- An append runs in `spawn_blocking` (decoding, resampling, the detector,
  and opening the take's detector on the first append), so a large append
  never holds the one runtime thread; the socket waits for it.
- The stop (S-1.24): the stop sequence's first step now ends every open
  session at once (`Speech::end_sessions`, which also tells the speech load
  to stop), since upgraded connections are not counted by the connection
  drain; the speech stop then waits for them as before.
- A closed session keeps its place until its passes have ended.
- Replays: Vinnie's 9 `scripted-*` takes run through a whole session and
  match their saved results unchanged (`speech/realtime/replay/fixtures/`).

Also fixed: the scripted test decoder kept each request, so a forced
window's audio was never handed back and its take waited for ever; it now
keeps a copy. `TokenSpan`'s unused re-export went; `Take::record_failure`,
one constant and `DecodeOutput::new` are now test or debug only; every
milestone `expect(dead_code)` in `speech` is gone (one stays, with its
reason, on a committed item's take, kept only so its passes can run).

Files: new under `speech/realtime/`: `errors.rs`, `input.rs`, `item.rs`,
`registry.rs`, `result_mailbox.rs`, `session.rs`, `socket.rs`, `replay.rs`,
`replay/script.rs`, `session/{state,items,events,fixture}.rs`, tests
`errors-tests.rs`, `registry-tests.rs`, `session-tests.rs`, `replay-tests.rs`,
`replay/repeats-tests.rs`, `session/{events,gated,items,forced}-tests.rs`, the
18 replay fixture files. Changed: `Cargo.toml`, `Cargo.lock`, `speech.rs`,
`speech/{routes,runtime,take,whisper,realtime}.rs`, `realtime/wire.rs`,
`engine/{decoder,scripted}.rs`, `take/agreement/projection.rs`,
`startup/stop.rs`, `load-tests.rs`, `routes-tests.rs`, `docs/openapi.json`,
`not-yet-built.txt`.

Left out as unneeded: Vinnie's test-only route switches (blocked sends,
forced failures; the stand-in's script makes failures), the registry's
clean-up signal and failure count, the input's fixed format fields, the
fixture wrapper types and their error type, the metrics and baseline
comparison, the hour tests, and the tests needing the scripted decoder's
parking or overload controls (20.4 left those out): slow and overloaded
interim passes, cancelled waits kept for retry, history-sensitive and
blocked forced windows, a full final queue (20.8's tests cover it).

Left for part B: the outside tests (c9_1, s3_18_s23_1, c9_2_c9_3, s23_10,
s23_7, s23_1, s1_24, runvil-workshop#16) with `tokio-tungstenite`.


## Done: review fixes and the outside tests, part B (milestone 20.10)

Review fixes (conductor's rulings): every request that is not a WebSocket
upgrade is a bare 400; a stop sends each open session a close with code
1001 (within the 500 ms send limit) before dropping it, still at once; an
append whose task fails ends the session with `internal_error` and a
close with 1011. A session's runtime is no longer optional (tests get a
scripted one), so the no-runtime branches and `GenerationUnavailable`
went; epoch and revision counters wrap or saturate instead of failing
(`EpochExhausted` went); pings are answered by the WebSocket library.
The 10 ms poll stays: landed accurate text has no handle to await (it
changes the take's state), so only polling keeps the behaviour.

Outside tests (`gateway-conformance/tests/speech/{live,session,sequences}.rs`,
one more in `failures.rs`), on the built Gateway with the stand-in runtime:
the real handshake with the key and with the page's sign-in, 401 with
neither, another website 403 `origin_not_allowed` (C-9.1, S-3.18); the
hypothesis event only when asked (S-23.1); the ninth session's bare 429
and a place freeing when one closes (S-23.7); a stop closing a session
with 1001 within 10 s (S-1.24); a failed pass as the fixed
`internal_error`, the session going on; an append over 15 MiB answered
`audio_append_too_large` within the 24 MiB limit; every sequence of
Workshop's `valid-sequences.json` replayed with exact keys (three
Gateways: normal, failing accurate model, slow accurate model), and every
row of `invalid-sequences.json` but `excessive_queue_lag` answered with
its error, the session going on (C-9.2, C-9.3, S-23.10); a failed item's
`transcription_failed`; and runvil-workshop#16: dictation works while a
start-up model downloads (S-23.5). Inside only: the 1011 close (nothing
from outside reaches it) and `audio_queue_lag` (Vinnie's measure cannot
be reached from outside in time).

Libraries: `tokio-tungstenite` 0.29 is now also a test-only library of
`gateway-conformance` (with `futures-util` and `base64`, already in the
tree) and of the gateway crate (the inside 1011 test).
`not-yet-built.txt`: S-23.1, S-23.2, S-23.7, C-9.1, C-9.2 and C-9.3 are
gone; S-23.10 keeps only the `audio_queue_lag` measure (question 5).

## Done: `/admin/stt-models` (milestone 20.11, feature 37 for 32)

Built 2026-11-29, test-first, behind the scenes (no page change). What the
Gateway now does:
- `GET /admin/stt-models` lists the `[[stt_model]]` entries with the
  revision (also in `ETag`) and `pending` for each; `?name=` reads one with
  `running` (E-1.13, E-1.1, E-1.6).
- `POST`, `PUT`, `PATCH` and `DELETE` (`?name=`) stage changes through the
  same checks and staging code as every settings write (S-2.33), with the
  revision checks, the dry run and the problem list (E-1.2, E-1.4, E-1.5).
  409 `stt_model_exists` for a name any model entry has, 404
  `stt_model_not_found`; no renaming. No field is a secret. A change takes
  effect at the next start (S-2.9).
- `DELETE` also takes the entry out of every profile's `models` and answers
  `{"staged", "revision", "removed": {"stt_model", "profiles"}}`.
  Removing the interim model a profile's final one needs is refused with a
  422 in S-23.3's own words (runvil-gateway#29); removing the final one
  first works.

Files: new `settings/resources/stt_models.rs`, `stt_models/routes.rs`,
`stt_models-tests.rs`, nine examples in `settings/examples/`, and
`gateway-conformance/tests/config/stt_models.rs`; changed
`settings/resources.rs`, `local_models.rs` (its profile clean-up is now the
shared `drop_from_profiles`), `http-routes-tests.rs`, the outside security
lists (`security.rs`'s list of changing routes moved to
`security/changing.rs` to stay under 500 lines; `security/cross_site.rs`),
`docs/openapi.json`, `web/src/types`, the Try it guard (131 routes),
`not-yet-built.txt` (E-1.1, E-1.2, E-1.4, E-1.6 and E-1.13 gone; E-1.5
keeps only its other routes).

Left: nothing for E-1.13. Seen while testing: a bad `role` also brings the
schema's "role is missing" as a second problem (the settings check drops
the bad key, then finds it missing). This happens to every required key
of any list, not only here, so it was left alone.

## Done: the Engines note, "API Keys" and speech models in Profiles (milestone 20.12, features 32 and 35, the page)

Built 2026-11-29, test-first (each new unit test seen failing first). What
the Gateway's page now does:
- **Engines (decision 623):** below llama.cpp, the note "More engines are
  planned: SGLang, vLLM and AMD's NPU engine. They are coming in a later
  version." (S-22.25).
- **API Keys (decision 624):** Settings' side list and the screen's heading
  say "API Keys", at `#/settings/api-keys`. As decision 622 did for General,
  the old address is not kept: `#/settings/secrets` is now an unknown address
  and opens the Local page (S-20.7). Routes (`/admin/secrets`), code names
  and CSS classes are unchanged; a comment at the part's `key` says
  `/admin/api-keys` is Security's named keys, not this screen. The demo is
  rebuilt; `sketches/demo/README.md` says "API Keys". Older sketches are
  left as they are.
- **Profiles (S-20.22, S-23.3; the approved sketch, decision 626):** a
  speech model on a card is tagged "speech". The tick list has the
  `[[stt_model]]` entries (read from `/admin/config`, or the staged settings,
  as the local models; no new call) under the local ones, under "Speech
  models, for dictation" and its line, each with "Fast: types while you
  speak" (", and corrects afterwards too" when it is alone) or "Accurate:
  corrects afterwards", the file's `interim`/`final` small beside, and no
  order number; accurate ones greyed until a fast one is ticked. The tick
  rule: an accurate one with no fast one ticks nothing and says why;
  a second fast (or accurate) one takes the other's place, with a line
  saying so; unticking the fast one while an accurate one is ticked is not
  taken, the line names the one to untick first and that row is outlined
  (runvil-gateway#29). Under the list: "Changes to speech models take
  effect the next time the Gateway starts." With no speech models, the
  speech part and that sentence are not drawn. A 422 shows as before.

Files: `web/src/parts/llama-cpp/` (`words.ts`, `draw.ts`, `llama.css`,
`words.test.ts`), `web/src/parts/secrets/` (`words.ts`, `register.ts`,
`draw.ts`, `words.test.ts`), `web/src/services/profiles.ts` (+ test),
`web/src/screens/profiles/` (`edits.ts`, `view.ts`, `controller.ts`,
`draw.ts`, `draw-panel.ts`, `profiles.css`, three tests), `web/dist`, the
demo and its README. Browser tests written, not run: new titles in
`profiles.spec.ts` (`s20_22_s23_3_speech_models_tag_ticks_and_hints_…`, both
modes), `llama-cpp.spec.ts` (`s22_25_the_engines_note_…`, both modes) and
`secrets.spec.ts` (`s20_23_d624_the_api_keys_side_list_item_heading_and_address`);
the old word or address changed in `secrets.spec.ts`, `security.spec.ts`,
`demo.spec.ts`, `caches.spec.ts`, `llama-cpp.spec.ts`; `profiles.spec.ts`'s
existing test also checks the no-speech panel.

Left: the conductor runs the browser tests. No Rust changed.

## Done: the real-speech check (milestone 20.13)

Built 2026-11-29. Two real tests, skipped unless
`RUNVIL_GATEWAY_TEST_SPEECH_FILES` names the folder with the speech files.
They run only in the real suite (`cargo nextest run --profile real`), one
at a time; the quick suite leaves them out (a module named `real`).
- Outside (`gateway-conformance/tests/speech/real.rs`,
  `s23_2_s23_4_s23_5_s23_6_s23_7_c9_1_c9_3_real_speech_on_the_processor_transcribes_jfk`):
  the debug-built Gateway with the real pins and the real binding (no
  stand-in switch), `whisper_backend = "cpu"`, a 300-term vocabulary. The
  fake Hugging Face serves the real runtime zip and voice-activity file
  through the link stand-in, and the two recommended models are files on
  this computer with S-23.3's pins. The test reads `jfk.wav` itself, turns
  16 kHz into 24 kHz and sends 100 ms appends at the pace of speech, with
  the hypothesis event asked for.
  Run on 2026-11-29: speech ready after 13 s, `gpu` false; 14 growing
  hypotheses; `completed`: "And so, my fellow Americans, ask not. What
  your country can do for you. Ask what you can do for your country.";
  `usage.seconds` 11; the log's `WARN [stt] vocabulary cut to fit the
  speech model's prompt room kept=53 dropped=247`; the worst `/health` time
  around one 30-second append was 3.2 ms (limit 1 s), so the one-thread
  risk does not show (20.10 already runs appends on a blocking thread).
- Inside (`speech/whisper/real-tests.rs`,
  `s23_4_s23_5_the_processor_build_opens_reports_no_graphics_card_and_matches_the_layout`):
  the processor build unpacked into the test's folder opens, takes the log
  bridge, reports no graphics card, and whisper's own defaults read back
  through the pinned layout ("en", no prompt, no abort callback, 0.2
  temperature step; seen: 4 threads, best of 5, voice-activity detector on
  4 threads with no graphics card).

Seen in the run: two interim texts showed a vocabulary term
("Runvil053") that was not spoken; the accurate text did not. The
made-up terms invite it; real names may not.

Files: new `gateway-conformance/tests/speech/real.rs`,
`gateway/src/speech/whisper/real-tests.rs`; changed `tests/speech.rs`
(the module), `tests/speech/kit.rs` (two repo constants shared),
`speech/whisper.rs` (the module), `speech/whisper-tests.rs` (its note).
Left: the wrap-up (not-yet-built.txt, ISSUES-SURVEY.md, HANDOFF.md, the
"later" list, LEGAL-LIST.md, the summary) for the conductor.
