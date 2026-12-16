# Feature 12, the rest: per-model load settings and model server options (sprint 19)

Planned by a planning helper on 2026-11-28, approved by the conductor. The
roadmap guessed 2 to 3 sessions; the plan is six build milestones and one
real-model check. Milestone numbers may shift if a fix needs one of its own.

Today the command line is built in `crates/gateway/src/llama/options.rs`
(called from `llama/load.rs`); the help is read in `llama/help.rs`; the keys
are checked in `settings/keys/local_model.rs` and `settings/values.rs`;
`LocalModel` (`settings/model.rs`) does not yet keep `extra_args`, `env`,
`chat_template`, `n_batch`, `n_ubatch`, `ctx_checkpoints`, `cache_ram` or
`memory_mapping`. The `extra_args` checks (`llama/extra_args.rs`) and the
template check (`llama/template_check.rs`) exist.

Out-of-date lines in not-yet-built.txt, to correct in 19.3 after checking
the code: S-11.5 and S-11.11 (refusing `--parallel` and `--slot-save-path`
is built, `extra_args/managed.rs`); S-11.11 (the folder is
`.runvil/runtime/llama-slots` since decision 87); S-11.2 (check against what
26c built).

## The conductor's rulings (2026-11-28)

1. Layers set in `extra_args` (`-ngl`, `--gpu-layers`, `--n-gpu-layers`,
   `--fit`, `-fit`): S-11.6 says they count as layers chosen by hand, which
   means no plan and no fitting, so the Gateway passes none of its own layer
   or `--fit` options then (and `extra_args` win anyway, S-11.3).
2. S-10.5 to S-10.7 belong to feature 11, but S-11.7 needs them: their
   load-settings parts are built here; their status and progress parts stay
   with feature 11.
3. Retrying a failed `--help` read is not built: the spec reads the help once
   per program file. It stays on LATER.md (the owner's answer, 2026-11-28:
   keep the spec as it is, the retry on the later list).
4. Proposed decision, accepted: S-11.9's batch size uses the model's request
   slots; with `parallel` left out, S-11.14's `default_parallel_slots`.

## 19.3 `extra_args` and `env` reach the model server

- `extra_args` last and winning (S-11.3); each option the Gateway adds is left
  out when `extra_args` already set it: S-11.4 `-c`/`--ctx-size`, S-11.6
  layers (ruling 1), S-11.8 `-fa`/`-ctk`/`-ctv`, S-11.25, S-11.11
  `--metrics`/`--context-shift`, S-11.19 `--chat-template*`. `env` in
  S-11.23's order; `CUDA_VISIBLE_DEVICES=-1` skipped when `env` sets it
  (S-11.6). S-13.35 reads the model's `env` and `extra_args`. A test that
  `--kv-unified` is never passed (S-11.26).
- Files: `settings/model.rs`; `llama/options.rs` split into `llama/options/`
  (inside the area); `gateway-fakes/src/llama/run.rs` records only the
  variables a test names, never the whole environment.
- Tests: s11_3_, s11_23_, s11_24_, s11_25_, s11_6_, s11_8_, s11_11_, s11_26_,
  s1_7_; outside in `tests/llama/command_settings.rs` and
  `tests/models/options.rs`.
- Lines closed: S-11.11, S-11.23, S-11.24, S-11.25, S-11.26 (where fully built).

## 19.4 Batch sizes, memory mapping, start refusals

- S-11.9; S-11.10 except its "wholly on a card of its own" branches; S-11.13's
  fallback for these options; S-11.17's messages.
- Files: `llama/options/`, `llama/help.rs`, `llama/output.rs`; the fake gets a
  control to print a refusal line and exit at start, if it has none.
- Lines closed: S-11.9, S-11.17. Left for 13 (fitting): S-11.12, S-11.10's
  card branches.

## 19.5 Chat templates at load

- S-11.18: the file written under `runtime/chat-templates`, rewritten only
  when its text changes, a warning if it can't be written, deleted whenever
  the model stops. S-11.21: the check before every load, before anything is
  unloaded to make room, 400 `invalid_chat_template`. S-11.22's route.
- Files: `llama/load.rs`, `llama/server/stopping.rs`, `llama/template_check/`;
  `cargo xtask docs`.
- Lines closed: S-11.18, S-11.20, S-11.21, S-11.22. S-11.19's Gemma 4 part
  stays partly built until S-6.20 (feature 16).

## 19.6 `GET /admin/llama/options`

- S-11.14, option descriptions read from the help (`llama/help/`), and S-11.13's
  part that feeds the route; route in `llama/routes.rs`; docs and the page's
  type check.
- Tests: s11_14_ inside; outside `tests/llama/options_route.rs`.
- Lines closed: S-11.13, S-11.14.

## 19.7 Load settings on the load route

- The load route takes S-11.1's "yes" keys; S-11.2's 400
  `invalid_load_settings` listing every problem; S-11.7 with its loose
  whole-number reading; S-10.29 on the load route; S-10.6 remembering, with
  roll-back when a call fails; S-10.27 forgetting; S-10.28's refusal parts.
- Files: `llama/loads.rs` and `llama/loads/routes.rs` split (new
  `loads/body.rs`, `llama/models/remembered.rs`).
- Lines closed: S-10.6, S-11.7.

## 19.8 `reload_required` by command line, and the model's details

- S-11.3's last sentence: two loads are the same when command line and
  environment are the same (today `llama/models/launched.rs` compares
  settings). S-10.7's restart on the load route. S-9.17's `load_settings`
  (`gpus` and `tensor_split` null until 13).
- Lines closed: S-11.3 and S-11.1 except the keys of sections 6, 12, 14, 15, 22.

## 19.9 Real-model check (alone; never with quick tests)

Real llama-server with `extra_args`, `env`, a template written at launch, a
refused option (S-11.17), and the real help read for S-11.14. The pinned
llama.cpp download (well under 3 GB) into a temporary folder.

## Left partly built after feature 12

13 (fitting): S-11.4, S-11.6, S-11.8's out-of-memory retries and estimates,
S-11.10, S-11.12, S-10.29. 18: S-11.5's queue. 19/14: S-1.7's projector.
16: section 6's keys. 11: S-10.5's progress and status. 36: S-11.8's
Settings page part.

No screen is needed: one model's settings screen (S-20.30) is feature 36's.

## Done: `extra_args` and `env` reach the model server (milestone 19.3)

Feature 12. Built 2026-11-28 (sprint 19) by a build helper; not yet
reviewed.

- **What the Gateway now does.** A model's `extra_args` are given to its
  model server last, exactly as written, so they win (S-11.3, S-1.7). Each
  option the Gateway adds is left out when `extra_args` already set it:
  `-c` (S-11.4; the context the model server then reports is listed);
  every layer and `--fit` option when they set `-ngl`, `--gpu-layers`,
  `--n-gpu-layers`, `--fit` or `-fit` (S-11.6, ruling 1; the entry's 0
  layers still hide NVIDIA cards, the conductor's ruling on the review); flash attention, and each memory
  format (S-11.8, S-11.25; a quantized value format is given as `f16` when
  `extra_args` turn flash attention off); `--metrics` and
  `--no-context-shift` (S-11.11); the template file of
  `chat_template_file` when they name `--chat-template` or
  `--chat-template-file` (S-11.19). Options are read as S-11.15 reads them
  (`_` as `-`, the name before any `=`). `--kv-unified` is never given
  (S-11.26). The model's `env` is added to the model server's environment
  after its key and after `CUDA_VISIBLE_DEVICES=-1`, which is skipped when
  `env` sets that variable (S-11.23, S-11.6); an `env` entry may replace
  `LLAMA_API_KEY`. S-13.35's processor fallback now reads the model's
  `extra_args` and its model server's environment (the model's `env`, else
  the Gateway's). `env` and `extra_args` are among the settings compared
  for `reload_required` (checked inside only). The Gateway adds no key or
  token of its own to either; environment values never show in debug
  output (`ModelEnv`, `LoadOptions` and so `Launch`).
- **Files:** `settings/model.rs` (`extra_args`, `env` as `ModelEnv`),
  `settings.rs`; `llama/options.rs` with the new `llama/options/given.rs`
  (what `extra_args` set) and `llama/options/extra-tests.rs` (a split
  inside the area); `llama/extra_args.rs` (`last_use`);
  `llama/fallback/when.rs`, `llama/fallback.rs`; doc lines in
  `llama/server.rs`, `llama/server/command.rs`; the fake
  (`gateway-fakes/src/llama/control.rs`, `run.rs`) records only the
  variables a test names in `record_env`. Outside tests: new
  `gateway-conformance/tests/models/extra_args.rs` (instead of
  `tests/llama/command_settings.rs`, which is about the install command)
  and one in `tests/llama/fallback_more.rs`.
- **not-yet-built.txt:** closed S-11.11, S-11.15, S-11.24, S-11.25,
  S-11.26; rewritten S-1.7, S-11.1 to S-11.6, S-11.8, S-11.19, S-11.23
  (only `reload_required` through the Gateway is left), S-13.35 (S-11.5's
  and S-11.11's refusals were already built; S-11.11's folder is the
  spec's `<home>/.runvil/runtime/llama-slots`, `startup/places.rs`
  lines 182 and 194 and `startup/services.rs` line 244; S-11.2's staging
  and apply checks were built by 26c/26d).
- **Left:** S-11.10 taking options out of `extra_args` and removing the
  memory variables (19.4); `chat_template` at launch (19.5); comparing
  loads by command line and environment (19.8).

## Done: batch sizes, memory mapping and start refusals (milestone 19.4)

Feature 12. Built 2026-11-28 (sprint 19) by a build helper; not yet
reviewed.

- **What the Gateway now does.** A model's `n_batch` gives `--batch-size`
  of the largest of `n_batch`, 2 and the request slots the model server
  takes (`-np`/`--parallel`/`--n-parallel` in `extra_args`, else
  `parallel`, else its own number: 4, or 1 when the help lacks
  `--kv-unified`, ruling 4); `n_ubatch` gives `--ubatch-size`;
  `ctx_checkpoints` gives `--ctx-checkpoints`, or `--swa-checkpoints` on
  an older build, else an information line; `cache_ram` gives
  `--cache-ram` or an information line (S-11.9). `memory_mapping`,
  `[local] pin_in_memory` and `reserve_ram` give S-11.10's memory options
  (`--load-mode`, else `--no-mmap`/`--mlock` on a build without it), take
  the memory options out of `extra_args` where S-11.10 says so in words
  (cited in `llama/options/memory.rs`), and remove the six `LLAMA_ARG_*`
  memory variables from the inherited environment (the model's `env`
  still sets them). An unread help counts as having S-11.9's options and
  `--load-mode`, but gives no locking for `pin_in_memory` (S-11.13). Each
  of these Gateway options is left out when `extra_args` set it (19.3's
  rule; only the names the spec gives). `[local] pin_in_memory` and
  `reserve_ram` are read at start-up and replaced by an apply, from the
  next load. A model server that exits while starting with `error:
  invalid argument: <arg>` or `error while handling argument "<arg>":
  <why>` fails the load with S-11.17's message, then `Last output:`.
- **Files:** `settings/model.rs` (the five keys, `Hold`), `settings.rs`;
  new `llama/options/batch.rs` and `llama/options/memory.rs` (with
  `batch-tests.rs`, `memory-tests.rs`, `common-tests.rs`: a split inside
  the area), `llama/options.rs`, `llama/options/given.rs`,
  `llama/extra_args.rs` (`read_option`), `llama/help.rs`
  (`default_parallel_slots`), `llama/output.rs` (`refusal`),
  `llama/server.rs`, `llama/server/command.rs`, `llama/load.rs`,
  `llama/loads/removed.rs`, `settings/apply/effects.rs`,
  `startup/services.rs`; the fake's `Start.refuse_at_start`
  (`gateway-fakes/src/llama/control.rs`, `run.rs`). Outside tests: new
  `gateway-conformance/tests/models/load_settings.rs`.
- **not-yet-built.txt:** closed S-11.9 and S-11.17; rewritten S-1.7,
  S-2.23, S-11.1, S-11.3, S-11.10 (only the card branches left) and
  S-11.13 (only S-11.12's fallback and the route left).
- **Left:** for feature 13, S-11.12 and S-11.10's branches for a model
  wholly on a card of its own; `pin_in_memory`'s never unloading for
  idleness is S-10.17's.

## Done: chat templates at load (milestone 19.5)

Feature 12. Built 2026-11-28 (sprint 19) by a build helper; not yet
reviewed.

- **What the Gateway now does.** A model's `chat_template` (blank is not
  set) is written at each start of its model server to
  `<home>/.runvil/runtime/chat-templates/override-<name>-<h>.jinja`
  (`<name>` keeps ASCII letters, digits, `-` and `.`, every other
  character `_`; `<h>` the first 8 hex digits of the name's SHA-256),
  rewritten only when its text changed (safe writer), and passed as
  `--chat-template-file` in place of `chat_template_file` (S-11.18). It
  is written per start, so a processor replay has it again. If it can't
  be written, a warning is logged and the model starts with its own
  template. It is deleted when the model stops: stop (unload, making
  room, the Gateway stopping), a noticed crash (before any new start),
  and a model server let go of; never a file the settings name.
  `extra_args` naming `--chat-template` or `--chat-template-file` still
  win (nothing written, nothing checked). Before every load the template
  that load would use is checked (S-11.20, S-11.21): on the load route and
  a request's restart first of all, before any stop, room or state change
  (checked again if an apply changed it meanwhile), refusing with 400
  `invalid_chat_template`; at start-up a refused model gets an error line
  and stays unloaded, and start-up goes on. `POST
  /admin/validate-chat-template` (S-11.22): key or cookie, scope `read`,
  checked on a blocking task. A changed `chat_template` shows
  `reload_required` (blank read as not set; checked inside only).
- **Files:** `settings/model.rs` (`chat_template`), `settings.rs`
  (`TEMPLATE_LIMIT` exported); `llama/options.rs` (`template_used`,
  `LoadOptions::template`; `of` takes the home and templates folders);
  new `llama/server/template_file.rs` (a split inside the area: writing,
  naming, deleting); `llama/server.rs`, `llama/load.rs`
  (`templates_dir`, crash deletion), `llama/loads.rs`, `download.rs`,
  `llama/models/launched.rs`, `startup/services.rs`; new
  `llama/template_check/at_load.rs` and `llama/template_check/routes.rs`
  with examples; `docs/openapi.json` and `web/src/types` regenerated.
  Outside tests: new `gateway-conformance/tests/models/template_at_load.rs`.
- **not-yet-built.txt:** closed S-11.18, S-11.20, S-11.22; S-11.19 left
  with only the Gemma 4 part (S-6.20); S-11.21 left with only a load
  route call giving a `chat_template` (19.7); S-1.7 and S-11.1 rewritten.
- **Left:** a `chat_template` given on the load route (19.7); the load
  route restarting a model whose template changed (S-10.7, 19.8; when
  loads are compared by command line, a changed text with the same file
  path must still count as a change).

## Done: GET /admin/llama/options (milestone 19.6)

Feature 12. Built 2026-11-28 (sprint 19) by a build helper; not yet
reviewed.

- **What the Gateway now does.** `GET /admin/llama/options` (S-11.14):
  this computer only, key or sign-in cookie, scope `read`. It lists every
  option name the model server's `--help` gives (each alias apart) with
  its description, read as S-11.14 says (the rest of the block's first
  line after the names and any one-word value placeholder, joined with the
  block's indented lines by single spaces; blocks saying "argument has been
  removed" left out; `----- ... -----` lines name nothing); `switch_flags`;
  `managed` (S-11.15's list, sorted); `max_bytes` and
  `windows_command_budget`; `default_parallel_slots` and
  `parallel_slots_clamped`; `probe_ok`. The help is the same reading loads
  use (S-11.13: once per program file, 10 seconds, no retry, the owner's
  answer of 2026-11-28), read on a thread that may block. The route never
  waits for start-up or an install and never fails because of the model
  server: no program yet, none found, one that cannot start, prints
  nothing or times out all give `probe_ok` false with empty `flags` and
  `switch_flags`. `managed_only` takes exactly `true`, `false`, `1`, `0`,
  `yes`, `no`, `on`, `off` (else 400 `malformed_request`, `param`
  `managed_only`); `true` does not ask the model server.
- **Files:** new `llama/help/flags.rs` (with `flags-tests.rs`; S-11.14's
  block reading), `llama/help.rs` (`option_head`, `Help::flags`,
  `switch_flags`, `was_read`); `llama/routes.rs` (the route; new
  `routes-tests.rs`, `examples/get_llama_options.json`);
  `llama/loads/provisioning.rs` (`Loads::help_now`); the route table
  test; `docs/openapi.json` and `web/src/types` regenerated;
  `web/tests/try-it-guard.test.ts` ("reading", 108 routes). Outside tests:
  new `gateway-conformance/tests/llama/options_route.rs`, registered in
  `tests/llama.rs`, whose test file registrations lost their blank lines
  (rustfmt then sorted them) to stay under 500 lines.
- **not-yet-built.txt:** closed S-11.14; S-11.13 left with only S-11.12's
  fallback (feature 13).
- **Left:** the page's editor of extra options using this route is
  S-20.30's (feature 36); the real help read is checked in 19.9.

## Done: load settings on the load route (milestone 19.7)

Feature 12. Built 2026-11-28 (sprint 19) by a build helper; not yet
reviewed.

- **What the Gateway now does.** `POST /admin/load-model` takes the load
  settings S-11.1 marks "yes" that section 11 covers: `gpu_layers`,
  `cache_type_k`, `cache_type_v`, `n_batch`, `n_ubatch`, `ctx_checkpoints`,
  `cache_ram`, `memory_mapping` and `chat_template`. In S-10.5's order the
  model is found, then the settings are checked as S-11.2 says, every
  problem listed in S-11.1's order and joined by `; ` in a 400
  `invalid_load_settings`; a `chat_template` the call gives is checked by
  S-11.20 on a blocking task and one that fails is one of those problems,
  `Chat template can't be used: Line <n>: ...` (S-11.21, the conductor's
  ruling). Nothing is then stopped, loaded or remembered, and the model's
  state is unchanged (S-10.28). Every call decides the layers (S-11.7):
  left out, `null` or `"auto"` is fitting, `-1` is S-10.29's, and a whole
  number is read loosely (`7.0`, `" 7 "`, `"7.00"`, `"+7"`, `"1_000"`).
  What a call gives is kept in memory for the model's later loads, by a
  call, a request or the start-up profile, from the moment the call
  begins: the layers always, the other settings when the call sets any
  (replacing all of the last call's). When the call fails for any reason
  only its own settings are dropped; the call's load runs on a task of its
  own, so this happens even when its caller goes away (S-10.6). Calls for
  one model are numbered and load in the order they began (a later one
  waits for an earlier one to end, S-10.4); a failed call never undoes a
  later call's settings (review fix). A call whose load task breaks off
  ends as failed all the same (a drop guard), so no later call waits on it
  for ever.
- **Proposed decision (the conductor's ruling, 19.7 review):** an unload
  that cancels a model's load (S-10.9), or finds only load route calls
  waiting for it, also ends every call under way for that model with the
  same answer, 503 `load_cancelled`, dropping their settings as failed
  calls (S-10.6); the model stays unloaded, never loaded again by a
  waiting call. An apply
  removing the entry forgets them (S-10.27). `reload_required` compares
  against the settings in effect. Workshop's plain `{"model": ...}` body
  still loads, with the entry's settings and fitting for the layers.
- **Files:** new `llama/loads/body.rs` (the body, its settings, the
  load route's load and roll-back) with `body-tests.rs`, taking `parse`
  and the request shapes from `llama/loads/routes.rs`; new
  `llama/models/remembered.rs` with tests; `llama/models.rs`,
  `llama/models/launched.rs`; `llama/loads.rs` (the settings in effect;
  `Loads::load` folded into `load_noting`) with `run`, `blocking_load` and
  `check_files` moved to `llama/loads/files.rs` (a split inside the area);
  `download.rs` (start-up uses the settings in effect); tests in
  `loads/gate.rs`, `loads/hold.rs`, `template_check/at_load-tests.rs`;
  `docs/openapi.json` and `web/src/types` regenerated. Outside tests: new
  `gateway-conformance/tests/models/load_route_settings.rs`
  (`applied.rs`'s `config` and `stage_and_apply` now shared).
- **not-yet-built.txt:** closed S-10.27, S-11.2, S-11.21; rewritten
  S-10.5, S-10.6 (`load_settings` and the restart parts, 19.8), S-10.7,
  S-10.28, S-10.29, S-11.1, S-11.7 (`n_cpu_moe`, section 12; a plain
  call restarting a running model, 19.8), S-11.18. Outside tests also in
  new `tests/models/load_route_races.rs`.
- **Left:** the load route starting a ready model again when its
  settings differ (S-10.7, 19.8; until then a successful call to a ready
  model is kept and shows `reload_required`); `load_settings` in the
  model's details (S-9.17, 19.8); the load route's keys of sections 12,
  14, 15 and 22 (`n_cpu_moe`, `gpus`, `tensor_split`, `engine`, ...) are
  ignored until their features.

## Done: reload_required by command line and the model's details (milestone 19.8)

Feature 12. Built 2026-11-29 (sprint 19) by a build helper; not yet
reviewed.

- **What the Gateway now does.** Two loads count as the same when they
  would start the model server with the same command line and environment
  (S-11.3). At each start the Gateway keeps what the options were worked
  out from (the build's help, `[local]`'s memory settings, the folders)
  and the options and environment that came out; `reload_required` and the
  load route work the options out again for the settings in effect now
  with those same inputs and compare, with `source` as written (the
  conductor's rulings: `[local]` changes take effect at the next load and
  never set `reload_required`). So `-1` and `"auto"` (both `--fit on`
  today), a memory format that is not passed, or `chat_template_file`
  under a `chat_template` change nothing, while a changed template text in
  the same file does (S-11.18). A load route call to a `ready` model whose
  start would differ, or with `reload: true`, stops it as an unload without
  `force` does (409 `model_busy` while it answers a request, nothing kept)
  and starts it again, keeping a processor fallback (S-10.7, S-11.7,
  S-13.39); a start that then fails leaves it stopped, and the next load
  uses the earlier settings (S-10.6). Otherwise the call answers at once.
  Loads by a request (S-1.17) never restart a ready model. `GET
  /admin/model-info`'s `load_settings` shows the settings in effect (the
  entry, or the entry a model found on disk loads with, then what calls
  keep): `context`, `gpu_layers` as `"auto"`, -1 or a number (proposed
  decision: as the settings write it), `parallel`, `extra_args` as
  written, `gpus` and `tensor_split` `null` until feature 13; never `env`.
- **Files:** `llama/options.rs` (`Inputs`, `LoadOptions::same_start`);
  `llama/models/launched.rs` (`Launched`, `runs_otherwise`), `llama/models.rs`;
  `llama/load.rs`; `llama/loads.rs`, `llama/loads/routes.rs` (route words);
  new `library/load_settings.rs` with tests (a split inside the area,
  since `library-tests.rs` is at 500 lines); `library.rs`,
  `library/target.rs`; the library's unused `Known.context` removed
  (`library/known.rs`, `disk.rs`, `disk/others.rs` and two test files);
  the model-info example; `docs/openapi.json` and `web/src/types`
  regenerated. Outside tests: new
  `gateway-conformance/tests/models/load_route_restart.rs` (registered in
  `tests/models.rs`, whose last registrations lost their blank lines to
  stay under 500).
- **not-yet-built.txt:** closed S-10.6 and S-11.18; rewritten S-9.17
  (`recommended_sampling`; `gpus`, `tensor_split`), S-10.7 (status, cards),
  S-10.10, S-11.1 (sections 6, 12, 14, 15, 22), S-11.3 (sections 6, 12,
  14, 15), S-11.7 (`n_cpu_moe`), S-11.19 (Gemma 4 only).
- **Left:** `reload_required` in `/admin/status` (S-10.25); cards in the
  comparison and in `load_settings` (feature 13).

## Done: real-model check (milestone 19.9)

Feature 12. Run 2026-11-29 (sprint 19) by a build helper, alone (no
quick tests at the same time); not yet reviewed.

- **The files.** llama.cpp `b12503`, `llama-b12503-bin-win-vulkan-x64.zip`
  from the official ggml-org release (38,603,975 bytes; matched the
  published digest `sha256:6c83027548f9…d118`; `--version`: build 12503,
  commit 4577932fa), and `ggml-org/Qwen3-1.7B-GGUF`
  `Qwen3-1.7B-Q4_K_M.gguf` (1,282,439,264 bytes; matched Hugging Face's
  SHA-256 `d2387ca2…c7b5`), both in one new folder under `%TEMP%`
  (166 GB free first), deleted afterwards and checked gone; no `rgw-*`
  folder and no model server or Gateway left.
- **New tests** (`gateway-conformance/tests/models/real_load_settings.rs`,
  registered in `real.rs`, which gained `launch` and `start_with` for
  lines added to the model's entry): a model's batch and memory settings,
  `extra_args` and `env` reach the real model server and it starts with
  them (`--batch-size 256 --ubatch-size 128 --ctx-checkpoints 4
  --cache-ram 512 --load-mode mmap`, `extra_args` last, the Gateway's own
  `-c` left out, no `--kv-unified`; the `env`'s `LLAMA_ARG_N_PARALLEL=2`
  gave two slots, so the listed context is 2,048, the model server's own
  per slot of `extra_args`' 4,096); a `chat_template` written at launch,
  passed as `--chat-template-file`, reported back by the model server
  (thinking `never`, the model's own template is switchable), a chat
  answered, the file gone after unload; an unknown option and a value that
  is not a number give S-11.17's two messages (log and 502); `GET
  /admin/llama/options` reads the real help (`probe_ok` true, `-c` and
  `--ctx-size` with the same description, `--metrics` a switch, 4 default
  slots); a load route call starts the real model again only when its
  start differs or with `reload: true`, the old model server's port then
  closed, `reload_required` false, and `load_settings` as S-9.17 says.
- **Results.** The whole real suite, one test at a time: 14 passed in
  118 s (the network test skips itself without its switch). No bug found
  in 19.3 to 19.8. Seen on this build: Vulkan sets flash attention off by
  itself for the 8-bit memory ("not supported, set to disabled"), as
  before; not the Gateway's.
