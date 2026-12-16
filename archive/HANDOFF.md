# Handoff: sprint 24 (matching the old Gateway) is finished; sprint 25 (graphics cards and memory) is next, in a fresh session (written 2026-12-04)

Read CLAUDE.md first. **Sprint 24 is finished**: milestones 24.1 to 24.21,
each reviewed by a fresh helper, fixed, and pushed with every check passing
(SPRINT-24-BUILDS.md; plans PLAN-24-LOADING.md, PLAN-24-EMBEDDINGS.md,
PLAN-24-REQUESTS.md, PLAN-24-QUEUE.md, PLAN-24-GATEWAY-SCREEN.md).

## Quick fixes before sprint 25 (the owner, 2026-12-04)

- **Sprint 25 waits:** Vinnie and Andrew are testing, and the owner may ask
  for more quick fixes first. Start sprint 25 only when the owner says so.
- **Done: the .tar.gz fix** (commit aa0993b, LINUX-TARGZ-FIX.md): the
  automatic llama.cpp install now unpacks Linux `.tar.gz` builds with the
  same checks as `.zip` (checksum first, every name and link checked
  before anything is written; links become copies). New libraries `tar`
  and `flate2` (MIT/Apache-2.0). Reviewed, fixed, every check passed,
  pushed, release build made. The Unix-only tests (exec bits) can't run
  here; Andrew's Linux run is the real check.
- **Linux (the owner's decision, in CLAUDE.md):** Andrew is porting the
  Gateway to Linux on his own branch, and his sessions may do Linux work.

## Next: sprint 25, graphics cards and memory (feature 13), in a fresh session

- **The plan is PLAN-25-CARDS.md. Nothing of it is built.** The owner may
  have Fable review it first; start building only when the owner says so.
- **Order change (the owner, 2026-12-04): 25.0, the out-of-memory retry,
  comes first** (the plan's "Order change" note at the top of its
  milestones). Why: on 2026-12-04 a real load of Qwen3-4B (40k context) ran
  out of graphics memory on this laptop's Intel Arc 140V, which shares the
  laptop's 16 GB; it loaded once the owner closed some programs.
- **Reviewed by Fable (2026-12-04); the plan file was changed** (its "What
  the review changed" list). Order of work: 25.0, 25.2 (with a small real
  check of the Vulkan reading straight after), 25.3 to 25.8, 25.1, 25.10.
  25.9 is a "can wait" list. Answered by the owner: a helper may read
  `ggml-backend.h` (in CLAUDE.md), and the hidden probe mode is fine.
- **Also answered (the owner, 2026-12-04, yes to all three):** the six
  small extras wait with the planner (25.9, b to g); the helper may also
  read `ggml-vulkan.h` if `ggml-backend.h` is not enough (in CLAUDE.md);
  25.1 is built after 25.8. New SPEC-QUESTIONS rows 91 and 92. **Only the
  owner's go-ahead to start building is still open.**
- **The Workshop try (WORKSHOP-TRY.md) at the end of the sprint**, steps in
  full, File Explorer opened on the swap file.

## Done in sprint 24

- **24.1:** the three realistic test templates written fresh (a second
  attempt; the first still followed Qwen's and Llama's structure).
- **24.2 to 24.8, loading and unloading (feature 11):** full
  `/admin/status`; making room; a request loading the model it names (with
  keep-alives when streamed); `/admin/validate-model`; idle unload with
  saved conversations; the busy message as a stack of tasks (Workshop's bar
  can't stick); a real-model check.
- **24.9 to 24.13, embeddings and rerank (feature 21):** `/v1/embeddings`,
  the default embedding helper, choosing the embedding model,
  `/v1/rerank`; a real-model check.
- **24.14 to 24.18, request clean-up (feature 15):** checks before the
  model sees a chat, the body sent, control words, several answers per
  reply, clean-up on Messages and Responses.
- **24.19:** the command queue and its two cancel routes.
- **24.20:** Settings > Gateway with the Stop button, from the approved
  sketch.
- **24.21 (the owner's decision, beyond the spec):** a successful load
  clears that model's own red failure notice on the page.
- Spec-side questions: SPEC-QUESTIONS rows 86 to 90. One-off test failures
  in KNOWN-PROBLEMS.md. Decisions the conductor took are in each plan's
  Done notes.

## Done in sprint 23

- **23.1 (server, state ownership):** STATE-OWNERSHIP.md: each field of the
  shared hub (`Gate`) has one owner and says whether it takes effect at
  apply or at restart; every file written through `safe_write` has one
  writer and one lock. `cargo xtask tidy` / `cargo test -p xtask` check the
  tables against the code. **Risk 2 answered: no.** Apply writes the
  settings file under the edits lock and only reads `gateway.state.toml`;
  switching profiles writes or deletes only `gateway.state.toml`, under
  its own lock; both write whole then rename. No fix was needed.
- **23.2 (server, a bug the 23.1 review found):** an unloaded or evicted
  model's late clean-up could delete the chat template file a new start of
  the same model had just reused. Now each start owns the file and an old
  clean-up skips it; a failed write leaves the owner in place. Fixed
  test-first.
- **23.3 (page):** the one-way import check covers every import: anything
  not relative, not a package in web/package.json and not `node:` is
  refused.
- **23.4 (page):** Discover's failed-picture list moved into a service; a
  check refuses module-level `let`/`var` outside services (core's five,
  which core must keep since core may not use services, are on a short
  list with the reason).
- **23.5, 23.6 (page):** the services read replies by the field names of
  the types made from the Rust side (`loose<T>()` in services/fields.ts),
  keeping every value check; duplicate object helpers replaced by the
  shared ones; a check refuses hand-written reply shapes in services,
  screens and parts. The cloud model sheet and Hugging Face search replies
  are other services' shapes and stay read by hand (no check hit them).
- **23.7, 23.8 (page):** one shared clean-up helper (core/cleanup.ts,
  `makeCleanup`: each clean-up once, last first, a failing one logged and
  not stopping the rest); the screens and parts use it; a check refuses
  page-wide listeners, timers and store watches in screens and parts
  outside the helper, with 7 kept lines (each matched once, a stale one
  reported).

**Chat templates (the owner's read-only check, 2026-12-01):** the Gateway
ships no chat template and has none for Gemma. Only tests hold template
text. Three "realistic" test templates in
`crates/gateway/src/llama/template_check/limits-tests.rs` (written in
13.3, no source recorded) closely follow real models' templates: TOOLS
like Qwen3's (Apache-2.0), HEADERS like Meta's Llama 3.1 (its licence is
not on the allowed list), GENERATION like a common community one (source
unknown). **The owner's answer (2026-12-01): replace them** with
templates written fresh, of the same size and features, in sprint 24
(below).

**Sprint 24 is finished (2026-12-04, overnight): 24.1 to 24.20**
(SPRINT-24-BUILDS.md; plans PLAN-24-LOADING.md, PLAN-24-EMBEDDINGS.md,
PLAN-24-REQUESTS.md, PLAN-24-QUEUE.md, PLAN-24-GATEWAY-SCREEN.md). Next:
the owner's Workshop try (WORKSHOP-TRY.md), then **sprint 25, graphics
cards (feature 13): PLAN-25-CARDS.md is written, NOT built** (the owner's
order: Fable may review it first). Its questions for the owner: (1) may a
helper read llama.cpp's public `ggml-backend.h`, and may the program run a
hidden probe mode with `libloading`? (2) 10 milestones against the
roadmap's 4 to 6. New folders `llama/estimate/` and `llama/fit/` sit
inside the llama area (no approval needed).

**Feature 11, loading and unloading, is done (sprint 24, 2026-12-02,
milestones 24.2 to 24.8; the owner asked for it ahead of 24.1 and the
sketch): SPRINT-24-BUILDS.md, PLAN-24-LOADING.md.** Still in sprint 24, in
order: 24.1 (fresh test templates), the Settings > General sketch (the
owner approves it separately), 21 Embeddings and rerank, 15 Request
clean-up, the command queue's cancel routes, the General screen. Left from
feature 11: the restore of a saved conversation is not shown directly in a
real run (the file is used and removed); S-18.13's Hugging Face token for
request-started downloads; the card-based fit (feature 13).

**Next: sprint 24, matching the old Gateway** (ROADMAP-ORDER.md "Sprint
24"): first, milestone 24.1, replace the three test templates in
`limits-tests.rs` with ones written fresh (the owner, 2026-12-01): no
model's real template, from memory or anywhere else; the same size and
the same features each tests (tools and thinking, headers with macros and
dates, the generation block with a role check), so `s11_20_realistic_templates_pass`
still checks what it did; test-only, no Gateway change. Then the sketch of
Settings > General with the Stop button (update
`sketches/stop-button.html`), shown to the owner, who approves it
separately before that screen is built; then 11 Loading and unloading, the
rest; 21 Embeddings and rerank; 15 Request clean-up; the command queue's
two cancel routes (S-18.36); last the General screen. Then sprints 25 to
28 (the rest of the old Gateway's features), 29 and 30 (the spec's new
parts), 31 (Vinnie's extras). Linux: Andrew ports it on his own branch (the
owner, 2026-12-04); macOS and releases are still to be placed.

**Earlier sprints:** sprint 22 (installer, then the share kit: made
2026-11-30, `target\share\Runvil-Gateway-Share-Kit.zip`, not sent, the
owner's choice), sprint 21 (Gemini) and sprint 20 (dictation) are
described in SPRINT-22-BUILDS.md, SPRINT-21-BUILDS.md, SPRINT-20-BUILDS.md
and their plans. **Vinnie's files:** the copy in
`C:\Users\cleanroom\Documents\old-gateway-r95\` is kept (decision 631):
never delete it; the R-95 rules still apply (dictation only).

## How the conductor works (keep doing this)

- **Keep helper reports and messages short** (the owner, 2026-12-03), and
  give the owner every hand step in full, in one place.

- **The Workshop try (the owner, 2026-12-03):** at the end of every
  sprint, after the last push, send the owner WORKSHOP-TRY.md's steps in
  full, in one message, with File Explorer opened on the swap file
  (reveal_path); every step for the owner exact and in one place.
- **Order from 2026-12-03:** the rest of sprint 24 (24.1 templates, the
  General sketch, 21, 15, the cancel routes, the General screen), then
  sprint 25 graphics cards (13), 26 chat answers, 27 downloads, 28 on as
  before (ROADMAP-ORDER.md).

- **Helper rules:** `HELPER-RULES.md` in the repo root. Give every helper
  that file's path first. `push.sh` is in this session's scratchpad
  (`C:\Users\CLEANR~1\AppData\Local\Temp\claude\c1cf0170b4415f4d\de625138-9ccd-4b60-af4a-3ca5455910ac\scratchpad\`);
  if it is gone, write it again: `set -e`, `cd` to the repo, then in order
  `cargo clippy -p gateway --release --all-features -- -D warnings`,
  `git push origin main`, `cargo build --release --locked -p gateway --bin
  runvil-gateway`, each announced with an `=== <step> (<time>)` line, and
  a last `=== ALL-DONE`. It runs the pre-push hook (every check in
  CLAUDE.md). Run it in the background to a log; read its `=== `,
  `Summary [`, `  passed (`, `FAIL [`, `all checks` and `main -> main`
  lines.
- Helpers ran on Sonnet in sprint 23 (builders and reviewers); weekly
  usage stayed near 70% for the whole sprint.
- One builder at a time; it plans read-only while a push runs and builds
  on "push done"; a fresh reviewer (sonnet) per milestone, also for
  unnecessary code; fixes go back to the same builder; real-model checks
  run alone. The conductor runs the browser tests a builder names
  (`node test.ts --owner-approved tests/<file>.spec.ts` in `web/`).
- Also: `npm run test:unit` after any route change; keyless routes go in
  `tests/access.rs`'s `keyless` list; any loading or `llama/` change runs
  the whole `llama` and `models` conformance files; always `cargo test -p
  xtask` (browser test titles count for the spec-ID check: 20.12's push
  failed once on this).
- Workshop's code (cppalliance/runvil-workshop) is public: it can be read
  anonymously (a shallow clone into the scratchpad, deleted afterwards).
- Never run SWAP-IN-NEW-GATEWAY.cmd / SWITCH-BACK-GATEWAY.cmd, the release
  exe, the share kit's .cmd files, or the swap-installer program outside
  their tests. Making the zip (`cargo xtask share-kit`) is fine.

## Waiting for the owner

- (Settled 2026-12-03: the owner swaps the new Gateway in with
  SWAP-IN-NEW-GATEWAY.cmd for now; the Google Drive zip and
  GET-NEW-GATEWAY.cmd are on LATER.md to revisit. The stuck bar the owner
  saw was the speech load's "Starting the accurate speech model" in the
  old build; 24.7 fixed it.)

0. (Settled 2026-12-03: the owner's model not loading at start is the
   spec's behaviour, kept: Workshop's installer writes a "default" profile
   with the speech models only, /v1/models lists only loaded models (S-9.1,
   D-51) and load_on_request is off by default. The owner: "match the spec,
   in general, unless I specifically say otherwise". Nothing to build; the
   model loads at start once the "default" profile names it.)
0a. The extra "is it really our model server?" readiness check (24.3's
   finding; KNOWN-PROBLEMS.md's one-off test failure): recommended as a
   SPEC-QUESTIONS row first, not built.
1. Sprint 25's plan (PLAN-25-CARDS.md, reviewed by Fable 2026-12-04, its
   questions all answered): the owner's go-ahead to start building (waits
   while Vinnie and Andrew test; quick fixes may come first).
2. The Workshop try for sprint 24 (WORKSHOP-TRY.md), if not done yet.
3. Where macOS, releases and the last checks go (Linux: Andrew, on his
   own branch, the owner 2026-12-04).

Settled 2026-12-04: the Settings > Gateway sketch was approved as
recommended and built (24.20); a good load clears that model's failure
notice (24.21); 25.0, the out-of-memory retry, goes first in sprint 25.

Settled 2026-12-01: sprint 23 started early and finished the same day;
the three test templates are replaced in sprint 24 (24.1).
Settled 2026-11-30: the share kit is not sent.

Open for the spec side (no answer needed): SPEC-QUESTIONS rows 57 to 85.
To pass on: REPORT-TO-OTHERS.md row 5.
