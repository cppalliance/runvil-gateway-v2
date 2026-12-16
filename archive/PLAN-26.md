# Plan for feature 26: settings, staging, applying and saved keys

Written 2026-11-22 (sprint 12, milestone 12.15) by a planning helper. Nothing
here is built yet. ROADMAP-MENU.md feature 26; ROADMAP-ORDER.md group 5
("online models"), with the owner's answers of 2026-11-22 to problems 2
(feature 12's checks on staged extra options, `env` and chat templates) and
4 (feature 11's `reload_required` flag). Spec read at `gateway-spec@4a7197d`:
S-2.1 to S-2.17, S-2.20, S-2.28, S-2.32, S-2.33, S-10.7, S-10.23, S-10.27,
S-10.32, S-11.15 to S-11.24, S-20.20, S-20.21, S-20.41, S-3.15;
COMPATIBILITY.md C-7.4, C-8.2, C-8.4, C-8.5, C-10.4, C-11.2, C-12.1 to C-12.3.

## In short (for the owner)

- **Today** the Gateway reads `gateway.toml` once, at start. Nothing can
  change a setting while it runs, and a file with no key is refused.
- **Feature 26 adds**, behind the scenes: reading every setting through the
  Gateway (with where its value comes from and when a change takes effect);
  changing settings in three steps, **stage, review, apply** (or revert);
  keys typed on the page saved **encrypted** in `gateway.secrets.toml` and
  never shown again; and a key made at start when the file has none.
  Applied changes take effect without a restart wherever the spec says so,
  and a loaded model whose settings changed shows "load again"
  (`reload_required`). As you asked, it also checks staged extra options,
  `env` and chat templates, so nothing unchecked slips into the file.
- **Six parts** (26a to 26f), one helper session each: the menu's 4, plus 1
  for the checks (problem 2) and a little for "load again" (problem 4).
- **The page:** feature 26 itself changes nothing on the page. The "changes
  not applied" bar is 34a's (sketch first). The model-folders screen (sketch
  approved) follows 26 (question 10).
- **Waiting for you:** three new libraries (hard stops), the saved-key
  round trip (PLAN.md question 2, a spec gap) and the key file on Windows
  (PLAN.md question 6). Neither PLAN.md question has an answer yet.

## 1. What exists and what feature 26 adds

**Exists:** `settings.rs` (484 lines; `Settings` read once at start) and
`settings/` (`schema.rs`, `keys.rs`, `values.rs`, `rules.rs`: every key and
check; `dot_env.rs`, `expand.rs`; `folders.rs`, `protected.rs`,
`scan_dirs.rs`; `first_run.rs`; `profiles.rs`, whose state file is saved by
temp file and rename, decision 103). `log.rs` `Secrets` (hidden from the
log), `progress.rs`, `startup/services.rs` (each service gets a **copy** of
its settings at start), `startup/home_network.rs`, `library.rs`
(`reload_required` always false). **Not there:** any `/admin/config*` or
`/admin/env` route, a key store, changing settings while running, and
feature 12's extra-options and template checks.
**Out of 26:** the revision checks (E-1.1, E-1.2: 37a); the Hugging Face
token route (S-17.8: 25); the endpoint routes (S-16.26 to S-16.28: 29a);
`POST /admin/queue/cancel` (18, question 7); the load route's own restart
part of S-10.7 and `/admin/status`'s `local_models` (S-10.25: 11); using
`extra_args`, `env` and `chat_template` at launch (12); the page.

## 2. The parts, in build order

Every part: tests first, named with the ID; new routes get
`Access::ThisComputerKeyOrCookie` (C-10.4 lists `/admin/config*` and
`/admin/env`), the existing cross-site check (S-3.18) and body limits
(S-2.29; 415, 413, 408 as every route), a description and an example, and
`cargo xtask docs` refreshes `docs/openapi.json` (`PUT /admin/config` is the
first route marked `staged`, decision 74). Disk work runs on a blocking task
with a wait (500 `blocking_task_failed` past it, decision 13). Every
settings file is written only through 26a's safe writer (S-2.33). Lines
leave `not-yet-built.txt` only when fully built. Outside tests go in a new
`gateway-conformance/tests/config.rs` + `tests/config/` (one module per
part); they use only routes, files, the log and the command line. A test
made from an old bug names its spec ID and gives the issue's address in a
comment (R-93). No new fake programs are needed: the fake llama-server
(holds replies, records its command line) covers 26f.

### 26a. Safe writes and the saved-key store (first)
- **IDs:** S-2.33 (the shared writer), S-2.13, S-2.14, S-2.15, S-2.2's
  `stored` source for secrets, S-3.15's part for saved keys, S-2.16's
  `secret.key` line, R-41.3 for the new files.
- **Files:** new `settings/safe_write.rs` (whole file to a temp file in the
  same folder, synced, renamed; where a rename cannot replace a file, the
  old one kept under a backup name and put back, behind a test seam since
  Windows' rename replaces, decision 103); `first_run.rs` and
  `profiles.rs` move onto it. New `settings/store.rs` (the
  `gateway.secrets.toml` entries: setting, version 1, nonce, sealed value,
  saved time), `settings/store/cipher.rs` (the only file naming the
  encryption library, question 1; the setting's name bound in as extra
  authenticated data so a moved value does not decrypt),
  `settings/store/key_file.rs` (`<home>/.runvil/secret.key`: 64 hex, made on
  first save, never replaced; mode 0600 on Linux and macOS; Windows:
  question 5), `settings/own_key.rs` (S-2.15; `settings.rs` gains one call).
  Saved keys join `log::Secrets` as soon as read. `startup/places.rs` lists
  `secret.key` and the secrets files for the safeguard.
- **Tests first (inside):** `s2_33_a_failed_write_leaves_the_old_file_and_no_temp_file`, `s2_33_where_a_rename_cannot_replace_the_old_file_is_put_back`, `s2_13_a_value_moved_to_another_setting_does_not_decrypt`, `s2_13_every_write_uses_a_fresh_nonce`, `s2_13_the_key_file_is_64_hex_and_never_replaced`, `s2_13_a_damaged_key_file_refuses_the_save_and_is_kept`, `s2_14_each_unreadable_case_reads_reenter` (key file missing, unknown version, short nonce, wrong tag, not UTF-8; a warning each), `s2_13_the_key_file_is_readable_by_its_owner_only` (question 5), `s3_15_a_saved_key_never_reaches_the_log`.
  **Outside:** `s2_15_a_file_with_no_key_gets_one_kept_across_restarts` (`gateway.json` key is 64 hex, the same after a restart; `gateway.toml` byte for byte unchanged; the key's text in no file but `gateway.json`, nor in the log; runvil-gateway#10), `s2_15_a_key_written_later_wins`, `s2_14_an_unreadable_store_still_starts_with_a_warning`.

### 26b. Reading: `GET /admin/config` and `GET /admin/env`
- **IDs:** S-2.6, S-2.2 (`source`), S-2.12 (status and hint on these
  routes), S-2.11 and S-11.24 (`changeable: false`), S-2.17 (its report),
  S-2.28 (`addresses`), S-19.18 (scan folders' report), S-2.3 (`GET
  /admin/env`, `env_file_error`, `PUT` 405), C-8.5 and C-10.4 for these.
- **Files:** new `settings/view.rs` (the routes; `config_read_error`),
  `settings/view/entries.rs` (one row per setting of S-2.21 to S-2.31,
  S-23.2 and S-23.8: default, `applies` from each "Takes effect", secret or
  not; no row for no-effect keys), `settings/view/secrets.rs` (`"***"`,
  `status`, `hint`), `settings/view/env.rs`. Reuses `keys.rs`, `places.rs`
  (cache report), `scan_dirs.rs`. The helper first checks Workshop's own
  code (allowed) for any call to these routes beyond forwarding; if it
  finds one, it stops and tells the owner.
- **Waits for question 4** (how saved keys show in `config`).
- **Tests first (inside):** `s2_12_hint_is_3_chars_ellipsis_last_4_over_10_else_dots`, `s2_6_every_setting_has_one_entry_and_no_effect_keys_none`, `s2_6_each_takes_effect_wording_maps_to_one_applies_value`, `s2_2_source_order_for_ordinary_and_secret_settings` (`HF_TOKEN` over a saved token).
  **Outside:** `s2_6_config_is_the_file_on_disk_with_literal_secrets_as_stars` (a `${VAR}` as written; a hand edit after start shows in `config`, not in `value`), `s2_6_secret_settings_have_status_and_hint_never_value`, `s2_11_s11_24_hand_edit_only_settings_are_not_changeable`, `s2_17_the_hf_cache_report_and_set_by`, `s19_18_scan_folders_in_settings`, `s2_3_admin_env_lists_names_never_values`, `s2_3_put_admin_env_is_405`, `s2_6_a_vanished_file_is_config_read_error`; the existing `s3_6_s3_2_no_route_shows_a_secret_without_the_key` gains the new routes (runvil-gateway#26).

### 26c. Checks on staged extra options, `env` and chat templates (problem 2)
- **IDs:** S-11.15, S-11.16 (staged lists, and the start-up check of
  hand-written lists: the owner, 2026-11-22, decision 359), S-11.18 (its
  checks), S-11.20,
  S-11.21 (the staging case), S-11.24, S-2.4's line for them.
- **Files:** new `llama/extra_args.rs` (the five steps in order; first
  problem only), `llama/extra_args/managed.rs` (the managed list),
  `llama/extra_args/quote.rs` (Windows quoting, limit 24,575);
  `llama/template_check.rs` (`{% generation %}` read as a block keeping line
  numbers; the parse by question 3's library; the nine-statement rule by a
  small tag scanner that skips comments and strings; on a blocking task).
  Reuses `settings::is_network_path`, `protected::is_private` and
  `values.rs`' tensor-split and reasoning-budget messages. Plain functions,
  hooked into staging by 26d.
- **Tests first (inside):** `s11_15_more_than_256_items`, `s11_15_more_than_max_bytes`, `s11_15_control_characters`, `s11_15_each_managed_option_is_refused`, `s11_15_np_with_digits_is_np_with_the_parallel_hint`, `s11_15_a_bare_value`, `s11_15_spaces_around_an_option`, `s11_15_an_attached_value`, `s11_15_control_vector_layer_range_takes_two`, `s11_15_negative_numbers_are_values`, `s11_15_the_windows_command_line_after_quoting`, `s11_15_values_read_at_their_last_use`, `s11_15_network_and_private_paths_in_file_options`, `s11_16_an_unchanged_hand_written_list_gets_only_step_6`, `s11_18_blank_is_not_set_and_the_size_limit`, `s11_20_a_parse_error_names_its_line`, `s11_20_a_curly_quote_in_a_tag_is_a_syntax_error`, `s11_20_each_unsupported_statement_and_mere_mentions_pass`, `s11_20_the_generation_block_is_accepted`, `s11_20_20000_tags_are_checked_within_3_seconds`, `s11_24_a_changed_env_is_refused_a_new_entry_may_have_none`.

### 26d. Staging, review and revert
- **IDs:** S-2.7, S-2.8, S-2.10, S-2.4 (the 422 when staging), S-2.5
  (`active_profile` refused), S-2.11, S-2.13 (the `.next` store), S-2.17
  (staged checks, `set_by_environment`), S-2.20 (staged), S-10.32 (staged),
  26c's checks, C-8.5, C-11.2's rows.
- **Files:** new `settings/stage.rs` (the refusal order of S-2.7; secrets:
  `"***"`, `${NAME}`, new text, left out), `settings/stage/document.rs` (the
  JSON shape to and from TOML, editing the file as on disk so its layout
  survives: question 2's library), `settings/stage/endpoint_keys.rs` (a new
  `base_url` clears that key unless new text comes with it),
  `settings/review.rs` (`config-pending` rows; `config-dirty` sections,
  sorted, no checks), `settings/revert.rs`, `settings/lock.rs` (stage,
  revert and apply one at a time; shared with 26e).
- **Tests first (inside):** `s2_7_stars_keep_the_current_key_staged_or_applied`, `s2_7_stars_with_no_saved_key_is_a_problem`, `s2_7_a_reference_is_written_as_a_reference`, `s2_7_new_text_is_staged_encrypted_and_the_file_gets_none`, `s2_7_a_secret_left_out_or_null_is_staged_for_removal`, `s2_7_a_changed_base_url_clears_its_key_unless_new_text`, `s2_8_rows_name_paths_and_applies`, `s2_8_secret_rows_show_only_stars_or_null`.
  **Outside:** `s2_7_a_staged_edit_changes_nothing_until_applied`, `s2_7_refusals_come_in_the_spec_order`, `s2_4_every_problem_is_in_one_422`, `s2_7_a_refusal_stages_nothing`, `s2_7_staging_again_replaces_the_staged_edit`, `s2_7_a_staged_edit_survives_a_restart`, `s2_7_a_typed_key_is_in_no_file_answer_or_log_line` (a unique marker key, searched for in every file in the temp home, the log and each answer), `s2_8_review_and_dirty_answers`, `s2_10_revert_deletes_only_staged_files`, `s2_5_a_document_with_active_profile_is_refused`, `s11_15_s2_7_a_staged_managed_option_is_refused`, `s11_21_s2_7_a_staged_template_that_cannot_be_used_is_refused`, `s11_24_s2_7_a_staged_env_change_is_refused`, `s10_32_a_staged_profile_over_the_limit_is_accepted`, `s2_17_s2_7_cache_dir_while_a_variable_decides_it`, `s2_7_malformed_bodies_are_400`, `s3_18_a_staging_call_from_another_site_is_refused`.
- **To settle in 26d (from the 13.2 review):** a saved key that must be
  entered again (`reenter`, S-2.14) shows as `"***"` in `GET /admin/config`'s
  `config` (13.2). 26d must not count that `"***"` as "there is no saved key
  to keep" (S-2.7), or every read-and-save-back of the whole settings would
  be refused until the key is entered again. Decide there what `"***"`
  keeps for such a key (most likely the unreadable entry, as it is).

### 26e. Applying: writing the files
- **IDs:** S-2.9 steps 1 to 3 and its errors, the interrupted apply at
  start (S-1.1 step 4), S-2.13 (store replaced; `.previous`), S-2.33,
  S-2.1 (a new section in S-2.1's order), S-2.5 and S-2.32 (keys with no
  effect kept), E-1.22 (S-2.9 b's own words need it, so it moves here from
  37a), S-10.23 and C-7.4 (`applying settings`), C-11.2's rows.
- **Files:** new `settings/apply.rs` (the route, order, answers),
  `settings/apply/write.rs` (steps a to c; a failure puts back what it
  replaced and keeps the staged edit), `settings/apply/recover.rs` (called
  by `startup/config_file.rs` before the file is read; the two log lines).
- **Tests first (inside):** `s2_9_a_failure_in_step_a_puts_the_store_back`, `s2_9_a_failure_in_step_b_puts_both_back`, `s2_9_recover_finishes_when_the_file_matches_next`, `s2_9_recover_undoes_when_it_does_not`, `s2_9_a_lone_previous_is_deleted`, `s2_1_a_new_section_goes_in_its_place`, `e1_22_a_changed_value_keeps_its_comment`.
  **Outside:** `s2_9_e1_22_apply_keeps_comments_and_layout`, `s2_32_s2_5_old_format_keys_survive_an_apply` (the old-format example file), `s2_9_nothing_staged_answers_applied_false`, `s2_9_an_edit_that_no_longer_passes_is_422_and_stays_staged`, `s2_9_an_interrupted_apply_is_finished_at_start`, `s2_9_an_interrupted_apply_is_undone_at_start` (files placed before the start; no crash is made), `s2_13_after_apply_the_key_is_saved_not_in_gateway_toml`, `s10_23_c7_4_progress_says_applying_settings`, `s2_9_an_edit_staged_during_an_apply_becomes_the_next_edit`.

### 26f. Applying: taking effect, and "load again" (problem 4)
- **IDs:** S-2.9 step 4 (`reloaded`, `restart_required`), S-10.7 (the flag;
  the load route's restart stays with 11), S-9.7's `reload_required`,
  S-10.27, S-10.9's apply case, S-2.28 (listener on, off or moved at apply;
  `apply_reload_failed`), S-2.17 (earlier locations), S-19.15 and S-19.16
  (staged scan folders), C-7.3 (profiles added by an apply can be switched
  to; the running profile's list needs a restart).
- **Files:** new `settings/live.rs` (the settings in effect, replaced whole
  at apply; services read it at their next request, load or download
  instead of start-up copies: `startup/services.rs`, library, downloads,
  loader, chat time limits), `settings/apply/effects.rs`,
  `llama/launched.rs` (what a running model was started with, compared for
  the flag); `library.rs` (split first), `startup/home_network.rs` (stop
  and move), `profiles.rs` (`Selection` takes the new list).
- **Tests first (inside):** `s2_28_switching_at_apply_with_a_stand_in_listener` (never all addresses, decision 146), `s2_28_a_port_in_use_is_apply_reload_failed_and_nothing_written`, `s10_7_reload_required_follows_the_settings_in_effect`, `s2_17_the_old_cache_goes_first_in_the_history_at_most_16`.
  **Outside:** `s2_9_an_applied_entry_loads_at_once_without_a_restart` (and `GET /admin/config` shows what runs; runvil-gateway#24), `s10_7_s9_7_a_changed_context_shows_reload_required_and_keeps_running`, `s10_27_a_removed_entry_is_unloaded_once_its_reply_ends`, `s2_9_the_running_profiles_models_need_a_restart`, `c7_3_a_profile_added_by_apply_can_be_switched_to`, `s19_15_a_scan_folder_added_by_apply_is_listed`.

## 3. The page

- **Feature 26 itself: nothing on the page.** Routes, files and checks only.
- **"Changes not applied" bar (S-20.21) with review, apply, revert, and
  C-8.2's `apply` and `revert` messages:** 34a, your answer to problem 3.
  Not in the mock: sketch first, your OK, then build. It also needs 37a's
  revisions (S-20.21 sends `?revision=`), which come before 34a.
- **The model-folders screen (S-20.41):** sketch approved
  (`sketches/models-on-computer.html`, decision 280), built after 26. Its
  changes are staged; until the bar exists nothing on the page can apply
  them (question 10).
- **Key fields and Secrets (S-20.20, S-20.23):** 34a and 35. Not 26.
- The page's generated types file (`web/src/types/api.ts`, 497 lines) grows
  with 26's answers: the generator splits it inside `web/` (no approval
  needed; mentioned in the summary).

## 4. Compatibility check

C-8.4 and C-8.5: Workshop forwards every `/admin/` call of the page and
announces apply and revert (C-8.2); COMPATIBILITY.md lists no Workshop code
that calls `/admin/config*` itself (26b confirms in Workshop's code). C-8.5
describes the old page reading `.env` values and staging `.env.next`; the
spec (S-2.3, D-83) says names only and `PUT` 405. Workshop only forwards,
so nothing of Workshop's breaks: **no hard stop**; the spec is followed.
C-12.1's first-run key stays written in `gateway.toml` (S-2.15 covers only
a file with no key). C-12.3: old files keep loading, and 26e keeps their
no-effect keys.

## 5. Questions (each with a recommendation)

1. **HARD STOP before 26a: the encryption library (AES-256-GCM, S-2.13).**
   (a) `aws-lc-rs`, ISC AND (Apache-2.0 OR ISC): already in the build
   through the https library and passing `cargo deny`; used directly,
   nothing new enters the tree. (b) `aes-gcm`, Apache-2.0 OR MIT (RustCrypto):
   about eight new small crates. *Recommendation:* (a).
2. **HARD STOP before 26d: `toml_edit`, MIT OR Apache-2.0** (same project as
   `toml`; its reader and writer are already in the tree). It edits
   `gateway.toml` without losing comments, order or spellings (S-2.9 b,
   E-1.22). Without it an apply would rewrite your file plainly, against
   the spec. *Recommendation:* add it.
3. **HARD STOP before 26c's template half: `minijinja`, Apache-2.0**, parse
   only, no default features (loop controls and macros on). Its error text
   is the spec's own example (`syntax error: unknown statement endif`).
   Without it: our own Jinja reader (about one more session). *Recommendation:*
   add it. The extra-options half of 26c needs no library.
4. **Before 26b: saved keys on a round trip (PLAN.md question 2, not yet
   answered).** `config` is the file as on disk (S-2.6), so a key saved from
   the page is not in it; a secret left out of `PUT` is removed (S-2.7). A
   program that reads, changes one thing and saves would delete every saved
   key. S-20.21 says "Saved keys stay `***`", which suggests the answer.
   *Recommendation:* `config` shows `"***"` where a key is saved from the
   page, so a round trip keeps it; tell the spec side. This is a spec gap,
   so it needs your word.
5. **Before 26a's last test: the key file on Windows (PLAN.md question 6,
   not yet answered).** S-2.13 locks `secret.key` to its owner on Linux and
   macOS only. On Windows the same is done by setting the file's own access
   list (through `windows-sys`, already used; two more of its parts
   switched on). This is the Gateway's own file in its own folder, **not a
   Windows setting**, and it signs nobody in. It keeps other accounts on
   the computer out; like Linux, programs running as you can still read it.
   *Recommendation:* yes, you only, as on Linux. Tests set it only on files
   in their temp folder.
6. **A generated Gateway key that can no longer be read** (S-2.14 against
   S-2.15, "always has a key"). *Recommendation:* make a new one, save it,
   log a warning; Workshop gets it through `gateway.json` as always.
7. **Cancelling an apply with `POST /admin/queue/cancel`:** the route is
   feature 18's. *Recommendation:* 26 builds the stopping point (a revert
   during an apply cancels it before files are written); the route comes
   with 18; S-2.9 stays "partly built" for it.
8. **Left for feature 12:** the start-up check of hand-written `extra_args`
   (S-11.16's other half), `POST /admin/validate-chat-template` (S-11.22),
   and the template check before each load (S-11.21). *Recommendation:*
   leave them to 12, as your answer covered staged edits only.
9. **Where the code goes.** *Recommendation:* all inside existing areas
   (`settings/`, `llama/`, `startup/`, `library/`); no new top-level area.
10. **The model-folders screen before the bar.** Built right after 26, it
   could stage a folder but nothing on the page could apply it until 34a.
   *Recommendation:* build it right after 34a's bar (still "after 26", as
   decision 280 says); adding folders by hand in `gateway.toml` works today.

## 6. Safety

- **Temp homes only.** Every test Gateway runs in a temp home (the suite's
  `env.rs`), so `secret.key`, `gateway.secrets.toml` and the staged files
  land there; the safeguard (R-41.3) refuses them anywhere else. Inside
  tests take every path as an argument. Folders are removed and checked gone.
- **Settings files** are written only through `settings/safe_write.rs`.
- **Secrets never shown or logged:** key types print `<redacted>` (as
  `ApiKey` does); saved keys join the log's hidden list when read; tests
  search the log, every file and every answer for a marker key (26d).
- **No listener on all addresses** in tests (decision 146): 26f uses a
  stand-in listener inside.
- **Your real `.runvil` is never touched by tests.** When you try 26 on your
  own install, an apply writes your real `gateway.toml`: the try list will
  say to copy it first. If your `.runvil` already holds a `secret.key` from
  the old Gateway in another form, the spec has the new Gateway keep it
  and refuse to save keys with it ("damaged"); that would show on your try,
  not in tests.

## 7. The 500-line limit and what is left

Near the limit: `settings.rs` 484, `library.rs` 477, `llama/models.rs` 473,
`llama/loads.rs` 467, `startup.rs` 444, `web/src/types/api.ts` 497. New code
goes in new files; `library.rs` is split before 26f; `settings.rs` gets only
calls. All splits stay inside their areas.

After 26, `not-yet-built.txt` keeps "partly built" lines for what is left
of S-2.9, S-2.12, S-2.28, S-2.33, S-3.15, S-9.7, S-10.7, S-10.9, S-11.16,
S-11.18, S-11.21, C-8.2 and C-8.5 (each naming what is left).

## Done: 26a (milestone 12.16)

Built 2026-11-22 (sprint 12) by a build helper; not yet reviewed.

- **Safe writes (S-2.33):** one shared writer, `settings/safe_write.rs`:
  the whole file goes to a temporary file beside it, is synced, then
  renamed over the old one; a failure leaves the old file and no temporary
  file. Where a rename cannot replace a file, the old one is moved aside
  and put back if the new one cannot go in (tested with a stand-in rename;
  Windows' own rename replaces). The profile selection, the first-run files
  and the saved keys now all go through it.
- **Saved keys (S-2.13, S-2.14):** `gateway.secrets.toml` beside the
  settings file, one `[[key]]` per key (setting, version 1, nonce, sealed
  value, saved time), AES-256-GCM through `aws-lc-rs` with the setting's
  name bound in. `secret.key` (64 hex) is made on the first save, never
  replaced, and locked to the owner's account (mode 0600 on Linux and
  macOS; on Windows the file's own access list, decision 358). A damaged
  key file is kept and nothing is saved with it. A key that cannot be read
  must be entered again: a warning names it in plain words, and the list is
  kept for the page. Saved keys are hidden from the log as soon as read.
- **The Gateway's own key (S-2.15):** a settings file with no
  `[server] api_key` now starts: the Gateway makes a 64-hex key, saves it
  encrypted, logs that it did (never the key) and uses it again at the next
  start. A key written in the file wins. An own key that can no longer be
  read is made anew and saved, with a warning; when it cannot be saved
  (damaged key file), it is used for that run only, with a warning.
- **Hugging Face token (S-2.2):** the file's, then `HF_TOKEN`, then a token
  saved from the page.
- **LM Studio (decision 358):** at most 2,000 entries looked at in each
  folder on its own, like Ollama and Hermes.
- **Files:** new `settings/safe_write.rs`, `settings/store.rs`,
  `settings/store/` (`cipher.rs`, `entries.rs`, `key_file.rs`,
  `owner_only.rs`, `owner_only/windows.rs`), `settings/own_key.rs`,
  `settings/network.rs` (moved out of `settings.rs` for the 500-line
  limit); changed `settings.rs`, `server.rs`, `first_run.rs`,
  `profiles.rs`, `startup/config_file.rs`, `places.rs`, `services.rs`,
  `library/disk/lmstudio.rs`. Outside tests: `gateway-conformance/tests/
  config.rs` and `config/saved_keys.rs`.
- **Left for later parts:** staging and applying keys (26d, 26e), the
  `reenter` status on the routes (26b), the page's list of keys to enter
  again (34a, 35).
- **After review (hardening):** `secret.key` and the saved keys' file are
  now made locked to the owner from the moment they exist (on Windows,
  `CreateFileW` with their own access list, shared with no one while being
  written). The safe writer's temporary names are random, a file or link
  planted at that name makes the write fail rather than be followed, the
  Windows rename is `MoveFileExW` with write-through, and on Linux and
  macOS the folder is synced after the rename.

## Done: 26b (milestone 12.17)

Built 2026-11-22 (sprint 12) by a build helper; not yet reviewed. Only
part of 26b fits this milestone; the rest is listed below.

- **`GET /admin/env` (S-2.3), built in full:** lists, by name only, every
  variable in the `.env` beside the settings file (in its order) and every
  variable a `${NAME}` in the settings file names, each with `set`
  (a non-empty value now: the Gateway's environment first, then what
  `.env` holds now), `hint` (S-2.12) and `used_by` (the settings that
  refer to it; an `[[endpoint]]` entry is named by its `id`, then `name`,
  so `endpoint.openai.api_key`). Values never appear in the answer or the
  log. A `.env` that can no longer be read is 500 `env_file_error`; the
  log names the file and line, the answer names neither. `PUT
  /admin/env` is 405 (`Allow: GET`) and nothing writes `.env`. This
  computer only, with the key or the sign-in cookie (C-10.4); the
  cross-site check covers it. A settings file that cannot be read or is
  not TOML only drops its references from the list.
- **The hint (S-2.12):** first 3 characters, `…`, last 4 for a value over
  10 characters, else `••••`; none when empty or absent. Used by
  `/admin/env` now and by `/admin/config` later.
- **Page types split (500-line limit):** `cargo xtask docs` now writes
  `web/src/types/operations.ts` (each operation's answer and body) beside
  `api.ts` (the named shapes), which exports both, so the page's imports
  are unchanged. The web check now lets the generated types import only
  each other.
- **Files:** new `settings/view.rs`, `settings/view/` (`env.rs`,
  `routes.rs`, `secrets.rs` and their tests),
  `settings/examples/list_env_variables.json`, `web/src/types/
  operations.ts`, outside `gateway-conformance/tests/config/env.rs`;
  changed `http/gate.rs`, `http/registry/operation.rs` (a "Settings" tag),
  `settings.rs`, `startup.rs`, `xtask` `ts_gen.rs` and `web.rs`, the
  route lists in `http-tests.rs` and `security/cross_site.rs`.
- **Left for 26b's next session:** `GET /admin/config` itself (S-2.6:
  `config`, every setting's entry with `source`, `applies`, `changeable`,
  secrets' `status` and `hint`, `config_read_error`), with S-2.2's
  `source`, S-2.11, S-11.24, S-2.17's report, S-2.28's `addresses` and
  S-19.18's report. Checking Workshop's code for calls to these routes
  was not possible here (no copy on this laptop and GitHub not signed in).

### Review fixes (12.17)

1. `.env` (at start-up and for `GET /admin/env`) and the settings file
   read for `/admin/env` are never touched on another computer, a device
   path or a drive with no device now (S-2.18), and are read only up to
   1 MiB; past either, `.env` "cannot be read" (`env_file_error` on the
   route, an invalid configuration at start-up) and the settings file
   adds no names. One helper, `settings/network.rs` `read_capped`. The
   start-up read of the settings file itself is unchanged (it already
   skips a drive with no device). Tested with the stand-in drive table.
2. An empty `${}` names no variable.
3. The names come from the start-up resolver (`expand.rs` `resolve`),
   not a copy of it.

## Done: start-up drive check (milestone 13.1)

Feature 26, the 12.17 review's left-over item.

- **What the Gateway now does.** The settings file is judged before
  anything at it or beside it is touched (`settings/network.rs`
  `settings_file_place`): on another computer or a device the start stops
  with S-2.18's own message, `the settings file (<path>) is a network or
  device path; ...`; on a drive letter with no device now there is no file
  there (as before). It is then read through `read_capped`, so a file over
  1 MiB stops the start with `cannot read config file <path>: the file is
  larger than 1 MiB` (proposed decision; the spec sets no size).
- The check comes first in the start-up read (before the `.env` and saved
  keys beside the file), in the install command's read, and in
  `load_or_create` itself.
- Choosing the file (C-12.1) no longer looks at another computer:
  `RUNVIL_GATEWAY_CONFIG` naming one is used unlooked-at (so the start
  stops with the reason); a `gateway.toml` beside the program or in the
  working folder on another computer, or any candidate on a letter with no
  device, is passed over (proposed decision). `diagnostics` reports such a
  place as not there without looking.
- Other readers checked: `/admin/env` already used `read_capped`; the
  library's Clear only resolves the path through its own may-touch check;
  there is no reload or old-settings importer yet (S-2.9 not built).
- Tests: 6 inside, 1 outside (over 1 MiB; a network path cannot be tried
  from outside, as test builds' safeguard refuses any settings file
  outside the temporary folder first). not-yet-built.txt: the settings
  file's own path is off S-2.18's line.
- Files: `settings.rs`, `settings/network.rs`, `settings/network-tests.rs`
  (new), `startup/config_file.rs`, `startup/diagnostics.rs` and its tests,
  `gateway-conformance/tests/settings_file.rs`, `not-yet-built.txt`.
- **Review fixes (13.1).** A settings file inside another app's private
  folder now stops the start with S-2.19's message (judged from its text;
  S-2.19's line in not-yet-built.txt names it). A relative `--config` or
  `RUNVIL_GATEWAY_CONFIG` is read from the working folder first, then
  judged. Each `gateway.toml` place passed over (beside the program or in
  the working folder, on another computer, a device, a letter with no
  device or in a private folder) gets one log line naming it, never
  anything in it. The 1 MiB cap stays (the conductor's decision).
  `config_file.rs`'s tests moved to `config_file-tests.rs` (same folder)
  to stay under 500 lines; `startup/places.rs` and `main.rs` carry the
  passed-over places to the log.
- Left: the rest of 26b (`GET /admin/config`).

### Left for later

- 26e must refuse to write a settings file over 1 MiB, with a clear error,
  so the Gateway never writes a file it would then refuse to read.

## Done: 26b second half (milestone 13.2)

Feature 26, part 26b. Built 2026-11-22 (sprint 13) by a build helper; not
yet reviewed.

- **What the Gateway now does: `GET /admin/config` (S-2.6).** This computer
  only, with the key or the sign-in cookie, and the cross-site check
  covers it. It answers `config` and `settings`:
  - `config` is `gateway.toml` as it is on disk now, as JSON. A key written
    in the file shows as `"***"`; one `${NAME}` reference shows as written;
    an empty text stays empty. Every value of a key named `api_key` or
    `token`, wherever it is, is treated this way, so a file hand-edited into
    another shape still shows no key. A key saved from the Settings page
    shows as `"***"` where the file has none (decision 358): the Hugging
    Face token in `[hf]`, the web search's key only when
    `[tools.web_search]` is there, a connection's key in its own
    `[[endpoint]]`. The Gateway's own generated key is never shown there
    (the file has none and it cannot be staged).
  - `settings` has one entry per setting of S-2.21 to S-2.31, S-23.2 and
    S-23.8, plus each connection's key (`endpoint.<id>.api_key`) and each
    local model's `env` (`local_model.<name>.env`, S-11.24). Each entry
    has `value` (in effect since the start), `default`, `source` (S-2.2:
    `command_line`, `file`, `environment`, `stored`, `default`),
    `applies` (read from the spec's "Takes effect" words) and
    `changeable`. That is false for the six hand-edit-only settings
    (S-2.11), for `env`, and while a variable decides
    (`HF_HUB_CACHE`/`HF_HOME`, `RUNVIL_LLAMA_SERVER`, `HF_TOKEN`).
  - Secrets have no `value`, only `status` (`set`, `missing`, `reenter`)
    and `hint`. A text holding a `${NAME}` reference shows as written in
    `value` too, never the variable's value.
  - `hf.cache_dir` carries S-2.17's report: `home_dir`, `hub_dir` and
    `xet_dir`, then `exists`, `writable` and `free_bytes` read each time
    (a cache on another computer or in a protected folder is never looked
    at), and `set_by`.
  - Keys with no effect have no entry. A settings file that can't be read
    is 500 `config_read_error`; the log says why (a line number, never a
    value) and the answer doesn't.
- **Decisions taken (accepted by the conductor):** references are shown as
  written in `value`; the Gateway's own key reads `source: stored` and is
  not in `config`; the web search's saved key shows only in its own
  section; an empty secret shows as `""`; only a whole `${NAME}` counts as
  a reference. Also: `--scan-dir` folders are added to `local.scan_dirs`'
  value (`source: command_line` when the file has none).
- **Tests:** 16 inside (`settings/view/`: config, entries, report,
  hf_cache, routes) and 6 outside (`gateway-conformance/tests/config/
  view.rs`). The route lists in `http-tests.rs`, `http-keyless-tests.rs`
  and `security/cross_site.rs` gained the route.
- **Files:** new `settings/view/` `config.rs`, `entries.rs`, `report.rs`,
  `hf_cache.rs` and their tests, `settings/examples/get_config.json`,
  `settings/hide.rs` (the TOML-error hiding moved out of `settings.rs` for
  the 500-line limit). Changed: `settings.rs` (`Settings.written`, the file
  as written at start-up, hidden from `Debug`), `settings/view.rs`,
  `view/routes.rs`, `view/secrets.rs`, `settings/store.rs`
  (`Saved::settings`), `startup.rs`, `startup/config_file.rs` (`view`),
  `docs/openapi.json`, the generated page types (`web/src/types/api.ts` is
  now 497 lines), `not-yet-built.txt`.
- **Left for later (their IDs stay in not-yet-built.txt):**
  `server.lan_access`'s `addresses` (S-2.28: listing this computer's
  addresses needs either a new library or more Windows code), `local.scan_dirs`'
  `folders` (S-19.18: the library's models matched to each folder),
  `server.public_tunnel`'s report (S-3.21), entries for local models'
  settings other than `env`, `server.log_level`, `cloud_models_url` and
  `mcp_server` (E-1.23, E-3.1), and the values in effect after an apply
  (26f). The question of `[[endpoint]] headers` and a model's `env`
  (shown as written, as the spec says) is with the owner.

### Review fixes (13.2)

1. `local.scan_dirs`' value is now the folders actually in use, the same
   list the library uses (`Library::scan_dirs`, built once at start-up):
   `[local] scan_dirs`, then each `--scan-dir` folder accepted, none twice
   (S-1.5). A skipped `--scan-dir` (another computer, a private folder) is
   not shown. A folder with `subfolders` shows as `{path, subfolders:
   true}`. Each folder's own `source` stays with S-19.18 (left for later).
2. New tests: `config::read` refuses a file over 1 MiB and a file on a
   refused drive (the stand-in drive table), and an outside test for the
   folders in use.
3. 26d's notes now say that a `reenter` key shown as `"***"` must not be
   refused as "no saved key to keep".
4. `web/src/types/api.ts` is unchanged by the fixes (497 lines); no split.

## Done: 26c (milestone 13.3)

Feature 26, part 26c. Built 2026-11-22 (sprint 13) by a build helper; not
yet reviewed.

- **What the Gateway now does at start-up.** A model's `extra_args`
  written by hand in `gateway.toml` get only S-11.15's step 6 (S-11.16,
  decision 359): a file option (`--lora`, `-mm`, `--chat-template-file`
  and the rest of S-11.15's list) whose value, or any `,`-separated part
  of it, names another computer, a device or another app's private folder
  stops the start with `local_model "<name>": llama-server flag '<option>'
  names ...`, the `--option=value` form included. Options the Gateway
  manages may stay in a hand-written list. `chat_template` gets S-11.18's
  checks: not text, and over 524,288 bytes (blank means not set). A
  hand-written template that cannot be used never stops start-up
  (S-11.21). Everything is judged from the text; nothing is contacted.
- **Ready for staging (26d), plain functions:** `llama/extra_args.rs`
  `check` (all six steps of S-11.15, first problem only) and
  `check_files` (step 6 alone); `llama/template_check.rs` `check`
  (S-11.20, through `minijinja` 3.1.0, Apache-2.0, no other libraries;
  20,000 tags of the largest size take well under a second);
  `settings/model_edits.rs` `check(document, on_disk, problems)` (a list
  added or changed against the file on disk gets every check, others
  step 6; a template added or changed is checked, `local_model "<name>":
  Chat template can't be used: Line <n>: ...`) and `env_changes` (the
  `local_model.<name>.env` settings a staged edit adds, changes or
  removes, S-11.24). Start-up calls `check` with no disk copy.
- **For 26d:** call `model_edits::check` with the file on disk and run it
  on a blocking task (the template check is CPU work); `parse_with`
  already runs step 6 on every list, so a changed list can report the
  same path problem twice: say it once. Add `env_changes` to S-2.11's
  refused settings.
- **Decisions (accepted by the conductor):** the size limit counts the
  items' UTF-8 bytes added together; option names in messages are as read
  (`_` as `-`, `-np4` as `-np`); a `-ts` part that is not a number gets
  "`tensor_split` must be a list of numbers"; removing a whole entry takes
  its `env` with it. Also: an empty `env` table counts as none; a `break`
  or `continue` outside a loop is not caught (S-11.20), by parsing again
  inside a loop of its own.
- **Tests:** 26 inside (`llama/extra_args-tests.rs`,
  `llama/template_check-tests.rs`, `settings/model_edits-tests.rs`) and 4
  outside (`gateway-conformance/tests/config/model_checks.rs`).
- **Files:** new `llama/extra_args.rs`, `llama/extra_args/` (`managed.rs`,
  `quote.rs`, `values.rs`), `llama/template_check.rs`,
  `settings/model_edits.rs`, their tests, `tests/config/model_checks.rs`;
  changed `Cargo.toml`, `crates/gateway/Cargo.toml`, `Cargo.lock`,
  `llama.rs`, `settings.rs` (one call), `settings/keys.rs`,
  `settings/values.rs` (S-6.18's messages shared with step 5),
  `tests/config.rs`, `not-yet-built.txt`.
- **Left:** hooking the staged checks into `PUT /admin/config` (26d);
  using `extra_args`, `env` and `chat_template` at launch, the check
  route (S-11.22) and the check before each load (S-11.21), all feature 12.

### Review fixes (13.3)

1. Hostile templates (long operator, filter, attribute or subscript chains,
   thousands of `elif`) could overflow the stack or parse for seconds. A
   cheap scan, before any parse, now refuses a tag with more than 500
   operators, filters, attributes and subscripts and an `if` with more
   than 256 `elif` branches (`Line <n>: syntax error: this tag is too
   complex to check ...`, `... this if has more than 256 elif branches`);
   the parse runs on a thread of its own with a 64 MiB stack (8 MiB is
   enough for the worst admitted). Real chat templates use a few dozen at
   most; the worst admitted template filling 524,288 bytes takes about
   1.4 s in a debug build. New file `llama/template_check/limits.rs` and
   its tests. Release test builds don't compile in this repo (test seams),
   so the timings were measured in debug, the slower case.
2. A staged template over 524,288 bytes is no longer parsed (S-11.18
   already refuses it).
3. Step 6 reads the item right after a file option as its value even when
   it starts with `-`, as llama.cpp does (the conductor's decision); only
   step 6 changed.
4. Tests for `\\?\`, `\\.\`, `\??\`, mixed slashes and a mapped drive
   written `Z:foo` (stand-in drive table).

### Re-review fixes (13.3)

- The hand-made scanner split templates differently from minijinja (a
  nested map's `}}`, a `"` inside a raw block) and could be bypassed. The
  limits, the generation block and the unsupported-statement check now
  read minijinja's own token stream (its `unstable_machinery` feature:
  the same library, nothing new in Cargo.lock, `cargo deny` passes), so
  tags, strings, comments, nested brackets and raw blocks are split
  exactly as the parser splits them. A raw block is known by the
  `{% raw %}` tag no token covers. Limits: 500 operators and 4,000 tokens
  per tag, and 256 `elif` branches open at once (the `elif`s of every
  `if` not yet closed, so nested `if`s cannot multiply them). The hand
  scanner is gone. A generation block opens and closes like an `if` in
  the `elif` count too. `unstable_machinery` is exempt from semver: any
  minijinja upgrade needs these tests and a fresh review.

### Left for later (13.3 review)

- Feature 12: the file paths in `extra_args` get no check just before each
  load like `chat_template_file`'s (`model_paths::refused_now`: a drive
  mapped or disconnected since start-up, links on the way). Add it when
  `extra_args` reach the model server.

## Done: 26d (milestone 13.4)

Feature 26, part 26d. Built 2026-11-22 (sprint 13) by a build helper; not
yet reviewed.

- **What the Gateway now does.** Four new routes, this computer only,
  with the key or the sign-in cookie, covered by the cross-site check and
  the usual body limits and time limits:
  - `PUT /admin/config` (S-2.7) stages an edit. It is refused in S-2.7's
    order: `active_profile` (S-2.5); a change to a hand-edit-only setting
    or a model's `env` (S-2.11, S-11.24), named in one message; a
    `cache_dir` or a new token while `HF_HOME`/`HF_HUB_CACHE` or
    `HF_TOKEN` decides (`set_by_environment`); then every check a load
    makes in one 422, with S-2.17's own checks for a changed cache, the
    S-2.20 overlap, the staged checks of extra options and chat templates
    (a path problem said once) and "there is no saved key to keep". A
    refusal stages nothing.
  - Keys: `"***"` keeps the key staged before, else the file's, else the
    saved one, a key that must be entered again included; `${NAME}` is
    written as a reference; new text is saved encrypted in
    `gateway.secrets.toml.next` (the whole store after the apply, locked
    to the owner like the store) and the file gets none; left out or null
    removes it; a changed `base_url` clears that connection's key unless
    new text comes with it.
  - The staged `gateway.toml.next` is the file on disk edited in place:
    comments, order and spellings stay, a changed value keeps its comment,
    entries match by `id`/`name`, a new section goes in S-2.1's order.
  - `GET /admin/config-pending` and `GET /admin/config-dirty` (S-2.8);
    `POST /admin/config-revert` (S-2.10). Staging, the review and the
    revert run one at a time.
- **Decisions (accepted by the conductor):** a blank `hf.cache_dir` sent
  back is not "a value" while a variable decides; S-2.17's checks run only
  when the cache value changed; blank key text is written as it is and
  removes the saved key; a staged file over 1 MiB is a problem.
- **Library:** `toml_edit` =0.25.17 (MIT OR Apache-2.0, features `parse`
  and `display`); Cargo.lock adds only it (winnow now uses memchr, both
  already there); `cargo deny check` passes.
- **Tests:** 30 inside (one of them the generator split's), 11 outside (`tests/config/staging.rs`); the
  cross-site and cookie lists now hold `PUT /admin/config` and
  `POST /admin/config-revert`.
- **Files:** new `settings/stage.rs`, `settings/stage/` (`document.rs`,
  `secrets.rs`, `refusals.rs`, `hf_cache.rs`, `files.rs`, `review.rs`,
  `review/rows.rs`, `routes.rs` and tests), `settings/lock.rs`,
  `settings/store/next.rs`, five examples, `xtask/src/ts_gen/split.rs`,
  `web/src/types/api-2.ts`. Changed: `settings.rs` (`parse_against`),
  `store.rs`, `model_edits.rs`, `view.rs`, `view/config.rs`,
  `view/entries.rs`, `http/registry/operation.rs` (`staged` mark),
  `startup/places.rs`, `startup/config_file.rs`, route and place tests,
  `docs/openapi.json`, the page types, `not-yet-built.txt`. The review
  and revert sit inside `settings/stage/`, not beside it as section 2
  planned (same area).
- **Page types split (500-line limit):** the generator now carries named
  shapes over into `api-2.ts` (and on) when `api.ts` would be too long;
  `api.ts` exports them, so the page's imports are unchanged.
- **Left:** applying (26e, 26f); `force` (S-15.39); the Hugging Face
  token route and endpoint routes merging into a staged edit (S-17.8,
  S-16.27); refusing a connection address on this computer or the home
  network (S-16.24).

### Review fixes (13.4)

1. `"***"` keeps a key only against the current settings: the staged
   edit when one is staged (its file and the keys staged with it), else
   the file on disk with the saved keys. A connection sent at an address
   other than the current one keeps nothing, and one not in the current
   settings at all (a saved key left behind by a hand edit) is "there is
   no saved key to keep".
2. The web search's key follows the same rule: a changed
   `[tools.web_search] base_url` clears it unless new key text comes with
   it (the conductor's decision).
3. Connections written as an inline list keep their keys as written; a
   kept key travels as written, never as `"***"`; and a staged file that
   would hold `"***"` as a key is refused with a clear problem.
4. Entries sent in another order are written in that order, each with its
   comments (its tables follow it).
5. A read sent back unchanged adds no empty `[hf]` holding only a saved
   key (it is staged as the file on disk, as S-2.7 says: second round).
6. The S-2.20 overlap is reported along with other problems.
7. A staging request that timed out stages nothing (the work checks the
   request's deadline under the lock just before writing); a timed-out
   revert deletes nothing.
8. The staged keys file carries `paired`, a digest of the staged settings
   file it goes with; keys that do not pair (alone, or from a stop between
   the two writes) are never used, and the review and start-up delete
   them.

Tests: 10 inside and 1 outside added (and one inside test tightened), each seen failing first.

### Second-round review fixes (13.4)

1. With a staged file but its staged keys missing, unpaired or unreadable,
   an applied key is kept only where the file on disk has the connection
   (or web search) at the address sent; otherwise there is no key to keep.
2. Reordered entries take every table and array of tables inside them
   (`[[local_model.adapters]]`, `[local_model.env]`), at any depth.
3. An unchanged document sent back is staged as it is (pending, no rows),
   following S-2.7; an earlier staged edit is replaced, not deleted.

Tests: 2 inside added and 1 changed, each seen failing first.

## Done: 26e (milestone 13.5)

Feature 26, part 26e. Built 2026-11-22 (sprint 13) by a build helper; not
yet reviewed.

- **What the Gateway now does: `POST /admin/config-apply` (S-2.9).** This
  computer only, with the key or the sign-in cookie; the cross-site check
  covers it. It writes the staged edit:
  1. It checks the staged file once more against `gateway.toml` as it is
     now: every check a load makes, the 1 MiB limit (decision 366), no
     `"***"` written as a key (decision 377), and no hand-edit-only setting
     (S-2.11, a model's `env`) that differs from the disk, so a hand edit
     made since staging is never undone. A refusal is 422
     `config_write_rejected` and the edit stays staged. With keys staged,
     a damaged or unreadable `secret.key` or a store that can't be read is
     500 `config_write_error` (S-2.13's words for the damaged key file).
  2. Just before writing, a revert asked for meanwhile cancels it (503
     `apply_cancelled`, nothing written: the stopping point; the cancel
     route is feature 18's), and a request past its 60-second limit writes
     nothing.
  3. Writing: (a) with keys staged, the store as it is goes to
     `gateway.secrets.toml.previous` (a store with no keys when there was
     none), then the staged store replaces `gateway.secrets.toml`, keeping
     the Gateway's own key as it is now; (b) `gateway.toml` is replaced by
     the staged file byte for byte (comments, layout, spellings: E-1.22);
     (c) the staged keys, the staged file, then `.previous` are deleted.
     All through the safe writer (S-2.33). A failure in a or b puts back
     what it replaced and keeps the edit staged; a failure in c is only
     logged.
  Then the saved keys are read again and hidden from the log. The progress
  summary says `applying settings` while it runs (C-7.4, S-10.23).
  `GET /admin/config` now shows saved keys from the store on disk, so a key
  an apply saved or removed shows at once.
- **An apply cut short by a stop** is dealt with at the next start, before
  the settings file is read (`settings/apply/recover.rs`): finished (`finished
  an apply that was interrupted`), undone with the store put back from
  `.previous` (`undid an apply that was interrupted; the edit is still
  staged`), or a lone `.previous` deleted. Every stop point was simulated
  inside (a test hook stops the apply before each write, with no clean-up,
  then the start-up step runs): the two files always end up both old with
  the edit still staged, or both new.
- **Departure from S-2.9's literal words (proposed decision, for the
  review):** S-2.9 says the start finishes an apply whenever `gateway.toml`
  matches `gateway.toml.next`. An edit that changes only keys (a typed key:
  the file gets no value) leaves `gateway.toml` unchanged, so it always
  matches: a plain restart with such an edit staged would "finish" it and
  delete the staged key unapplied. So when keys are staged, the apply
  counts as past step b only when the store already holds the staged keys
  too (step a comes first; the Gateway's own key left out of the
  comparison). `.previous` is put back only when step a had finished.
- **Other decisions (accepted by the conductor):** until 26f an apply that
  changed something answers `reloaded: false`, `restart_required: true`;
  the "undid" line is logged only when `.previous` was found; an edit that
  changes nothing at all is finished (cleared) at the next start, as it
  can't be told from an apply stopped after step b; a missing key file
  doesn't block an apply (those keys then read "enter again", S-2.14); the
  route is marked destructive (it can remove saved keys).
- **Tests:** 24 inside (`settings/apply-tests.rs`, `apply/write-tests.rs`,
  `apply/recover-tests.rs`, one in `lock.rs`, one in `stage/refusals.rs`;
  the write and recovery ones seen failing first against stubs) and 8
  outside (`gateway-conformance/tests/config/apply.rs`). Progress text and
  an edit staged during an apply are inside tests (no debug hold point).
- **Files:** new `settings/apply.rs`, `settings/apply/` (`write.rs`,
  `recover.rs`, `routes.rs`, `test_home.rs` and tests),
  `settings/examples/apply_staged_config.json`,
  `tests/config/apply.rs`. Changed: `settings.rs` (one line), `lock.rs`
  (the cancel counter), `stage.rs` (`recheck`), `stage/refusals.rs`,
  `stage/routes.rs` (helpers shared; a revert cancels an apply),
  `store/next.rs`, `view.rs`, `view/routes.rs`, `startup.rs`,
  `startup/config_file.rs`, `startup/places.rs` (`.previous` checked by
  the safeguard) and its tests, `http-tests.rs`, `tests/security.rs`,
  `tests/config.rs`, `tests/config/staging.rs` (helpers shared),
  `docs/openapi.json`, the page types, `not-yet-built.txt` (S-2.1, S-2.5,
  S-10.23 and E-1.22 off; S-2.9, S-2.13, S-2.32, S-2.33 narrowed).
- **Left:** 26f (step 2's listener, step 4: changes taking effect at once,
  `reloaded` and `restart_required` per change, keys used without a
  restart); `POST /admin/queue/cancel` (feature 18). A hand edit of other
  settings made after staging is still replaced by the apply (only
  hand-edit-only settings are protected); E-1.2's revisions (37a) cover it.

### Review fixes (13.5)

1. A staged settings file or staged keys file that cannot be read is
   500 `pending_config_error` at apply, and nothing is deleted or written
   (the stale-keys clean-up no longer takes an unreadable file for stale,
   at apply, in the review or at start).
2. The start-up recovery changes nothing, with a warning, when a file it
   needs cannot be read (`gateway.toml`, the staged keys, the store).
3. A `gateway.secrets.toml.previous` found when an apply starts is dealt
   with as the next start would; while it is still there the apply is
   refused (500) and it is kept: it is never written over.
4. The conductor's decision: staging records which `gateway.toml` the edit
   was made from, in `gateway.toml.next.base` (a digest of each file,
   written with the staged file, deleted with it; the safeguard checks
   its place). If `gateway.toml` changed since staging (any hand edit),
   the apply is 422 `config_changed_since_staging`: revert, then stage
   again. Staging again refreshes it. This replaces the narrower
   hand-edit-only refusal. The revert deletes the record without listing
   it.
5. Writing must begin 5 seconds before the request's 60-second limit.

Tests: 5 inside added (each seen failing first) and 1 outside added, 1
outside changed (an edit that no longer passes now uses a `.env` value).

## Done: 26f (milestone 13.6)

Feature 26, part 26f (a sound core). Built 2026-11-22 (sprint 13) by a
build helper; not yet reviewed.

- **Two fixes from 13.5's re-check first.** (a) The record of which
  `gateway.toml` an edit was made from now holds `[[edit]]` pairs: the new
  edit's and the one for the staged file still on disk, so a stop between
  writing the record and the staged file leaves the older edit appliable
  (at most two pairs; 13.5's one-pair form is still read). (b) A revert
  that cannot delete `gateway.toml.next` keeps the record too.
- **What the Gateway now does at apply (S-2.9 step 4).** The settings in
  effect (`settings/live.rs`) are replaced by the applied file, except what
  waits for the next start. `reloaded` and `restart_required` follow the
  same rows the review shows (decision: `reloaded` counts every change not
  waiting for a restart). At once: a new `[[local_model]]` entry can be
  loaded (runvil-gateway#24); a changed one loads with its new settings
  next time, and meanwhile the running model keeps running and shows
  `reload_required` in the library (S-10.7, S-9.7; only the `default_*`
  list fields are not load settings, and they are listed at once); a
  removed entry's model is unloaded once its replies end, its load
  cancelled, then the name is forgotten (S-10.27, S-10.9); the load time
  limits (next load), chat time limits and largest request body (next
  request) change; a profile an apply added can be switched to (C-7.3),
  the running profile's models wait for the next start; `GET
  /admin/config` shows the values in effect.
- **Still waiting for the next start (answer `restart_required`, values
  kept; conductor's decision):** `server.lan_access`/`lan_port` (step 2's
  listener, `apply_reload_failed`, S-2.28), `local.scan_dirs` (S-19.15,
  S-19.16), `model_storage_dir`, `embedding_model`, `[hf] cache_dir` with
  its history (S-2.17) and `[hf] token`. Online models, endpoints, web
  search, aliases and favourites have nothing to rebuild until built.
- **Tests:** 9 inside (`stage/files-tests.rs` 4, seen failing first;
  `live-tests.rs` 2, `apply/effects-tests.rs` 1,
  `llama/models/launched-tests.rs` 2), 5 outside (`gateway-conformance/tests/models/applied.rs`,
  stand-in model server only); `tests/config/apply.rs` now expects
  `reloaded: true` for its next-load and next-request changes.
- **Files:** new `settings/live.rs`, `settings/apply/effects.rs`,
  `llama/models/launched.rs`, `llama/loads/removed.rs`,
  `library/context_note.rs` (split out of `library.rs` for the 500-line
  limit), their tests; changed `settings.rs`, `apply.rs`,
  `apply/routes.rs`, `apply/test_home.rs`, `stage.rs` (`recheck` gives the
  settings), `stage/files.rs`, `stage/routes.rs`, `view.rs`,
  `view/report.rs`, `profiles.rs`, `routes.rs`, `library.rs`,
  `library/target.rs`, `caches/clear.rs`, `remove.rs`, `llama/load.rs`,
  `loads.rs`, `models.rs`, `chat.rs`, `chat/upstream.rs`, `http.rs`,
  `http/gate.rs`, `startup.rs`, `startup/config_file.rs`,
  `startup/services.rs`, the apply example, `docs/openapi.json`,
  `not-yet-built.txt` (S-10.7 and S-10.27 now "partly built"; S-2.6,
  S-2.9, S-9.7, S-10.9 narrowed).
- **Left:** the items still waiting above; the load route starting a ready
  model again when its call's settings differ (S-10.7's load-route half,
  feature 11); `reload_required` in `/admin/status` (S-10.25).

### Review fixes (13.6)

1. A model whose entry an apply removed is no longer found by new
   requests (404 `model_not_found` on chat and on anything that picks a
   model); replies in progress finish, then it is unloaded and forgotten.
   An apply that adds the name back keeps it.
2. Each record pair now also names the staged keys file (its digest, or
   `none`). Staging writes the keys file, the record, then the staged
   file; a revert deletes the staged file first and keeps its keys file and
   record while it stays. An apply, the review and the dirty check use a
   staged edit only when the keys file is exactly the one its pair names
   (`staged_edit`); otherwise 500 `pending_config_error`, "the staged
   change is incomplete: revert and stage again", and nothing is written or
   deleted. A staged edit with no record is incomplete too (it was 422
   `config_changed_since_staging`). Every stop point of staging and of a
   revert is walked in `stage/files-tests.rs`; the apply's stop points
   keep their 13.5 test. The start-up recovery still reads keys by their
   pairing digest.
3. S-11.1: `source`, `kind`, `description`, `thinking`, `max_output`,
   `parallel_tool_calls` and `default_temperature` are not load settings:
   they take effect at apply (`/v1/models` at once) and never set
   `reload_required`; the review's rows say `apply` for them.
4. One list (`settings::live::NOT_YET_LIVE`) decides "waits for the next
   start" for the apply, the review's rows and `GET /admin/config`'s
   `applies` (`next_start` for `server.lan_access`, `lan_port`,
   `local.scan_dirs`, `model_storage_dir`, `embedding_model`,
   `[hf] cache_dir` and `token`, until built).
5. The removed entries' unloads start inside the apply's work, so a request
   that stops waiting cannot drop them.
6. A load never takes a removed entry, even from a list read before the
   apply, under its old name (checked against the entries in effect and the
   names waiting to be removed). The stale-list test passed before the fix
   too (the timing could not be forced); the check is kept.

Files: new `stage/files/record.rs` (the record, moved out of `files.rs`);
changed `files.rs`, `apply.rs`, `apply/routes.rs`, `apply/effects.rs`,
`apply/test_home.rs`, `stage.rs`, `stage/routes.rs`, `stage/review.rs`,
`review/rows.rs`, `view/entries.rs`, `live.rs`, `llama/models.rs`,
`llama/models/launched.rs`, `llama/template.rs`, `library/target.rs`, and
their tests; outside `tests/models/applied.rs` (2 tests added, 1 extended)
and `tests/config/view.rs` (3 expectations: `next_start`).

### Last review round (13.6)

1. `GET /admin/config-dirty` checks nothing: a staged file whose record is
   older (13.5's form) or incomplete is still dirty, so the page can offer
   Revert; the review and the apply still refuse it (`pending_config_error`,
   revert and stage again).
2. Model keys: `source` takes effect at the next load and sets
   `reload_required` (the conductor's decision; S-11.1 lists it among the
   keys that are not load settings: for the owner); every `default_*`,
   `sha256`, `vram_gb` and `dominion` take effect at apply (S-2.26,
   S-11.1). `images` stays a load setting (S-11.1's table; S-14 not built).
3. Step c deletes the staged file first; while it cannot be deleted, its
   keys file and record stay with it, so it reads whole (the next start
   finishes it). Keys left by a stop after the staged file went are
   deleted at the next start.
4. The start-up recovery reads the staged keys as the record names them:
   a keys file the record does not name (a stop while staging) leaves
   everything as it is, so an unapplied key-only edit is never "finished".
   The old pairing-digest reader is gone.

Tests: 5 inside added, each seen failing first; 4 apply/recovery tests
and 1 staging test changed for the new order.
