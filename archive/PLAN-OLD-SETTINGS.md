# Plan for "What old settings need"

Written 2026-11-22 by a planning helper. Nothing here is built yet.
ROADMAP-ORDER.md group 3 and its "Order change of 2026-11-22" (your
answers): only the parts of features 10 and 12, and one piece of 23, that a
`gateway.toml` written for the old Gateway relies on (C-12.3; S-2.32's key
list). Feature 11 adds nothing here. Spec read at `gateway-spec@4a7197d`.

## In short (for the owner)

- **Today** an old `gateway.toml` loads and every key in it is checked,
  but many `[[local_model]]` keys do nothing yet: the model list always
  says "chat", an empty description and no capabilities, and the model
  server is started without the entry's own load settings.
- **This group makes them work:**
  1. **The model list** (`/v1/models`, what Workshop and the Harness read)
     shows each entry's `kind`, `description`, `parallel_tool_calls`,
     `max_output` and `default_temperature`. Embedding and classifier
     models say they never think. One visible effect: an entry marked
     `kind = "embedding"` no longer appears in Workshop's chat picker, as
     Workshop's own rule says.
  2. **Load settings** reach the model server: request slots (`parallel`),
     graphics-card layers (`gpu_layers`, including 0 for the processor only
     and -1 for "let llama.cpp decide"), `flash_attention = false`, the
     longest reply (`n_predict`), the two memory formats each on its own,
     and a chat template file (`chat_template_file`), with its safety
     checks (no network paths, no other apps' private folders).
  3. **A model given by an `https` link with a checksum** downloads on its
     first load, is checked against the checksum, and loads.
- **Four parts** (3a to 3d), one helper session each, matching the
  roadmap's 3 to 4 sessions.
- **The page:** nothing new to see, so no sketch is needed. A link model's
  Load button now works instead of failing.
- **Your answers needed:** question 1 (before 3d: a checksum on a Hugging
  Face model name becomes an error, which could stop an old file loading)
  and question 2 (before 3d's outside test: a test-only setting so the
  test never uses the internet). The others have a safe recommendation
  the helpers can follow unless you say otherwise. No new library, no new
  area, nothing touching Windows settings.

## 1. What exists

- **Settings:** `settings/keys.rs` already checks every `[[local_model]]`
  key (S-11.2's and S-9.2's messages); `settings/rules.rs` has `max_output`
  not above `context`. `settings/model.rs`'s `LocalModel` reads only
  `name`, `source`, `context`, `thinking` and the two memory formats.
  Path checks: `settings::is_network_path`, `network_path_problem`,
  `protected::is_private`, `private_problem`.
- **Model servers:** `llama/server.rs` `arguments()` gives the fixed start
  (S-1.7), `-c`, `--fit on`, then `llama/load.rs`'s `build_options`
  (`help::flash_attention`, `help::memory_formats`, which already takes a
  flash-attention flag, `help::start_up_defaults`). Only `LLAMA_API_KEY` is
  set in the environment. `fallback::processor_options()` already strips
  `--fit` and layer options for a processor replay.
- **The list:** `llama/models/list.rs` always writes `chat`, `""`, `false`,
  `false`; `llama/models.rs`'s `Listing` holds context and thinking;
  `llama/template.rs` has `Thinking::of(setting, template)`.
- **Links:** `library/target.rs` has `Source::Link`; `llama/loads.rs`
  `check_files` refuses it; `library/known.rs` `entry()` skips it.
  `download/fetch.rs` resumes, tries 4 times and checks SHA-256, but only
  for Hugging Face addresses with a known size; `hub::may_carry_token`
  already keeps the token to the Hugging Face address.
- **Fakes:** the fake llama-server records each start's full arguments
  (`RunRecord.args.argv`) and its `/props` reports `--parallel`'s slots. It
  does not know `-n`/`--n-predict` or `--chat-template-file` (it would read
  `-1` as an option) and does not record `CUDA_VISIBLE_DEVICES`. The fake
  HF and `gateway-fakes/src/http.rs` serve files with ranges.
- **Outside tests:** `tests/old_settings.rs` loads
  `old_settings/old-format.toml` (every old key; checks only
  `/admin/profiles`); `tests/models.rs`'s `setup()` starts the fake with
  entries for GGUF stand-in files.

## 2. The parts, in build order

Every part: tests first, named with the ID; lines in `not-yet-built.txt`
shrink to say exactly what is left for "local model extras" (ROADMAP-ORDER,
"Things to watch"); the module docs in `settings.rs` and `llama/server.rs`
say which keys are now used; a fresh helper reviews each part. All new
files sit inside existing areas.

### 3a. The model list fields (feature 10's part)
- **IDs:** S-9.2 (the entry keys `kind`, `description`,
  `parallel_tool_calls`, `max_output`, `default_temperature`; `images`
  stays false until pictures work, feature 19), C-5.1 (the same part),
  S-6.21 (`never` for `kind` `embedding` or `classifier`), C-12.3.
- **Files:** `settings/model.rs` reads the five keys and `images`
  (`LocalModel` derives `Eq`; `default_temperature` is a number, so drop
  `Eq` or keep the value as read). New `llama/models/fields.rs` (the
  entry's list fields, kept with the listing; `models.rs` is at 469 lines).
  `llama/models/list.rs` writes them, `max_output` and
  `default_temperature` only when set. `llama/load.rs` builds them and
  passes the kind to `Thinking::of` (embedding and classifier: `never`).
  `library/target.rs` `downloaded_entry` takes the defaults (`chat`, `""`).
  `cargo xtask docs` refreshes `docs/openapi.json` and the page's types.
- **Fakes:** none.
- **Tests first (inside):** `s9_2_entry_kind_description_and_capabilities_are_listed`,
  `s9_2_max_output_and_default_temperature_left_out_when_not_set`,
  `s9_2_a_model_found_on_disk_takes_the_defaults`,
  `s9_2_images_stays_false_until_pictures_work`,
  `s6_21_embedding_and_classifier_kinds_report_never_whatever_the_template`,
  and, if not already there by ID, `s9_2_each_key_check_has_its_message`.
  **Outside** (new `tests/models/old_list.rs`):
  `c5_1_s9_2_c12_3_an_old_entry_shows_its_list_fields`,
  `s6_21_c5_2_an_embedding_entry_is_listed_with_thinking_never` (the
  fake's template is a thinking one; the list still passes the Harness
  catalog check of `tests/models/harness_client.rs`).

### 3b. Load settings on the command line (feature 12's part)
- **IDs:** S-11.5; S-11.6 (the entry's value); S-10.29 (the entry's
  value); S-11.8 and S-11.25 (`flash_attention = false`, `n_predict`, the
  two formats each on its own, `gpu_layers = 99`, left-out keys); S-11.1
  and S-11.2 (these keys); S-11.3 (their order); S-1.7 (the environment
  for `gpu_layers = 0`).
- **Files:** `settings/model.rs` reads `parallel`, `gpu_layers` (auto,
  layers, -1), `flash_attention`, `n_predict`. New `llama/options.rs`: the
  load's options in one order after the fixed start: `-c`, `--parallel`,
  layers (`--fit on`; or `--n-gpu-layers <n> --fit off`), flash attention
  (`on`, or `off` when the entry says false), the memory formats (value as
  `f16` when flash attention is off), `--n-predict` (not for -1), then
  3c's template file, then `help::start_up_defaults`; plus the extra
  environment (`CUDA_VISIBLE_DEVICES=-1` for 0 layers). `llama/help.rs`
  `flash_attention()` takes the entry's choice. `arguments()` moves from
  `llama/server.rs` (451 lines) to new `llama/server/command.rs`, which
  also sets the environment; `Launch` carries options and environment.
- **Fakes:** `gateway-fakes/src/llama/args.rs` reads `-n`, `--n-predict`
  and `--chat-template-file` as taking a value and lists them in `HELP`;
  `RunRecord` gains `cuda_visible_devices` (absent when not set).
- **Tests first (inside, `llama/options-tests.rs`):**
  `s11_5_parallel_gives_parallel_and_left_out_gives_none`,
  `s11_6_layers_by_hand_give_n_gpu_layers_and_fit_off`,
  `s11_6_zero_layers_hide_nvidia_cards_from_the_model_server`,
  `s11_6_auto_or_left_out_gives_fit_on`,
  `s10_29_minus_one_leaves_placement_to_llama_cpp`,
  `s11_25_flash_attention_false_gives_off_and_an_f16_value_format`,
  `s11_25_flash_attention_false_on_a_bare_flag_build_is_left_out`,
  `s11_25_n_predict_minus_one_is_not_passed`,
  `s11_25_the_two_memory_formats_each_on_its_own`,
  `s11_3_s1_7_load_options_in_order_after_the_fixed_start`,
  `s13_38_a_processor_replay_drops_hand_chosen_layers`;
  settings: `s11_1_left_out_keys_take_this_specs_defaults`.
  **Outside** (new `tests/models/old_load.rs`):
  `c12_3_s11_25_an_old_entry_starts_the_model_server_with_its_settings`
  (`parallel = 2`, `gpu_layers = 99`, `flash_attention = false`,
  `cache_type_k = "q8_0"`, `cache_type_v = "q4_0"`, `n_predict = 512`: the
  fake's recorded arguments, in order, and no `--fit on`),
  `s11_6_gpu_layers_zero_runs_on_the_processor_only`,
  `s10_29_gpu_layers_minus_one_passes_no_layer_count`,
  `s11_1_an_entry_without_load_keys_passes_none_of_them`.
  **Real model, optional, run alone:** one check in
  `tests/models/real_loads.rs` that the pinned llama.cpp build starts with
  `--flash-attn off --n-predict 512 --parallel 2`.

### 3c. A chat template file (feature 12's part)
- **IDs:** S-11.19; S-2.18 and S-2.19 (their `chat_template_file`
  lines); S-2.4 (its check); S-11.3 and S-1.7 (its place); S-2.5's log
  line for `builtin:` values.
- **Files:** `settings/model.rs` reads it (blank = not set). New
  `settings/model_paths.rs`: not text, a network or device path (text
  only), another app's private folder (text after `.` and `..`); the
  `builtin:` log line, once per model. `llama/options.rs` adds
  `--chat-template-file <the path as written>`. `startup/places.rs` lists
  the file for the test safeguard (R-41.3), so a test build refuses one
  outside the temporary folder.
- **Fakes:** as 3b.
- **Tests first (inside):** `s11_19_a_template_file_is_passed_as_written`,
  `s11_19_blank_is_not_set`, `s11_19_builtin_is_accepted_logged_once_not_passed`,
  `s11_19_not_text_is_a_problem`,
  `s2_18_s11_19_a_network_template_file_is_refused_from_its_text`,
  `s2_19_s11_19_a_template_file_in_a_private_folder_is_refused` (the path
  as text; no such folder is made).
  **Outside** (new `tests/models/old_template.rs`):
  `c12_3_s11_19_an_old_template_file_reaches_the_model_server` (file in
  the test folder, unchanged after), `s11_19_s2_18_a_network_template_file_stops_start_up`
  (`//server/share/t.jinja`, refused from its text as
  `tests/found/scan.rs` already does).

### 3d. A model given by an `https` link with a checksum (feature 23's piece)
- **IDs:** S-18.37 (the model's own `source`; its checks for all three
  tables), S-18.35 (the file's name in the progress text), S-11.25's
  `sha256` line, C-12.3.
- **Files:** new `settings/pins.rs` (S-18.37's four problems, for the
  entry, its projector and its helper-model tables). New
  `download/link.rs`: where a link's file goes (question 3), reusing a copy
  that matches its pin, fetching again one that does not, token only for
  the Hugging Face address (`hub::may_carry_token`). `download/fetch.rs`
  learns to fetch a full address whose size comes from the answer.
  `llama/loads/files.rs` downloads a `Source::Link` and checks a path
  source's pin before each load; `llama/loads.rs` drops the "cannot be
  loaded yet" refusal; `download.rs` does the same for start-up loads;
  `library/known.rs` shows the link's file once it is there (location
  `gateway`, not removable, as today). Fix our own fixture
  `old_settings/old-format.toml` as question 1 says.
- **Fakes:** the link server is the fake HF's or `http.rs`'s ranged file
  serving, on loopback (question 2).
- **Tests first (inside):** `s18_37_each_config_problem_has_its_message`,
  `s18_37_two_links_with_one_file_name_never_collide`,
  `s18_37_a_matching_copy_is_used_without_fetching`,
  `s18_37_a_copy_that_no_longer_matches_is_fetched_again`,
  `s18_37_a_wrong_download_fails_with_the_pin_reason`,
  `s18_37_a_path_with_a_pin_is_checked_before_each_load`,
  `s18_37_no_token_unless_the_link_is_hugging_faces`,
  `s18_35_a_pinned_link_shows_its_file_name`.
  **Outside** (new `tests/download/link.rs`):
  `s18_37_c12_3_a_pinned_link_downloads_and_loads` (after question 2),
  `s18_37_a_plain_http_link_stops_start_up`,
  `s18_37_a_mismatched_pin_fails_the_load_with_502`.

## 3. The page

Nothing new. The list fields are for programs; the Local page already
shows a link model and its Load button, which now works. The committed
OpenAPI copy and the page's generated types change with 3a (feature 38a's
check) but nothing on screen does. No sketch needed.

## 4. Questions (each with a recommendation)

1. **Ask before 3d: a checksum on a Hugging Face model name.** S-18.37
   makes `sha256` with an `org/repo:QUANT` source a problem that stops
   start-up. Our own old-format test file has exactly that (written by an
   earlier helper, not taken from the old Gateway). If real old files do
   this too, they would stop loading after 3d, against C-12.3's promise.
   No document says what the old Gateway allowed. *Recommendation:*
   follow S-18.37, move the fixture's pin onto a link source, and ask the
   spec side whether old files ever pinned a repo name. Its projector's
   `source = "auto"` with a pin: the spec names no problem, so accept it.
2. **Your OK before 3d's outside test: a stand-in for an `https` server.**
   The rule allows only `https` links, and a local test server has no
   certificate the Gateway trusts. *Recommendation:* a test-only setting
   (R-49), `RUNVIL_GATEWAY_TEST_LINK_ORIGIN`: in test builds only, an
   `https` link is fetched from this loopback address instead, keeping
   its path; release builds ignore it. The other way needs certificate
   libraries (a new library: a hard stop) and is not proposed. Until you
   agree, 3d is built with inside tests and the outside refusal tests.
3. **Where a link's file goes** (the spec says only "into the models
   folder, one place per link"). *Recommendation:*
   `<models folder>/.runvil-links/<first 16 hex digits of the link's
   SHA-256>/<the link's file name>`: never a Hugging Face org name, deeper
   than the "files put in by hand" search (S-19.8), and like the Ollama
   link folders (S-19.12).
4. **`flash_attention = false` on an old build whose help shows a bare
   `--flash-attn`.** *Recommendation:* leave the option out (off is those
   builds' default); with an unreadable help, pass `--flash-attn off`, as
   S-11.13 treats S-11.8's options. The spec mostly settles this.
5. **`gpu_layers = -1`'s options.** S-10.29 says llama.cpp places the model
   alone, with no plan. *Recommendation:* `--fit on` and no layer count,
   the same as "auto" today; the difference (never a plan) shows once
   fitting (feature 13) exists.
6. **`kind = "embedding"` with `thinking = "switchable"`.**
   *Recommendation:* list `never` (S-6.21: embedding and rerank models
   report never); add no new check, which would be an extra.
7. **The wording of the template-file refusals.** S-2.18 gives
   `model "<name>": <what> (<path>) is a network or device path; ...` for
   a model's path; S-2.19 gives no model form. *Recommendation:* use the
   `model "<name>": chat_template_file (<path>) ...` form for both. The
   `builtin:` log line reuses S-2.5's "is accepted but has no effect in
   this Gateway".
8. **The "Before 12" question (trying a failed `--help` read again,
   LATER.md).** It does not block this group: only flash attention and
   the memory formats depend on the help, and S-11.13's unread-help rule
   already covers them. *Recommendation:* leave it before "local model
   extras", as ROADMAP-ORDER says.

**Hard stops:** none if these are taken. Question 2's other way (local
certificates) would need a new library.

## 5. Test safety

- Temporary folders only, made per test and removed after (`TestHome`).
  The fake llama-server only; GGUF stand-in files of a few bytes; the
  chat template file is made in the test folder and checked unchanged.
- The `https` test uses a local fake server on loopback through question
  2's stand-in; never the internet. `[hf] base_url` stays `NO_HF` except
  where the fake HF is the link server. Downloads are a few bytes, so the
  3 GB rule does not come into it.
- Network paths are only ever text (`//server/share/...`), refused before
  any file call, as the existing scan-folder test does; nothing contacts
  another computer, so no Windows sign-in can be triggered. Private-folder
  paths are text too; no `.unsloth` folder is made.
- `CUDA_VISIBLE_DEVICES` is set only for the fake's process, by the
  Gateway under test; the test environment (`env.rs`) passes none in.
- The optional real-model check runs alone, never beside the quick tests.

## 6. The 500-line limit

Near the limit: `llama/models.rs` 469, `llama/loads.rs` 472,
`llama/server.rs` 451, `download/fetch.rs` 255 (grows), conformance
`tests/models.rs` 469 and `tests/download.rs` 460 (each gains only `mod`
lines), `tests/llama.rs` 499 (not touched). Plan: new code in new files
(`llama/models/fields.rs`, `llama/options.rs`, `llama/server/command.rs`,
`settings/model_paths.rs`, `settings/pins.rs`, `download/link.rs`; inside
tests in matching `-tests.rs` files; outside tests in
`tests/models/old_*.rs` and `tests/download/link.rs`). All inside existing
areas: no approval needed; each summary mentions the splits.

## Done: 3a

Behind the scenes only; nothing on the page changed. The answer of
`GET /v1/models` changed (new fields), so its description, example, the
committed `docs/openapi.json` and the page's types were refreshed
(`cargo xtask docs`; `web/src/types/api.ts` is now 497 lines).
- **The model list shows each entry's own fields (S-9.2, C-5.1, C-12.3):**
  `kind` (the entry's `kind`, else `chat`), `description` (else `""`),
  `parallel_tool_calls` (else `false`), and `max_output` and
  `default_temperature` only when the entry sets them, after
  `parallel_tool_calls`. A model found on disk has no entry and takes the
  defaults. An old `gateway.toml` entry's keys now reach the list.
- **`images` stays `false`** whatever the entry says, until pictures work
  (feature 19). The `images` key is checked but not read yet.
- **Embedding and classifier models never think (S-6.21):** an entry with
  `kind = "embedding"` or `"classifier"` is listed with `thinking: never`,
  whatever its template or its own `thinking` key (decision 333). Workshop
  leaves such a model out of its chat picker (C-5.2); the Harness client
  still takes the whole list.
- **Tests that failed first:**
  `s9_2_entry_kind_description_and_capabilities_are_listed`,
  `s6_21_embedding_and_classifier_kinds_report_never_whatever_the_template`
  (inside) and, from outside (`tests/models/old_list.rs`),
  `c5_1_s9_2_c12_3_an_old_entry_shows_its_list_fields` and
  `s6_21_c5_2_an_embedding_entry_is_listed_with_thinking_never`. These
  passed at once, guarding what was already true or built with the list
  change: `s9_2_max_output_and_default_temperature_left_out_when_not_set`,
  `s9_2_images_stays_false_until_pictures_work`,
  `s9_2_a_model_found_on_disk_takes_the_defaults` and
  `s9_2_each_key_check_has_its_message` (the key checks were already
  there; now tested by their ID).

Files: new `llama/models/fields.rs` (+ `fields-tests.rs`), a split inside
the llama area; changes in `settings/model.rs` (the five keys; the entry
now has `Default`, and the settings drop `Eq` because
`default_temperature` is a number), `settings.rs` (module notes),
`llama/models.rs`, `llama/models/list.rs`, `llama/models/usage.rs`,
`llama/models/routes.rs` and its example, `llama/template.rs`
(`Thinking::of` takes the kind), `llama/load.rs`, `library/target.rs`;
test files that build entries now use `..LocalModel::default()`.
Conformance: new `tests/models/old_list.rs`. No new library.

not-yet-built.txt: S-9.2 and C-5.1 now name only `images` (and, for
S-9.2, S-9.16's file rules, `quant`, `native_context`, `max_context` and
public names); S-6.21 names only models known as embedding or rerank by
S-9.16's file rules, and online models; S-9.16 and C-11.3 reworded.

## Done: 3b

Behind the scenes only; nothing on the page changed.
- **An entry's load settings now reach its model server**, after the
  fixed start and in this order: `-c` (context), `--parallel` (request
  slots, S-11.5), the layers (S-11.6), flash attention, the memory
  formats, `--n-predict` (longest reply, S-11.25), then the start-up
  defaults. Left out, each key passes nothing new (S-11.1), so a file
  without them starts exactly as before.
- **Layers:** `gpu_layers = 99` (any count) gives `--n-gpu-layers 99
  --fit off`; `0` also hides NVIDIA cards from that model server only
  (`CUDA_VISIBLE_DEVICES=-1` in its environment); `-1`, `"auto"` and left
  out give `--fit on` (decision 332). A count or -1 also means the
  processor fallback does not apply (S-13.35's "no `gpu_layers` set").
- **`flash_attention = false`** gives `--flash-attn off`, so a compressed
  value format is given as `f16`; on an older build whose help shows a
  bare `--flash-attn` the option is left out (decision 331).
- **`n_predict`**: any value but -1 gives `--n-predict <n>`. The two
  memory formats are each passed on their own.
- **The model list's description** (`docs/openapi.json`, the page's
  types): `max_output` and `default_temperature` are no longer described
  as possibly `null`; they are left out when not set, and `max_output` is
  at least 1.
- **Tests that failed first:** from outside (`tests/models/old_load.rs`),
  `c12_3_s11_25_an_old_entry_starts_the_model_server_with_its_settings`
  and `s11_6_gpu_layers_zero_runs_on_the_processor_only`. Passed at once,
  guarding what was already true: `s10_29_gpu_layers_minus_one_passes_no_layer_count`
  and `s11_1_an_entry_without_load_keys_passes_none_of_them`. The inside
  tests (`llama/options-tests.rs`, `settings/model-tests.rs`,
  `llama/server/command-tests.rs`, one in `fallback/when-tests.rs`) were
  written before the code they call existed.
- **Not done:** the optional real-model check (a helper may not run a
  real llama-server); `load_settings` in a model's details (S-9.17) still
  shows only the context.

Files: new `llama/options.rs` (+ tests) and `llama/server/command.rs`
(+ tests; the command line moved out of `llama/server.rs`), new
`settings/model-tests.rs`; changes in `settings/model.rs`, `settings.rs`,
`llama/help.rs`, `llama/load.rs`, `llama/server.rs`, `llama/fallback.rs`,
`llama/fallback/when.rs`, `llama/models/list.rs`. Fake: reads
`-n`/`--predict`/`--n-predict` and `--chat-template-file`, lists them in
its help, and records `CUDA_VISIBLE_DEVICES`. No new library.

Review fixes (3b):
- `gpu_layers = true` (or `false`) now gets S-11.2's message
  "`gpu_layers`: Expected a number, got a boolean." (test
  `s11_2_gpu_layers_true_or_false_is_a_boolean_where_a_number_belongs`;
  not named for S-11.7, whose load route is not built yet).
- `--fit` is now given only when llama.cpp's help lists it, or when the
  help can't be read (then as if listed, the rule already used for flash
  attention and the memory formats, S-11.13). Layers chosen by hand still
  give `--n-gpu-layers` (tests `s11_3_s11_6_s11_13_fit_is_given_only_when_the_build_has_it`
  inside and `..._fit_is_given_only_when_the_help_lists_it` outside).
- New outside test: the Gateway's own automatic Vulkan build crashing
  with `gpu_layers = 99` or `-1` is not replayed on the processor
  (`s13_35_s11_6_s10_29_an_entrys_gpu_layers_are_never_replayed_on_the_processor`;
  seen failing with the entry's layers left out of the rule).
- A test's comment named decision 331 where 338 was meant; fixed.
- A real stop bug (KNOWN-PROBLEMS.md, sprint 12 entry): a second stop of
  a model server returned before the first had ended, so a clean stop could
  exit before a model server still loading was fully stopped. A second
  stop now waits (up to 6 seconds) for the first to end (new
  `llama/server/stopping.rs`; test
  `s1_20_s1_24_a_second_stop_waits_for_the_stop_under_way_to_end`, seen
  failing first).

## Done: 3c

Behind the scenes only; nothing on the page changed.
- **An entry's `chat_template_file` now reaches its model server**
  (S-11.19, C-12.3): `--chat-template-file <the path exactly as written>`,
  after `--n-predict` and before the start-up defaults (S-11.3, S-1.7). The
  Gateway never reads, writes or deletes the file; only the model server
  reads it. Blank means not set. A `builtin:` name passes nothing, and the
  log says once at start-up: `local_model "<name>".chat_template_file is
  accepted but has no effect in this Gateway` (S-2.5).
- **Checks at start-up (S-2.4):** not text gives `` local_model "<name>":
  `chat_template_file` must be a string ``; a path on another computer or
  a device (a mapped network drive included), or inside another app's
  private folder, stops start-up with `model "<name>": chat_template_file
  (<path>) ...` and S-2.18's or S-2.19's words (decision 334), judged from
  the text alone, so nothing is contacted.
- **Before each load** the path is judged again, since drives come and go:
  a network drive mapped since start-up is refused the same way; a drive
  letter with no device now (a network drive not connected) fails the load
  with `model "<name>": chat_template_file (<path>): Path does not exist`
  before the model server is started; and every link on the way is judged
  before anything follows it (a link that may not be followed gets the
  private-folder refusal). Only the links on the way are looked at, never
  the file.
- **Test builds** list each template file for the test safeguard, so one
  outside the temporary folder stops a test start (R-41.3).
- **Tests that failed first:** all the inside tests in
  `settings/model_paths-tests.rs` but `s11_19_blank_is_not_set` (which a
  stand-in already passed), `s11_19_s11_3_a_template_file_is_passed_as_written`
  and `r41_3_s11_19_template_files_are_places_the_safeguard_checks`; from
  outside, `c12_3_s11_19_an_old_template_file_reaches_the_model_server`,
  `s11_19_s2_18_a_network_template_file_stops_start_up`,
  `s11_19_s2_19_a_template_file_in_a_private_folder_stops_start_up`
  (`tests/models/old_template.rs`) and
  `r41_3_s11_19_safeguard_refuses_a_chat_template_file_outside_the_temporary_folder`
  (`tests/safeguard.rs`), each seen failing against the Gateway without
  this part.
- **Not done:** giving way to `chat_template` and to template options in
  `extra_args` (neither is read yet), the Gemma 4 template it would replace
  (S-6.20, not built), and `reload_required` for a changed value (S-10.7).

Files: new `settings/model_paths.rs` (+ tests); changes in
`settings/model.rs`, `settings/keys.rs` (S-11.19's message),
`settings.rs`, `llama/options.rs` (+ tests), `llama/load.rs`,
`startup/places.rs` (+ tests), `startup/config_file.rs`. Conformance: new
`tests/models/old_template.rs`, one test in `tests/safeguard.rs`. No new
library, no new area.

Review fixes (3c, milestone 12.9):
- The check before each load is now tested through a real load: a template
  file on a drive letter with no device fails the load with its reason,
  and no model server is started (`s2_18_s11_19_a_load_whose_template_file_has_no_device_starts_no_model_server`;
  seen failing with the check taken out).
- The path is judged exactly as it is passed to the model server, and also
  without surrounding spaces; either one refused refuses it. A path with a
  space before it (which the model server would read as a different,
  relative path) is refused (`s2_18_s11_19_the_path_is_judged_as_passed_and_as_trimmed`,
  seen failing first).
- The note on what is looked at was wrong: every part of the path, the
  file's own name too, is looked at with `symlink_metadata` (so a file
  that is itself a link is caught); nothing is opened, read or written.
  The link test now makes the file and checks it is unchanged.
- New: a junction in the test's folder into a folder named `.unsloth` is
  refused before a load (passed at once).
- The outside test now passes a path with a space, a `%` and a part
  starting with `-` (`Chat 100% -x/-y/chat.jinja`) and checks the fake
  got it as one argument (passed at once).
- The test safeguard no longer looks at the disk to recognise the real
  home written another way when the place is on another computer's drive
  or a drive letter with no device; such a place is refused from its text
  (`r41_3_s2_18_a_place_on_another_computer_s_drive_is_never_looked_at`,
  seen failing first).

## Done: 3d (milestone 12.11)

Behind the scenes only; nothing on the page changed (a link model's Load
button now works instead of failing).
- **A model given by an `https` link with a `sha256` pin (S-18.37, C-12.3)**
  downloads on its load (start-up or a load route) into
  `<models folder>\.runvil-links\<16 hex>\<file name>` (decision 330), is
  checked against its pin, and loads. A copy already there is used while
  it matches its pin; one that no longer does is fetched again. Resume,
  4 tries, cancel by unload and the progress text (naming the file,
  S-18.35) are those of other downloads; the size comes from the answer,
  and no more bytes than it are written. A file that fails its pin is
  never used: only the `.part` file the download wrote is deleted, and the
  load fails with 502 `model_load_failed` and S-18.5's words. The Hugging
  Face token goes only to the Hugging Face address (S-17.4). Every link on
  the way to the file is judged before anything follows it.
- **A file on this computer with a pin** is checked before each load;
  `<path> does not match its sha256 pin` fails the load (502) before the
  model server starts. The file is never changed.
- **Start-up checks (S-2.4)** for the entry and its projector and helper
  model tables: a plain `http://` link, an `https` link without a pin, a
  pin that is not 64 hexadecimal digits, and a pin beside an
  `org/repo:QUANT` source (the owner's answer, decision 345) each stop
  start-up with S-18.37's words. Our example old-format file moved its pin
  onto a new link entry outside the profile.
- **Test builds only** fetch a link from the loopback address in
  `RUNVIL_GATEWAY_TEST_LINK_ORIGIN` (R-49, decision 345), keeping its path;
  without one they fetch nothing. The real Gateway never reads it.
- **Tests that failed first:** every inside test in `download/link-tests.rs`
  and `settings/pins-tests.rs`, the old-format test
  (`s2_32_c12_3_every_key_of_the_existing_format_is_accepted`, until its
  pin moved), `s18_37_a_link_s_file_is_found_once_it_is_downloaded`
  (`library/target-tests.rs`), and all five outside tests in
  `tests/download/link.rs`, run against the Gateway without this part.
- **Not done:** the projector's and helper model's own links (neither
  table is read yet, S-14.34, S-15.30); the speed limit (S-18.12, not built
  for any download); a free-space check before a link's download (S-18.39
  is not built for any load).

Files: new `download/link.rs` (+ tests) and `settings/pins.rs` (+ tests);
changes in `download.rs`, `download/fetch.rs` (fetches any address, its
size from the answer), `settings.rs`, `settings/model.rs`,
`settings/rules.rs`, `settings/old-format.toml`, `llama/loads.rs`,
`llama/loads/files.rs`, `library/known.rs`, `library/target.rs` (+ a
test). Conformance: new `tests/download/link.rs`, the old-format fixture.
No new library, no new area.

Review fixes (3d, milestone 12.11), each test seen failing first:
- **Clear** keeps a link model's whole `.runvil-links\<16 hex>\` folder
  (its `.part` and pin too) while the model downloads, loads or runs
  (`s19_38_s18_37_a_link_model_s_download_keeps_its_folder`).
- **An unload stops a check at once:** the check of a link's copy and of
  a pinned file on disk asks the load's cancel between 1 MiB reads
  (`s18_2_s18_37_an_unload_stops_the_check_of_a_copy_at_once`,
  `..._of_a_pinned_file_at_once`, 16 MiB stand-ins).
- **One fetch per file:** two entries naming one link share a place; a
  second load waits, then uses the checked copy
  (`s18_37_two_loads_of_one_link_fetch_it_once`).
- **Redirects:** the real Gateway follows a link's redirect only to an
  `https` address, and checks again at fetch time that the link is
  `https`; test builds follow redirects only on this computer. A refused
  redirect is never requested and not retried
  (`s18_37_s17_4_a_redirect_that_leaves_https_is_not_followed`,
  `s18_37_the_real_gateway_fetches_only_https_links_and_keeps_to_https`).
- **No link or junction is followed inside the link's place**
  (`.runvil-links`, its folder, the file, `.part`, `.part.pin`): the load
  is refused with the private-folder words and nothing is read, written,
  renamed or deleted through it
  (`s18_37_s2_19_a_junction_in_the_link_s_own_place_is_never_followed`).
- **Device names:** `COM¹`–`COM³`, `LPT¹`–`LPT³`, `CONIN$` and `CONOUT$`
  (any case, with or without an extension) also get the fixed file name.
- **An unfinished file begun for another pin starts over:** the pin is
  kept beside it (`<file>.part.pin`) and removed once the file is placed
  or discarded
  (`s18_37_s18_4_an_unfinished_file_begun_for_another_pin_starts_over`).
- Not changed: the post-download checksum of any download (Hugging Face's
  too) still reads the whole `.part` before an unload is noticed; the size
  cap stays deferred (decision 353).

Files: new `download/link/place.rs` (split from `download/link.rs`, inside
the download area) and `download/link-more-tests.rs`; changes in
`download/hub.rs` (redirect rules), `download/fetch.rs`, `download.rs`,
`llama/loads/files.rs`, `library/known.rs` (+ the other places a model is
listed), `library/caches/keep.rs` (+ a test).
