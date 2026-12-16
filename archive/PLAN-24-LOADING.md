# Plan: feature 11, "Loading and unloading: the rest" (sprint 24, milestones 24.2 to 24.8)

Written 2026-12-02 by a planning helper, from the spec only (SPEC.md section 10,
S-9.20, S-9.21, S-1.2, S-1.3, C-5.1, C-5.2, C-7.2, C-7.4, C-2.2, DECISIONS.md D-51)
and this repo's code. 24.1 is another task. Nothing here is built yet.

## First, the picker question (settled with spec quotes)

**What `GET /v1/models` lists.** Only models that are `ready` (loaded, model
server answering). A downloaded model that is not loaded is NOT listed, and a
request that would load it (`load_on_request`) does not change that.
- S-9.1: "local models whose state is `ready` (S-10): loaded, with their model
  server running. Models that are `unloaded`, `downloading`, `loading` or
  `failed` (S-1.18) are not listed".
- C-5.1: "The list holds only models that can answer now." D-51 (owner's
  decision 8): "`/v1/models` lists only the models ready to answer now ...
  every model on the computer appears on the Settings page instead."
- S-9.6 agrees: a known model not in the list answers 404 "is not ready to
  answer now". The code already does exactly this (`llama/models/list.rs`).
- C-5.2: Workshop "shows the model picker only when at least one [chat model]
  exists". So an empty list means "no models found".

**So what makes the owner's Qwen3-4B Q4_K_M show up in Workshop's picker?** It
must be `ready`. The spec gives exactly three ways, and feature 11 adds none:
1. The start-up profile (S-1.2): "each local model named in the chosen
   profile's `models` list is loaded ... With no profile chosen, no model loads
   at start." The first-run file does this for the owner's very model: S-2.1/
   D-134 puts the starter `Qwen/Qwen3-4B-GGUF:Q4_K_M` first in profile
   `default`, and writes `gateway.state.toml` choosing `default` (built:
   `settings/first_run.rs`). It does not on a settings file made earlier,
   by hand, or with the profile unselected or without that model in it.
2. `POST /admin/load-model` (the Settings page's Load button): what the owner did.
3. Never by a request: S-10.2's load is for a caller that already names a
   model. A picker cannot name one it cannot see.

So nothing in the spec lets a downloaded, unloaded model appear. I cannot see
the owner's settings file, so the cause on that laptop is not known (no profile
chosen, `default` not naming the model, or the start-up load failing). Milestone
24.2 proves the first-run path from outside and makes the cause visible in
`/admin/status` (`profile`, `local_models[].state`, `error`). Question 1 below.

## What the Gateway will do when done (owner terms)

- A request that names a model that is not loaded loads it first (when
  `load_on_request` is on), waits for it, and is answered; many requests for
  the same model share one load.
- Several models can sit side by side up to `max_loaded_models`; loading one
  more gives way to the least recently used one that is idle. Never one that is
  answering. `co_residency` and "keep the others" work as far as graphics
  memory can be measured; the card part waits for feature 13.
- After the idle time, a model unloads by itself and its conversations are
  saved to disk, then put back at its next load (only with `load_on_request`
  on, as S-10.15 says). Leftover saves are cleared at start-up.
- `POST /admin/validate-model` says whether a model would load and which models
  it would push out, without doing it.
- `/admin/status` tells everything: each model's state, error, requests in
  progress, idle time, restarts, load progress, plus the queue, endpoints and
  limits. Workshop's status bar follows loads (`Starting NAME 40%`) and a fast
  burst of changes is merged into the newest one.
- A real model proves it all once at the end.

## Cross-cutting rules (every milestone)

- Test first, see it fail; test names start with the spec ID.
- Any change under `llama/` or loads: run the WHOLE conformance files `llama`
  and `models` (`crates/gateway-conformance/tests/llama.rs`, `models.rs`), plus
  `requests`, `routes`, `access`, `page`, `serving`, `config` where touched.
- Files near 500 lines: `llama/loads.rs` (448), `llama/models.rs` (492),
  `llama/models/list.rs` (500), `llama/server.rs` (470), `chat.rs` (468),
  `llama/manage/routes.rs` (446). New code goes into NEW files beside them
  (inside the same areas; no new top-level area, so no approval needed; I name
  each split in the milestone's note). Tests go in `-tests.rs` files.
- STATE-OWNERSHIP.md: no new `Gate` field is planned. The kept save, the idle
  watcher and the settings in effect live inside the existing `loads` field
  (owner `llama::loads`); update the "What it holds" and "When it changes"
  text of the `loads` row by hand. If a helper finds it needs a new field, it
  adds its Table A row first and runs `cargo test -p xtask`. The saved files in
  `runtime/llama-slots` are written by llama-server, not `safe_write`: no
  Table B row. Idle checks read settings from the apply's snapshot only, so
  the apply-versus-switch-profiles rule is not touched.
- A route's answer changes: run `cargo xtask docs`, web `npm run typecheck`,
  `npm run test:unit`; the new route `POST /admin/validate-model` needs its line
  in `web/tests/try-it-guard.test.ts` (key required, so not in the `keyless`
  list). Browser tests that read `/admin/status` or `/v1/models`: search
  `web/tests/` and name each file to the conductor (the helper does not run them).
- No page work until a sketch is approved (see "Page parts").

## Milestones, in order

### 24.2 (feature 11): Status in full, the settings read, and the picker proof
- **IDs:** S-10.24, S-10.25, S-10.1, S-3.11 (codes on `?model=`), C-7.2,
  S-2.23 (the `[local]` keys), S-1.3, S-1.17/S-1.18 (shown fields), S-1.2.
- **What:** `GET /admin/status` answers every field of S-10.24 (`config_generation`,
  `supervised`, `model_allowlist`, `local_children`, `vram_gb` (0 until
  feature 13 plans memory), `queue`, `endpoints`, `speech`, `version`,
  `local_models`, `loaded`, `max_loaded_models`, `co_residency`) and
  `?model=NAME` (404 `model_not_found`, 400 `model_not_local`). Each
  `local_models` entry has S-10.25's fields (`in_progress`, `idle_seconds`, `restarts`,
  `slots/running/waiting`, `reload_required`, `context`, `bytes_*`; fields of
  sections 12 to 15 stay `null`). The `[local]` keys `max_loaded_models`,
  `co_residency`, `load_on_request`, `idle_unload_seconds`,
  `idle_unload_save_slots`, `idle_unload_requested_only`, `pin_in_memory` are
  read into the loads' settings at start and at apply (read and shown only; they
  act from 24.3 on). Picker proof: first-run home, fake llama server, start,
  wait: the starter model is `ready`, listed in `/v1/models` with `context` and
  `thinking`, and `/admin/status` agrees; also with `profile` null: nothing loads,
  and `local_models[0].state` is `unloaded`. If the proof exposes a real defect in
  the start-up load, fix it test-first.
- **Main files:** `progress/routes.rs` (211 lines: split the status builder out),
  new `llama/models/status.rs`, `llama/loads/settings.rs`, `settings/apply/effects.rs`.
- **Tests inside:** one per new field; apply changes `max_loaded_models`. **Outside:**
  new `tests/models/status.rs` (every field, `?model=`, codes hidden from key
  holders S-3.9/S-3.11), `first_run` picker test in `tests/models/profiles.rs` or
  `workshop.rs`; the Harness client and `/v1/models` files unchanged and run whole.
- **Risks:** `/admin/status` is read by Workshop (`profile`, `progress`) and the page;
  existing keys must not change. Web `.spec.ts`/unit tests read it: name them.

### 24.3 (feature 11): Making room and several models side by side
- **IDs:** S-10.11, S-10.12 (steps 1 to 3 and the "cannot be measured" ends of
  4; 5 and 6 act once cards are measurable, feature 13), S-10.32, S-10.5
  (`keep_loaded`, `allow_partial_fit`, `evicted`), S-10.7/S-10.8 (busy models are
  never chosen), S-9.5 (the cap of the listed local models), S-10.13 (the
  helper flag: not counted, never evicted, tested inside; its own model comes
  with feature 21), S-2.23.
- **What:** `max_loaded_models` (default 1, 0 = no limit) is read instead of the
  built-in 1; room is made as S-10.11; `co_residency` `off`/`fit`/`always`
  with `keep_loaded` and `allow_partial_fit` on the load route (400 for a
  non-boolean); `evicted` in the answer; the start-up profile's loads never
  evict or refuse (S-10.32); 503 `model_busy` when every model is answering.
  `co_residency_refused` is built and tested inside now (a fake "no room"
  measure) and stays "partly built" for the card measure (S-10.28, feature 13).
- **Main files:** `llama/loads/room.rs` (37 lines now; grows) and a new
  `llama/loads/plan.rs` (a pure "what would a load unload" function, reused by 24.5),
  `llama/models/usage.rs` (468: split the candidate choice out).
- **Tests inside:** limits 0/1/2, least recently used, a busy model skipped,
  start-up exempt, helper not counted. **Outside:** extend `tests/models/loads.rs`
  family with new `tests/models/room.rs` (two fake models, eviction order,
  `evicted`, 503 `model_busy`, start-up profile of 2 with a limit of 1).
- **Risks:** one decision at a time across models (a lock already exists in
  `loads.rs`); races with an unload mid-load (S-10.9); `loads.rs` is 448 lines.

### 24.4 (feature 11): A request loads the model it names
- **IDs:** S-10.2, S-10.3, S-10.4 (the rest), S-10.9 (waiters start fresh),
  S-10.10 (waiters count), S-10.28 (request cases), S-4.10, S-4.11,
  S-1.19 (loads a request waited on), S-8.5 (load time counts against the
  first-word limit), S-2.23, S-5.1 (a request that fails its checks loads
  nothing).
- **What:** with `load_on_request` on, a chat (and the other model routes:
  `/tokenize`, `/detokenize`, `/props`, token count, completions, Anthropic,
  Responses) naming a model that is not ready loads it by the same steps as the
  load route, counted as `keep_loaded: true` (so it first makes room under
  `max_loaded_models`), waits, then is served; a streamed request gets the early
  stream with keep-alives. Many requests share one load and are counted as in
  progress while waiting; if it fails, each waiter tries a fresh load. With it
  off, S-10.3's three refusals (`model_loading`, `model_provisioning`,
  `model_not_loaded`) by what started the load: needs a "who started it"
  field (the `Whose` type exists; add start-up/route/request). Today
  `chat.rs` only answers `model_not_loaded`; a model whose server died
  already restarts (S-1.17, `loads/restart.rs`) and is the pattern to extend.
- **Main files:** new `chat/on_request.rs` (chat.rs is 468 lines), `llama/loads/restart.rs`
  (generalise "restart" to "start for a request"), `llama/models/usage.rs`.
- **Tests inside:** waiters share one load, fresh load after failure, abandoned
  caller leaves the load running, 5 refusal cases. **Outside:** new
  `tests/models/on_request.rs` (fake server with a slow start): first request pays,
  a second joins, a streamed request gets keep-alives, failure to all waiters,
  `model_not_loaded` with the setting off, 503 `Retry-After: 5`, Harness client
  reads 503 as overloaded. `tests/models/early.rs`, `restarts.rs` run whole.
- **Risks:** biggest milestone (may need two sessions: chat route first, then
  the other routes); request counting must end on drops (S-10.10 "sent or
  dropped"); interplay with the llama.cpp update gate (`loads/gate.rs`).

### 24.5 (feature 11): "Would it load?"
- **IDs:** S-9.20, S-9.21, S-3.4, S-3.9.
- **What:** `POST /admin/validate-model`: all of S-9.20's checks in order and
  S-9.21's answer: `valid`, `loaded`, `gguf`, `vision`, `embedding`,
  `native_context`, `layer_count`, `expert_layer_count`, `chat_template` (with
  `return_chat_template`), `quant`, `downloaded`, `would_unload`, `busy`.
  `fits` and `estimate` are `null` until feature 13's estimate exists (S-9.20
  says null only for a file not on disk, so S-9.21 stays "partly built" and
  gets a line in not-yet-built.txt). Uses 24.3's plan function; nothing is
  loaded, downloaded or unloaded.
- **Main files:** new `llama/loads/validate.rs`, reuse the model-info reader
  (S-9.16/S-9.17, built).
- **Tests inside:** every error code and order. **Outside:** `tests/models/validate.rs`
  including "nothing changed" (states and children before and after), keyless
  401, location codes.
- **Risks:** a new route: openapi, try-it-guard, Try it verdict; header reading
  must not load the file; `invalid_gpus`/`invalid_load_settings` reuse the
  load route's checks.

### 24.6 (feature 11): Idle unload and saved conversations
- **IDs:** S-10.14, S-10.15, S-10.16, S-10.17, S-10.18, S-10.19, S-10.20,
  S-10.21, S-10.8 (the delete rule), S-1.1 step 6 (leftover `resume-*.bin`
  deleted at start-up; LATER.md's item), S-19.38 (the kept save dropped by
  "clear"), S-2.9 (apply deletes the save by S-10.20's rule). S-10.31 stays
  on the "later" list (not built, as the spec says).
- **What:** a watcher checks every 15 s (every half of the idle time if shorter)
  and unloads idle ready models; idle time is 0 unless `load_on_request` is on
  and `pin_in_memory` is off (S-10.15); `idle_unload_requested_only` spares
  owner-loaded models (needs "what loaded it" from 24.4). Before unloading:
  the save's skip rules, size and disk checks (limit 10 GiB or
  `RUNVIL_SLOT_SAVE_MAX_BYTES`, free space + 1 GiB), `GET /slots`, one
  `POST /slots/<id>?action=save` per slot with the model server's key and a
  30 s limit, the "still idle" re-check, the kept-with fingerprint (file path,
  size, modified time, program, command line minus port). At the next load
  of that model the slots are restored before `ready`, then the files are
  deleted. One kept save at a time, deleted at every load and every unload route call.
  The log line `unloaded after <N> s idle`.
- **Main files:** new `llama/loads/idle.rs`, `llama/loads/saves.rs`,
  `llama/loads/save_check.rs` (size estimate via the built memory-formula pieces;
  S-12's full estimate is feature 13, so the size check uses what exists and
  is listed as "partly built" if it cannot be the full formula: ask the
  conductor, see question 3), `startup/` clean-up.
- **Tests inside:** the fake server's `/slots` answers (200 with `n_saved`, 0,
  non-JSON, timeout), the limit, the stop-when-used rule, the fingerprint
  mismatch, apply deleting. **Outside:** `tests/models/idle.rs` with a short
  idle (60 s is the lowest setting: use a test-only environment override
  only if the spec allows; otherwise drive the clock by the fake: see risk),
  and `tests/models/saves.rs`; leftover-file clean-up at start-up
  from outside (a `resume-x.bin` placed in the test home's `llama-slots` is gone).
- **Risks:** the 60-second minimum makes outside tests slow: the watcher needs
  a clock the tests can move inside; outside tests then check only what does not
  need the wait (the delete rules, start-up clean-up, `GET /slots` use at the
  forced path). The real check (24.8) covers the true wait once. A save racing with a
  new request (S-10.18's re-checks). Never a real `~/.runvil`.

### 24.7 (feature 11): Progress stream and load progress
- **IDs:** S-10.23, C-7.4, S-10.22 (the reset on an abandoned load), C-3.9
  (tray line, tested inside).
- **What:** `Starting NAME` / `Starting NAME NN%` while loading (fraction from
  S-10.22, whole percent rounded down, changes only when the percent does); with
  several things running (loads, downloads, applies) the text is the last
  started one; when the last ends, `busy` false and `text` `""`. The stream
  merges changes that arrive faster than the reader takes them into the newest
  (C-7.4; built inside, now proven from outside with a slow reader). The 22.5
  fix (a load clears its own text) stays covered. Abandoned load sets
  `bytes_loaded` back to 0.
- **Main files:** `progress.rs` (171), `llama/load.rs` (337), the shared own-text helper.
- **Tests inside:** stack of "last started wins". **Outside:** new
  `tests/models/progress.rs` or extend the existing progress file: event
  sequence with a fake slow start, a slow reader gets only the newest,
  Workshop's golden shape `{busy,text}` only.
- **Risks:** Workshop's bar must stop after every load (22.5): keep that test.

### 24.8 (feature 11): The real-model check
See next section. No code except the real test file `tests/models/real_loads.rs`
additions (and a new `real_on_request.rs` if the file would pass 500 lines).

## The real-model check (end of the feature, runs alone)

- **Proves:** with the real llama-server and a real GGUF: (1) the first-run
  home loads the starter model at start and `/v1/models` lists it with real
  `context` and `thinking` (the owner's picker case); (2) with
  `load_on_request` on, a request naming an unloaded model loads it and is
  answered; (3) two models side by side with `max_loaded_models = 2`, then a
  third gives way to the least recently used, with real `evicted`; (4) idle
  unload with real `POST /slots/<id>?action=save`, a restore at the next load,
  files gone afterwards (needs the short idle by a test-only way, see 24.6 risk);
  (5) `validate-model` on a real file says `would_unload` correctly; (6) the
  progress text reaches `Starting NAME NN%`, then `""`.
- **Model:** the project's usual `Qwen3-1.7B-Q4_K_M.gguf` (about 1.1 GB, under
  the 3 GB limit; two copies under two names for the side-by-side step, so no
  second download). Fetched by the existing real-download test pattern
  (`real_downloads.rs`) into a temporary folder that is removed and checked
  gone afterwards. The real Hugging Face cache and `~/.runvil` are never used.
  Needs at least 5 GB free first (the test checks and skips with a clear message).
- **Runs:** `cargo nextest run --profile real`, only by the conductor, alone:
  never together with the quick suite or a browser run.

## Page parts: what needs a sketch first (build only behind the scenes until then)

Nothing in 24.2 to 24.8 needs a page change to be correct. These would be
new screens or controls not in the owner's mock; each needs a sketch and the
owner's OK first, and none is built now:
1. A "this would unload X" confirmation on the Local page's Load button,
   from `validate-model` (S-20.10 describes it; the layout is "to be decided
   by the owner").
2. Showing a model's state, error and load percent on its row beyond what the
   Local page shows today (`local_models` makes it possible).
3. Settings entries for the seven `[local]` keys: the keys already appear in the
   generic Settings list (`settings/keys/sections.rs`, `view/entries.rs`);
   a nicer layout (a "Loading" group) would be new.
4. A banner or hint when no profile is active and no model is loaded ("no
   model is loaded, so Workshop's picker is empty"): not in the spec; only on
   the owner's request (it would also be a spec question, see question 1).

## Questions for the owner

1. Is profile `default` marked "Active" on the Profiles page of the Gateway
   you tried, and does it name Qwen3-4B Q4_K_M? Recommendation: tell me;
   the spec says no model loads with no profile, and I will not change that.
   If it was not active, switching to it and restarting makes the picker work
   today; 24.2 proves the first-run case.
2. Do you want the spec side asked to change D-51 so the picker also lists
   downloaded-but-unloaded models? Recommendation: no. Workshop reads the
   list as "can answer now" and an unloaded model would answer 503.
3. The size check before saving conversations (S-10.21) wants S-12's memory
   estimate, which comes with feature 13. Recommendation: use the
   simple estimate from the model file's header that exists, mark S-10.21
   "partly built" until feature 13, and stay safe (do not save when unsure,
   since saving is only a speed-up).

## Proposed decisions (easy to change later)

- `[local] load_on_request` stays `false` by default, as the spec says; with
  it off, idle unload never runs (S-10.15) and saved conversations are never made.
- `/admin/status` `vram_gb` is `0` and `max_context` `null` until feature 13.
- `validate-model`'s `fits` and `estimate` are `null` until feature 13.
- Idle unload's clock is a test-movable clock inside the Gateway, not a
  settings change (the 60 s minimum of S-10.15 is kept).
- The "who started a load" mark is kept per load in memory only, never written
  anywhere.

## Left "partly built" after this feature

Card refusals of `co_residency` and `invalid_gpus` (S-10.12 steps 4 to 6, S-10.28,
feature 13); `fits`/`estimate` and `vram_gb` (13); S-10.8's `model_unloaded` event
and S-8.21 answer (feature 18's waiting lines); S-10.10's line and slot counts
(S-8.11, S-8.12, feature 18); S-10.13's own model (feature 21); S-10.29's
difference from "auto" (13); S-10.31 (later list).

## Done: 24.2 (milestone 24.2)

**What the Gateway now does (feature 11).** `GET /admin/status` answers every
field of S-10.24: `config_generation` (start time and process id, so it
changes at every start), `supervised` (false), `model_allowlist` (the running
profile's `models` as they were at start, null with no profile),
`local_children`, `vram_gb` (0), `queue` (`{"active": null, "pending": []}`),
`local_models`, `loaded`, `max_loaded_models` and `co_residency`; with
`?model=NAME` it answers that model's entry alone (404 `model_not_found`, 400
`model_not_local`; a location code is taken back; keyless 401). Each entry has
S-10.25's fields; `recommended_sampling` and `max_context` are null. Names are
location codes and error texts have paths replaced for key holders; the
sign-in cookie sees both as they are. The `[local]` keys `max_loaded_models`,
`co_residency`, `load_on_request`, `idle_unload_seconds`,
`idle_unload_save_slots` and `idle_unload_requested_only` are read at start and
at apply into the loads' settings (`Loads::loading`); `pin_in_memory` stays in
the existing `Hold`. They only show in the status; they act from 24.3 on.
Picker proof: the first-run home with the fake server lists the starter model
in `/v1/models` and `/admin/status` agrees (`ready`, `loaded`, same context);
with no profile chosen nothing loads, `/v1/models` is empty and every entry is
`unloaded`. The proof found no defect in the start-up load.

**Files.** New: `settings/loading.rs` (+tests), `llama/loads/settings.rs`
(+tests), `llama/loads/named.rs`, `llama/models/status.rs` (+tests),
`progress/status.rs` (the status builder, split out of `progress/routes.rs`),
outside `tests/models/status.rs`. Changed: `settings.rs`, `settings/profiles.rs`
(`allowlist`), `settings/apply/effects.rs`, `startup/services.rs`,
`llama/loads.rs`, `llama/models.rs`, `llama/models/launched.rs` (`slots`),
`llama/server.rs` (`pid`), `progress.rs`, `progress/routes.rs` (+tests,
example), `STATE-OWNERSHIP.md` (the `loads` row), `not-yet-built.txt`,
generated `docs/openapi.json` and `web/src/types`. `tests/models.rs` lost its
blank lines between module lines to make room for the new one (it stayed
under 500).

**Left.** `queue` and `vram_gb` stay empty (features 18 and 13); `slots`,
`running` and `waiting` count no waiting line (S-8.11 to S-8.13); the keys act
from 24.3 (limits), 24.4 (`load_on_request`) and 24.6 (idle).

**Proposed decisions (24.2).** `running` is the requests in progress capped at
the slots and `waiting` is 0, both until feature 18's waiting lines
(S-8.11 to S-8.13); S-8.16's "keep the last values after an unload" comes
with them. `queue` is empty and `vram_gb` 0 until features 18 and 13;
`config_generation` is the start time and process id.

### 24.2 review fixes

- `queue` commands now have the spec's shapes: `active` is `{name,
  started_at}`, `pending` is `[{name, queued_at}]` (schemas `StatusActive`,
  `StatusPending`); openapi and web types regenerated; a test reads the
  published shape (failed first).
- `model_allowlist` names go through `Loads::shown`, so a key holder sees a
  location code (outside test with a profile naming a model by its file path;
  settings accept it).
- An empty `?model=` is a name: 404 `model_not_found` (unit and outside tests).
- `Loads::progress` uses `named.rs`'s `known` (one copy); `Written::read` in
  `settings/loading.rs` no longer converts negatives: the checks refuse them
  first (`s2_4_s2_22_s2_23_every_problem_is_reported_in_one_message`).

## Done: 24.3 (milestone 24.3)

**What the Gateway now does (feature 11).** `[local] max_loaded_models`
(0 = no limit) and `co_residency` (`off`, `fit`, `always`) are read instead of
the built-in 1. A load works out first, over the other models that occupy
room, which ones give way (the least recently used one that is ready and
answering nothing, never a busy one) and refuses before anything is unloaded:
503 `model_busy` when the limit is reached and nothing can be unloaded. `fit`
and `always` unload every candidate unless the call has `keep_loaded`. The load
route reads `keep_loaded` (and `allow_partial_fit`, which acts with the card's
part, feature 13; a non-boolean is 400 as before) and lists the models it
unloaded in `evicted`; the router's `POST /models/load` keeps nothing; the
restart of a dead model server counts as `keep_loaded: true` (as a request that
loads will, 24.4). The start-up profile's loads make no room (S-10.32,
already so).

**Files.** New: `llama/loads/plan.rs` (pure `next` and `would_unload`, for
24.5 too, +tests), `llama/models/room.rs` (the slots and `evict_named`,
+tests), outside `tests/models/room.rs`. Changed: `loads/room.rs` (+tests),
`loads.rs`, `loads/body.rs`, `loads/router.rs`, `loads/routes.rs` (route text),
`models/usage.rs` (`occupying` and `evict` moved to `models/room.rs` as
`room_slots` and `evict_named`: a split inside the same area, to stay under
500), `settings.rs` (exports `CoResidency`), `tests/models/loads.rs` (helpers
made `pub(super)`), `docs/openapi.json` (route text), `STATE-OWNERSHIP.md` (the
`loads` row), `not-yet-built.txt`. No Gate field added.

**Left.** S-10.12 steps 3 to 6 and `co_residency_refused` (the card, feature
13); the helper model's own rules (S-10.13, feature 21); requests that load
(24.4); `validate-model` (24.5, uses `plan::would_unload`).

### The flaky `s10_6_a_failed_call_puts_the_earlier_settings_back`

Not reproduced (8 runs at once, all passed). Likely cause, not confirmed: the
model server's `/health` answers without a key, and `wait_until_ready`
(`llama/server.rs`) accepts any 200 from the port. A start that crashes at
start is first seen as running; if another test's fake model server holds the
same port (each Gateway picks a free port by asking the system, so two
Gateways can pick the same one), that server's 200 makes the crashed start
count as ready. Fix to decide with the owner: after a good `/health`, also ask
`/props` with this server's key and treat 401 or an exit as not ready; that is
a change to how readiness is judged (S-1.10), not made here.

### 24.3 review fixes

- A refusal unloads nothing: the whole plan is checked first; after it has
  passed, `make_room` never refuses (a model that began answering meanwhile is
  skipped, another is chosen, or the load goes ahead). Tests: two race tests
  (a model starts answering before its turn; the one after it starts answering)
  and one for a model still `loading`/`downloading` that makes the load refuse
  with nothing unloaded. Seen failing first (they did not compile before
  `make_room_stepping`/`next`).
- Outside: `tests/models/room.rs` holds a reply open with the fake's
  `Hold::BeforeHeaders`: a busy model is skipped for `evicted`, and all busy
  gives 503 `model_busy` with `Retry-After: 5`.
- Removed as unreachable until feature 13 or 21: the card reading (`Card`,
  `Measured`, `NoRoom`, `co_residency_refused`, the test-only reading hook), the
  graphics memory credit and `Slot.held`, `allow_partial_fit` in the rules, the
  helper flag (`mark_helper`, `Entry.helper`) and the `load_calling` wrapper
  (`load_calling` now takes `(call, keep_loaded)`). Kept: `co_residency`'s
  step 2 (every candidate goes unless `keep_loaded`, built and reachable),
  `keep_loaded`, the limit, and the pure plan.


## Done: 24.4 (milestone 24.4)

**What the Gateway now does (feature 11).** With `[local] load_on_request` on,
a request on any model route (chat, completions, Responses, Anthropic,
`/tokenize`, `/detokenize`, `GET /props`) naming a model that is not ready
loads it first, as asking to keep the others (so it makes room under
`max_loaded_models`), waits, and is then served. Requests for the same model
share one load and count as in progress while they wait (S-10.10); a request
also joins a load a load route call started; if that load fails, each
waiter starts a fresh one. A request that began a load and goes away
abandons it (S-1.19, as before). The load time counts against the
first-word limit (the clock starts before the load). A model whose server
died is started again either way (S-1.17). Refusals (S-10.3): a load the
start-up profile started, or its turn still to come, answers 503
`model_loading` (or `model_provisioning`) whatever the setting says; with
the setting off nothing is loaded or waited for: `model_loading`,
`model_provisioning` or `model_not_loaded`. A request that fails the checks
built so far loads nothing (S-5.1's checks 4 to 6 are not built). Each model
remembers whether the start-up profile began its latest load (`started_up`,
in memory only).

**Files.** New: `chat/on_request.rs` (+tests), `llama/models/found.rs`
(`Found` moved out of `models.rs`), outside
`tests/models/on_request.rs`. Changed: `chat.rs` (the dead-server restart now
`on_request::start_if_needed`), `llama/loads/restart.rs` (`restart` became
`start_for_request`), `llama/loads.rs` and `loads/body.rs` (`load_as` takes
the starter), `models.rs`, `models/usage.rs`, `models/remembered.rs`,
`tests/models.rs`, `tests/models/room.rs` (`local` shared),
`STATE-OWNERSHIP.md` (the `models` row), `not-yet-built.txt`.

**Left.** The early stream with keep-alives while a streamed request waits
for its load (S-10.2, S-8.2): such a request gets its answer only once the
load ends, because the early stream starts in `upstream::send` after the
model server is known; doing it means moving the load and the send into the
early stream's future. `GET /v1/messages/count_tokens` still counts only
with loaded models (S-4.5). A request-started download uses no Hugging Face
token (S-18.31, later).

### 24.4 review fixes

- The wait for a request's load is inside the first-word limit counted from
  the request's start (S-8.5): at the limit the answer is 504
  `first_token_timeout`, and the wait is dropped, so a load only that
  request waited for is abandoned (S-1.19). Outside test with
  `first_token_seconds = 1` and a start held until released (failed first).
- No load begins in a stopping Gateway: `load_as` answers 503
  `gateway_stopping` ("the Gateway is shutting down", S-8.7's text) before it
  begins one, so a waiter whose load failed does not start a fresh one
  (inside test, failed first).
- New outside tests, which already passed: a second model asked for while
  the first loads (limit 1) is 503 `model_busy` and the first is not
  evicted; a caller dropped mid-load leaves the waiter a fresh load and its
  answer (S-1.19).
- `Starter` (start-up, route, request) became a plain `started_up` flag on
  the entry and `Found`: only the start-up/other difference is read (by
  `on_request`). Neither the streamed half nor 24.5 reads route against
  request; 24.6's `idle_unload_requested_only` will need it and can split the
  flag then.
- S-18.13: not done. Passing the caller's `X-Runvil-HF-Token` means reading
  it (and its S-17.5 400) on every model route and carrying it through six
  routes' `relayed`/`send`, which is not small. Proposed decision: a
  request-started load uses no token for now (`Whose::Nobody`); S-18.13 stays
  partly built.

## Done: 24.4, second half (milestone 24.4)

**What the Gateway now does (feature 11).** A streamed request (chat,
completions, Responses, Anthropic) that has to wait for the load of the model
it names gets S-8.2's early stream with keep-alives: the load and the send run
inside the early stream's future, so the first-word limit (S-8.5) and a failed
or refused load come out as the route's own error event. The refusals of
S-10.3 and a model whose load needs no wait stay before any stream. A request
whose load would download files (the model is downloading, or its files are not
on the computer) is not turned into a stream (S-8.2's exception, S-18): it
waits and answers as a plain request does. A stream dropped mid-load abandons
the load as before (S-1.19). S-10.2 is fully built.

**Files.** New: `chat/on_request/early.rs` (+`early-tests.rs`: `Held`, an
owned-or-borrowed request, and `send`), outside `tests/models/on_request_stream.rs`.
Changed: `chat.rs` (`send` split: needs, wait, early), `chat/on_request.rs`
(`needs`, `wait`, `installing` replace `start_if_needed`), `chat/upstream.rs`
(`post_to`, `fetch_now` shared), `llama/loads/restart.rs` (`would_download`),
`library/target.rs` (`needs_download`, used by the load too), `llama/loads.rs`,
`tests/models/on_request.rs` (helpers shared), `tests/models.rs`,
`tests/downloads/loads.rs`, `not-yet-built.txt`.

**Left.** S-8.7's `gateway_stopping` event when the stop sequence's 10 seconds
run out (S-1.24, planned, not built): a Gateway that is stopping when a waiter's
fresh load would begin gives the 503 `gateway_stopping` error from the load,
which the stream sends as its error event. The wait for a download's own checks
and S-18.13 are unchanged.

### 24.4 second half, review fixes

- New outside tests (they passed at once: they pin behaviour already built):
  a start-up `model_loading` and a `model_busy` refusal with `stream: true`
  are plain 503s with `Retry-After: 5` and no stream (all three routes for
  the first); a streamed Anthropic and a streamed Responses request wait for
  the load and succeed; a stream dropped while it only joined leaves the load
  to the one that began it; a stream dropped that began the load leaves the
  other waiter a fresh load and its answer (S-1.19).
- Tidy: one `impl Loads` in `restart.rs`; `Held` is only the owned form of a
  streamed `Ask` (no second copy of the request code: `sent` builds what is
  sent for any `Ask`, `Ask::shape` gives the route's shape), built only when
  the request streams and a load is needed; `GET`/`POST` request builders are
  shared (`upstream::get_to`, `post_to`).

**Proposed decisions (easy to change later):**
- `would_download` is decided before the request joins or starts the load: if
  another caller changes whether the files are on the computer in between (a
  download finishing, a file removed), the request may be streamed while its
  load downloads, or wait plain for one that does not. The window is the
  length of a disk look; not closed (the load's own decision is made later,
  under its lock).
- A Link-source model is never streamed while it loads: its copy is checked
  against its pin and may be fetched again (S-18.37), so it counts as
  downloading.
- No connect-retry once the early stream has started (a model server that
  cannot be connected to is then an error event, not a second try); the
  window is narrow.
- A refusal that arrives only after `keepalive_seconds` (a load that ends
  `model_busy`, `gateway_stopping`, a failed load) goes out as the route's
  error event inside the stream, with status 200 (S-8.2).

## Done: 24.5 (milestone 24.5)

Feature 11, "would it load?". `POST /admin/validate-model` (S-9.20, S-9.21)
answers for any computer with the key or the cookie (read scope). It checks, in
S-9.20's order: the body and its three flags (`keep_loaded`,
`allow_partial_fit`, `return_chat_template`), the model (404, or 400
`model_not_local`), `model_file_missing` (a `source` file that is gone),
`model_unreadable` (cannot be opened or read in time) and `not_gguf`. The answer
reads the file's header without loading it (now also `block_count`,
`leading_dense_block_count`, `expert_count`) and uses 24.3's pure
`plan::would_unload` for `would_unload` and `busy`; nothing is loaded,
downloaded or unloaded. A model not downloaded yet is valid with the header
fields null. A key holder sees a model by its public name and no path.

- Files: `llama/loads/validate.rs` (route, body, answer, plan), new
  `library/validate.rs` (what the file gives) with `-tests`, `library/gguf.rs`
  (three keys), `loads/examples/validate_model*.json`, `tests/models/validate.rs`
  (outside), route lists (`http-routes-tests.rs`, `try-it-guard.test.ts`),
  generated docs and page types.
- Left (partly built, feature 13): `fits` and `estimate` are `null` (the spec's
  `estimate` is the whole estimate-memory answer, which needs the cards, so the
  simple file-size estimate has no field to go in); `invalid_gpus`,
  `invalid_load_settings` and `co_residency_refused` (S-12; the fake no-room
  measure stays removed); `gpus`, `tensor_split`, `context`, `parallel`,
  `cache_type_*` are not read.
- Proposed decisions: a file that opens but whose header is not GGUF is
  `not_gguf`, one that cannot be opened or read in 60 s is `model_unreadable`;
  for a model with no file on the computer `vision`/`embedding` are worked out
  from what exists (false/by name), the other header fields are `null`;
  `model` in the answer is the public name; `allow_partial_fit` is checked as a
  flag and otherwise unused.

### 24.5 review fixes

- R-7: the file's open now runs inside the same 60 s deadline as the header
  read (`opened`, a timeout around the open; a file that does not answer is
  `model_unreadable`). Inside test with an opener that never returns (seen
  failing first: it did not compile).
- Order: the checks now run in S-9.20's literal order: `not_gguf`, then
  `model_unreadable`, then `model_file_missing`. They cannot differ in effect
  (a missing file has no header to be unreadable or not GGUF); the code
  matches the spec anyway.
- New outside test for `model_unreadable` (Windows only: the test holds the
  file open with no sharing). It passed at once (behaviour already built). A
  folder named like a model file is read as "file missing", not unreadable.
- Proposed decisions: the texts of `not_gguf` and `model_unreadable` are not
  in the spec: ``The file of `<model>` is not a GGUF file.`` and ``The file of
  `<model>` cannot be read.`` (public name, never a path).
- S-12's load-setting checks (`invalid_gpus`, `invalid_load_settings`) stay
  for feature 13, built once and shared with the estimate route.

## Done: 24.6 (milestone 24.6)

Feature 11, idle unload and saved conversations. With `[local] load_on_request`
on, `pin_in_memory` off and `idle_unload_seconds` of 60 or more, a watcher
(every 15 s, or every half of the idle time if shorter; every second while the
idle time that applies is 0) unloads every ready model that answers nothing and
has been unused for the idle time, as an ordinary unload without `force`, and
logs `unloaded after N s idle` (S-10.14, S-10.15, S-10.17).
`idle_unload_requested_only` spares models a load route or the start-up profile
began (S-10.16: each load now records whether a request, a route or the
start-up profile began it; a restart counts as a request). Before the unload,
with `idle_unload_save_slots` on, the model's conversations are saved
(S-10.18): the skip rules (no save folder, prompt cache off, sliding window
without `--swa-full`), S-10.21's size and disk checks (limit 10 GiB or
`RUNVIL_SLOT_SAVE_MAX_BYTES`, free space plus 1 GiB), `GET /slots`, one
`POST /slots/<id>?action=save` per slot with the model server's key and a 30 s
limit, the stop-when-used re-check before each slot, the limit on the total,
and after the save a re-check (still idle, still applies, not spared now, else
the save is deleted and the model stays; saving turned off meanwhile deletes the
save and unloads). One save is kept with its fingerprint; at the next load of
any model, once the model server is ready and before `ready`, it is taken:
restored (`POST /slots/<id>?action=restore`) if it is that model's and nothing
changed, then deleted either way (S-10.19). It is also deleted by every unload
route call, by an apply that changes saving, `idle_unload_seconds` or
`load_on_request` and leaves one of them off, and by clearing `gateway_runtime`
(S-10.20, S-19.38). Leftover `resume-*.bin` files in `llama-slots` are deleted
at start-up in step 6's background work (S-1.1, S-10.18).

**Files.** New: `llama/loads/idle.rs`, `saves.rs`, `save_check.rs` (+ their
`-tests`), `fake_slots.rs` (test-only fake model server), `llama/models/idle.rs`
(+tests), outside `tests/models/saves.rs`. Changed: `llama/models/found.rs`
(`Starter`), `models.rs`, `models/usage.rs`, `models/remembered.rs`,
`models/launched.rs` (file and program kept), `llama/load.rs` (restore, `saves`
field), `llama/loads.rs`, `loads/settings.rs`, `llama.rs`, `library.rs` (`gguf`
module made `pub(crate)`), `library/gguf.rs` (4 header keys),
`library/caches/routes.rs`, `startup/services.rs`, `STATE-OWNERSHIP.md` (the
`loads` row; no `Gate` field, no Table B row: the model server writes the
files), `not-yet-built.txt`, `LATER.md`.

**Left.** S-10.21 stays "partly built": the size is worked out from the file's
header alone (no S-12 estimate until feature 13; flash attention, micro-batch
and shared-pool terms add nothing). The default embedding model's own save
(S-10.19, S-10.14) comes with feature 21. A save under way when the working
files are cleared is still kept afterwards (restore then fails and is logged).
The restore inside `Loader::load` is tested through `Saves::restore_at_load`
only; the true wait and a real `/slots` are proved once in 24.8.

**For 24.8.** The real-model check must cover the true idle wait (60 s is the
lowest setting, no test-only override exists): idle unload with real
`POST /slots/<id>?action=save`, restore at the next load, files gone afterwards.

**Proposed decisions (24.6).** S-10.21's estimate is header-only as above. A
header that cannot be read counts as an unknown estimate (limit plus 1 GiB must
be free) and no sliding-window rule. An empty `GET /slots` list saves nothing
(only a failed listing falls back to slot 0). A body read that fails or times
out counts as no answer (stops saving); a body that is not JSON deletes that
slot's file and goes on. The idle clock has no production seam: tests move a
model's last-used time back (`Models::age`, test-only).

### 24.6 review fixes

- R-7: what a save reads off the disk (the file's header, the fingerprint's
  file looks, the save folder's free space) is one blocking job inside a
  60 s limit; past it the save is skipped (logged) and the model is still
  unloaded, and the next due model is not held up. Inside test with a reader
  that never returns (seen failing first).
- S-10.20 races: the save is now kept before the unload (a reload right
  after finds it) and only if nothing deleted meanwhile: the kept save has a
  count of deletes and keeps; a save begun before a delete is dropped, and a
  keep that finds its model no longer due is withdrawn. The keep setting and
  whether idle unload still applies are read after the save, before keeping;
  an apply that turns keeping off while the server is being stopped deletes
  the kept save. Three tests seen failing first (keep order with an apply
  during the stop, a delete during the save, the count itself).
- The `--chat-template-file` path cannot vary: it is `path_for(name)`, the
  model name and a hash of it, and it is not even in the fingerprint (the
  fingerprint's command line is the load's options before the template file
  is spliced in). A test saves, unloads and restores a model with a
  `chat_template` through two separate workings-out of its options; it passed
  at once, since nothing varied, so it only pins the behaviour.
- An unload-route call refused with `model_busy` deletes nothing: a kept save
  for that model cannot exist then (every load of a model deletes the kept
  save, and a ready model has loaded since; an idle save is only kept as the
  model goes unloaded). A save of another model is left, as an unload that
  did not happen deletes nothing (S-10.20 names unloads).
- Tidy: `idle_models` gives names only; the zero idle time is checked once
  (in `due`); one `impl Saves`; `Launched::new` takes the file and program.

## Done: 24.7 (milestone 24.7)

Feature 11, progress stream and load progress (S-10.23, C-7.4, S-10.22).
`Progress` is now a stack of tasks: every thing that runs (a model load, a
load's download, an apply of settings, the speech load, a llama.cpp install)
holds a `Task` from `Progress::begin`. The summary is the text of the task
that began last (`busy` true), and `busy` false with `text` `""` when the
last one ends. A task can change only its own text (`say`) and ends only its
own entry, on drop too, so a panic or early return cannot leave Workshop's
bar busy. This replaces the 22.5 `own_text` helper and every `set` and
`clear_if` call (removed: `download::own_text`, `load::clear_own`,
`speech::load::ours`, `install::is_install_text`, `apply::Busy`). The stream
shape is unchanged (`{busy,text}`, first snapshot, one event per change,
merged for a slow reader, heartbeat). The abandoned-load reset of
`bytes_loaded` (S-10.22, S-1.19) was already built and tested
(`s1_19_an_abandoned_load_...`).

**Files.** `progress.rs` (+tests), `download.rs`, `llama/load.rs`,
`llama/server.rs` (`Launch.task`), `llama/install.rs`, `llama.rs`,
`llama/manage/{install_route,switch_run,update}.rs`, `settings/apply.rs`,
`speech/{load,backend}.rs`, their tests, `STATE-OWNERSHIP.md` (the
`progress` row), outside `tests/models/progress.rs`, `tests/models.rs`.

**Left.** Downloads started from the download routes (`downloads/`) show no
progress text (S-18.35, still "partly built" in not-yet-built.txt). A slow
reader's merge is proven inside only: a socket on this computer never
back-pressures a few small events.

A load that follows a download takes over the download's entry (`download::for_load`
hands its `Task` to `Loader::load`, which drops it once its own "Starting NAME"
begins), so the summary never goes idle between the two.

### 24.7 review fixes

- The speech load's end always ends its progress entry. The load owns the
  `Task` alone; decoders get a `Voice` (new, in `progress.rs`), a say-only
  handle that never keeps the entry alive and says nothing once it ended.
  Replaces the `Arc<Task>` and `Weak` of the first version. Tests (seen
  failing first: no `voice` yet): `s10_23_a_voice_never_keeps_its_task_alive...`
  and the reworked `s23_5_a_model_read_after_the_load_ended_shows_nothing`
  (a late read after the load's end leaves the summary idle).
- `s1_2_c7_4_a_local_load_ending_leaves_the_speech_load_s_text` waits until
  speech has asked for its voice-activity file before checking that the local
  load's text still shows, so the order is fixed and the check fails if the
  last writer won.

## Done: 24.8 (milestone 24.8)

Feature 11, the real-model check. New test-only file
`crates/gateway-conformance/tests/models/real_on_request.rs` (module
`real::on_request`; one test, run alone with `cargo nextest run --locked
--all-features --profile real -E 'test(/real::on_request::/)'`). Files fetched
by hand into one new `%TEMP%\rgw-real248`: llama.cpp b12503 Vulkan zip
(38,603,975 bytes, matched its published digest) and `Qwen3-1.7B-Q4_K_M.gguf`
(1,282,439,264 bytes, matched Hugging Face's SHA-256); two file copies for the
other two model names (no second download). About 1.32 GB downloaded; 126 GB
free. Folder deleted and checked gone (Test-Path false, no `rgw-*` left).

Result: passed first run, 106 s. With `load_on_request`, `max_loaded_models` 2,
idle 60 s, saving on, no profile: nothing loaded at start. A streamed request
naming real-a loaded it in 10.2 s with keep-alives and `[DONE]`; progress went
"", "Starting real-a", 4%, 6%, 53%, 92%, "" (idle). A plain request loaded
real-b beside it in 7.9 s. `validate-model` for real-c said `would_unload`
`[real-b]` (the least recently used) and changed nothing; the request for
real-c then unloaded exactly real-b. Idle unload happened 65 s after the last
chat, one real `resume-*-slot0.bin` was kept, the next requests reloaded both
models and the file was gone afterwards.

Left. The restore itself is not proved: the model server's log has no line with
"restor", so only the file's removal is shown (the file is the last unloaded
model's, taken at the next load of any model). Reading `/slots` after a
restore would need a second run. `/v1/models` listing of the starter model on a
first-run home (plan item 1) is covered by 24.2's fake-server proof; this run
used no profile.

## Done: 24.1 (milestone 24.1)

The three realistic test templates (TOOLS, HEADERS, GENERATION) in `crates/gateway/src/llama/template_check/limits-tests.rs` were written again from scratch (second attempt) as invented templates: a notes ledger, a report card and a turn-order checker; none follows any model's template. `s11_20_realistic_templates_pass` now counts every listed construct exactly across the three, so removing any one fails it (shown by removing `[::-1]` and `.endswith(`, then restoring). Test-only.
