# Plan for feature 22: models already on the computer

Written 2026-11-22 (sprint 11, overnight) by a planning helper. Nothing here
is built yet. ROADMAP-MENU.md feature 22; spec section 19 (S-19.1 to
S-19.50), S-9.7, S-9.8, S-9.23, S-1.5, S-17.18, with S-2.18 and S-2.19,
which section 19 leans on. Spec read at `gateway-spec@4a7197d`.

## In short (for the owner)

- **Today** the Gateway's model list shows only the models named in the
  settings file and the ones the Gateway downloaded itself.
- **Feature 22 adds:** models you already have, found and listed without
  copying anything: in the Hugging Face cache, LM Studio, Ollama, Hermes,
  files you put into the models folder, and folders you choose ("scan
  folders", also with `--scan-dir` for one run). They load like any other
  model. It also adds a folder browser for picking scan folders, "Show in
  Explorer", cache sizes, and "Clear" for the Gateway's own caches.
- **Safety:** the Gateway only ever reads the Hugging Face cache and other
  apps' folders. Nothing there is created, changed or deleted. Tests use
  only throw-away copies of those folders, never the real ones.
- **Ten parts** (22a to 22j), one helper session each. That is more than
  the menu's 3 to 4: section 19 has 50 items.
- **The page:** your mock already has the model list and "Remove from
  disk", so new models just show up there. Three things are not in the
  mock and need a sketch and your OK first: "Show in Explorer", the cache
  sizes and "Clear" screen, and the scan-folder screen with its folder
  browser. Only the behind-the-scenes parts are built now.
- **Two small spec conflicts** (PLAN.md question 10) have a safe reading
  below; the spec mostly settles both. One question needs a decision
  before its tests run: how tests keep the folder browser away from the
  computer's real drives (question 2).

## 1. What exists and what feature 22 adds

**Exists (`crates/gateway/src/library/`):** `library.rs` (419 lines: the
library, its 10-second wait, the last list kept); `known.rs` (the
`Known` row: `[[local_model]]` entries then downloads, S-19.3 between
those two); `found.rs` (download records in `<models>/<org>/<repo>`,
marks); `gguf.rs`, `facts.rs` (headers); `hide.rs` (S-3.9 to S-3.11:
paths hidden, location codes, public names); `target.rs` (what a load
names; downloads load with 32,768 tokens and q8_0); `shared.rs` (one disk
job per key, waited for only so long); `remove.rs` + `remove/erase.rs` +
`remove/routes.rs` (Remove from disk, preview; handle-checked deletes
that never follow a link). `startup/places.rs` (every place, from an
environment closure; Hugging Face cache from `HF_HUB_CACHE`/`HF_HOME`),
`startup/safeguard.rs` (R-41), `settings/folders.rs` (S-2.18 for the
three folder settings), `settings/values.rs` (`scan_dirs` read for shape
only). Conformance: `src/env.rs` builds each test Gateway's environment
from nothing (home, `LOCALAPPDATA`, `TMP`, XDG all inside the test folder;
`OLLAMA_MODELS`, `HERMES_HOME`, HF variables never passed on; no `PATH`).

**Not there yet that 22 needs:** S-2.19's three lists (nothing checks
`.unsloth` today); a store of "models found on disk" kept between
updates (S-19.2; today the disk is re-read per call); `GET /admin/config`
and staged edits (feature 26).

**Out of feature 22:** S-19.39 (feature 42); S-19.47 and the Linux/macOS
half of S-19.45 (feature 40); writing `download-folders.toml` (S-18.24,
feature 23: 22 only reads it); the `/v1/models` side of S-19.2 and S-9.23
(feature 10, question 5); S-19.42 and S-19.44 (question 6); the page
(section 3).

## 2. The parts, in build order

Every part: tests first, named with the ID; new routes get
`Access::ThisComputerKeyOrCookie` (feature 7; `/admin/reveal` and
`/admin/orphans` are on C-10.4's list), a description and an example, and
`cargo xtask docs` refreshes `docs/openapi.json`; disk work runs through
`library/shared.rs` with a wait (decision 13: 500 `blocking_task_failed`
past it); lines leave `not-yet-built.txt` only when fully built. Outside
tests go in a new `gateway-conformance/tests/found.rs` + `tests/found/`
(one module per part). Builders for fake app folders (HF cache layout,
LM Studio, Ollama manifests and blobs, Hermes) go in a new
`gateway-fakes/src/apps.rs`, with an `untouched` check (every file's name,
size and modified time before and after) used by every test that has a
fake HF cache or app folder. Inside tests make their own small layouts
with `llama/scratch.rs` and `remove/erase-tests.rs`'s `link_folder`.

### 22a. Protected places and other apps' folders (first)
- **IDs:** S-2.19 (the three lists, R-55, R-56); S-2.18 for scan folders
  and `--scan-dir`; S-2.16's "refused by S-2.19" for `cache_dir` and
  `model_storage_dir`; R-41.3 for the new places.
- **Files:** new `settings/protected.rs` (other apps' private folders by
  part name, judged from text after `.`/`..` and again on a resolved
  path; system folders; credential folders; `.studio_links` and the
  Gateway's own Ollama link folder as "never walked"). New
  `startup/places/others.rs` (split from `places.rs`): LM Studio's three
  folders, Ollama's folders, Hermes' root and two model folders, from the
  home folder and an environment closure only, never `std::env`
  directly. `places.rs` `all()` lists them, plus scan folders and the
  remembered folders, so the safeguard checks them at start.
  `settings/folders.rs` gains the S-2.19 problem.
- **Fakes:** none.
- **Tests first (inside):** `s2_19_a_part_named_as_a_private_folder_is_refused_any_case`, `s2_19_dot_dot_is_worked_out_before_judging`, `s2_19_a_resolved_path_leading_into_one_is_refused` (the resolved text is passed in; no such folder is made, question 3), `s2_19_system_folders_on_windows`, `s2_19_credential_folder_names`, `s2_16_cache_dir_inside_a_private_folder_is_an_invalid_configuration`, `s19_10_s19_11_s19_13_other_apps_folders_come_from_home_and_variables` (fake closure: `OLLAMA_MODELS`, `HERMES_HOME` forms, `LOCALAPPDATA` missing).
  **Outside:** `r41_a_gateway_whose_ollama_models_is_outside_temp_is_refused`, `r41_hermes_home_outside_temp_is_refused` (text only, as `safeguard.rs` does), `s2_19_model_storage_dir_in_a_private_folder_stops_start_up`.
- **Libraries:** none.

### 22b. The disk update and the Hugging Face cache
- **IDs:** S-19.1 (order, one listing per file, skips), S-19.2 (start-up,
  each `GET /admin/library`, download finished; removal once idle),
  S-19.3 (all places), S-19.6, S-19.14 (`hf_cache` row), S-9.7 and S-9.8
  for these rows.
- **Files:** new `library/disk.rs` (the found-on-disk store, one update at
  a time, add/remove rules) and `library/disk/hf_cache.rs` (repos in name
  order, at most 2,000; newest snapshot; versions by S-17.16's labels
  from `download/label.rs`; split models complete only). `known.rs` takes
  the store's list. `downloads/run.rs` asks for an update when a job ends.
- **Tests first (inside):** `s19_6_each_complete_version_of_the_newest_snapshot_is_a_model`, `s19_6_datasets_files_and_bad_names_are_skipped`, `s19_6_a_split_model_missing_a_part_is_left_out`, `s19_6_the_projector_follows_s17_16`, `s19_3_a_local_model_entry_wins_by_name_path_and_source`, `s19_1_a_file_found_twice_is_listed_where_found_first`, `s19_2_a_vanished_model_answering_a_request_stays_until_idle`.
  **Outside:** `s19_6_s19_14_cache_models_listed_read_only` (fake cache; `untouched` passes), `s19_2_a_finished_download_appears_without_restart`, `s9_8_cache_versions_are_named_org_repo_quant`.

### 22c. Hidden models, loading what was found, files put in by hand
- **IDs:** S-19.5 (R-67's extra repos too), S-19.4, S-17.18 (copies in the
  cache), S-19.7's rest (unrecorded GGUF files; copies in the cache),
  S-19.8, S-19.9, S-19.40 (the default cache when another is set; earlier
  locations from `hf-cache-history.toml` when the file is there).
- **Files:** new `library/disk/hidden.rs` (named so it is not confused
  with `hide.rs`, which hides paths), `library/disk/folder.rs` (S-19.9's
  rules, shared by 22d and 22e), `library/disk/models_folder.rs`;
  `found.rs` and `hf/versions.rs` count cache copies (S-17.18);
  `target.rs` loads a found model from where it is, with its projector.
- **Fakes:** fake llama-server records its `--model`/`--mmproj` (exists).
- **Tests first (inside):** `s19_5_hidden_repos_whole_name_any_case`, `s19_5_path_rules_stories260k_bge_and_cache_folder_names`, `s19_5_whisper_config_json_hides_at_most_4_mib_read`, `s19_9_one_model_gets_the_f16_projector_several_get_none`, `s19_9_only_the_first_part_of_a_split_model_counts`, `s19_8_two_levels_only_at_most_2000`, `s17_18_a_cache_blob_name_is_a_copy_identity` (skips with a note where file links cannot be made, as `erase-tests.rs` does).
  **Outside:** `s19_4_a_cache_model_loads_from_the_cache_without_fetching` (fake HF records no request; `untouched`), `s19_8_s19_14_a_file_put_in_the_models_folder_is_listed_by_its_path`, `s19_5_llama_cpp_test_models_are_not_listed`, `s19_40_the_default_cache_is_listed_when_another_is_set`.

### 22d. LM Studio, Ollama and Hermes
- **IDs:** S-19.10, S-19.11, S-19.12, S-19.13, S-19.46, S-19.14 rows.
- **Files:** `library/disk/lmstudio.rs`, `library/disk/ollama.rs`
  (manifests, layers, blob names), `library/disk/hermes.rs`; new
  `llama/links.rs` (S-19.12: links under
  `<home>/.runvil/runtime/ollama-links/<16 hex of the Ollama folder>/`,
  symbolic link else hard link, made beside then renamed so never seen
  half-made; never a copy; S-19.46: the manifest read again at load).
- **Tests first (inside):** `s19_10_downloads_folder_from_settings_json_with_bom`, `s19_10_publisher_model_layout_three_levels`, `s19_11_repo_names_for_library_namespaces_and_other_hosts`, `s19_11_each_skip_rule`, `s19_11_links_and_junctions_under_manifests_are_not_entered`, `s19_13_hermes_root_rules`, `s19_12_link_names_never_collide_across_folders_or_tags`, `s19_12_an_existing_same_file_link_is_kept`, `s19_12_no_link_possible_gives_the_spec_message`.
  **Outside:** `s19_10_s19_14_lm_studio_models_listed_by_path`, `s19_11_s19_12_an_ollama_tag_loads_through_a_link_not_a_copy` (fake server got the link path; blob untouched; free bytes unchanged), `s19_46_a_tag_pulled_again_loads_the_new_file`, `s19_13_hermes_models_listed`.

### 22e. Scan folders and remembered download folders
- **IDs:** S-1.5, S-19.15, S-19.16, S-19.17, S-19.18 (worked out; shown in
  `GET /admin/config` with feature 26, question 4), S-19.41, S-19.19
  (read only), S-19.14 rows.
- **Files:** `startup/cli.rs` (`--scan-dir`; 420 lines, so its tests move
  to `cli-tests.rs`); new `settings/scan_dirs.rs` (S-19.16's ten steps,
  which apply when); `library/disk/scan.rs` (S-19.17's five steps, the
  walk), `library/disk/scan_status.rs` (S-19.18: at most 64 opens, the
  Windows error numbers), `library/disk/remembered.rs` (reads
  `<home>/.runvil/download-folders.toml`; skips gone or refused folders).
- **Tests first (inside):** `s19_16_each_step_in_order_with_its_message`, `s19_16_a_saved_missing_folder_is_kept`, `s19_17_cache_inside_records_walk_lm_studio_and_ollama_layouts`, `s19_17_the_walk_never_enters_protected_or_link_folders`, `s19_18_status_ok_missing_permission_denied_unreadable_partial`, `s19_41_a_slow_folder_is_given_up_and_reported_slow` (a stand-in reader that blocks), `s19_19_versions_found_by_record_each_by_its_first_file`, `s19_19_a_remembered_folder_inside_the_models_folder_is_listed`.
  **Outside:** `s1_5_scan_dir_folders_for_this_run_only` (`gateway.toml` unchanged), `s1_5_a_refused_scan_dir_is_skipped_with_a_warning`, `s1_5_scan_dir_without_a_value_prints_usage_non_zero`, `s19_15_scan_dirs_in_gateway_toml_list_their_models`, `s19_16_a_network_scan_dir_in_gateway_toml_is_invalid`, `s19_19_models_in_a_hand_written_remembered_list_are_listed`.

### 22f. Remove from disk, the rest
- **IDs:** S-19.24 (refusals per kind; versions in remembered folders,
  inside their own subfolder only), S-19.26 (Remove part), S-19.28
  (cache and remembered versions), S-19.43 (question 7), S-19.27.
- **Files:** `library/remove.rs` (`Refusal` gains the spec's five texts;
  remembered-folder targets checked against the version's resolved
  subfolder); `remove/routes.rs` takes location codes (S-19.43); new
  `library/orphans.rs` (always empty).
- **Tests first (inside):** `s19_24_each_kind_is_refused_with_its_text_nothing_deleted`, `s19_24_a_remembered_folder_version_deletes_only_its_subfolder_files`, `s19_26_an_older_version_beside_a_newer_one_leaves_the_newer`, `s19_28_cache_versions_count_zero`, `s19_43_a_hand_put_file_and_unshared_projector_are_removed`.
  **Outside:** `s19_24_s19_26_hf_cache_model_refused_and_cache_untouched`, `s19_24_ollama_model_refused_blob_untouched`, `s19_27_orphans_is_empty_and_this_computer_only`.

### 22g. A model's path and "Show in Explorer"
- **IDs:** S-19.29, S-19.30, S-19.31, S-19.32 (Windows; macOS command
  built and unit-tested only).
- **Files:** new `library/reveal.rs` (place, checks in order) and
  `library/reveal/opener.rs` (builds `explorer /select,"<file>"` with
  `raw_arg`, or `explorer <folder>`; started, not waited for). Test builds
  never start it: like `startup/hand_off.rs` with the browser, they write
  the command line to `<home>/.runvil/test-revealed.txt` (S-19.32, R-49).
- **Tests first (inside):** `s19_32_windows_command_for_file_folder_and_quote_in_name`, `s19_32_macos_and_other_commands`, `s19_31_cannot_start_gives_500_reveal_error` (an opener that fails, passed in), `s19_31_checks_in_order` (blank, network, private, several share a file, none, gone).
  **Outside:** `s19_30_path_of_repo_and_version`, `s19_30_not_found_texts`, `s19_31_reveal_by_repo_records_the_command_and_opens_nothing`, `s19_31_reveal_by_file_for_an_lm_studio_model`, `s19_31_network_path_is_403_not_revealable`, `c10_4_reveal_from_another_computer_is_403`.

### 22h. Suggested folders and the folder browser
- **IDs:** S-19.20, S-19.21, S-19.22, S-19.23; S-19.45's `._` files (all
  systems).
- **Files:** new `library/browse.rs`, `browse/allowed.rs` (allowed
  places; drive roots, question 2), `browse/entries.rs` (filters, stored
  link targets read not followed, `has_models`), `library/suggested.rs`.
- **Tests first (inside):** `s19_22_each_check_in_order_with_status_and_code`, `s19_23_entries_sorted_models_plain_hidden`, `s19_23_a_link_naming_another_computer_is_left_out_unread`, `s19_23_truncated_after_2000`, `s19_21_drive_roots_skip_network_drives` (a fake drive list), `s19_20_only_folders_holding_a_model_suggested`, `s19_45_dot_underscore_files_left_out`.
  **Outside (after question 2):** `s19_21_browse_the_temp_home`, `s19_22_outside_allowed_places_is_403`, `s19_20_suggests_the_fake_lm_studio_and_ollama_folders`.

### 22i. Cache sizes
- **IDs:** S-19.33, S-19.34, S-19.35, S-19.36, S-19.37, S-19.49, S-19.50,
  S-19.48 (question 9).
- **Files:** new `library/caches.rs`, `caches/rows.rs` (the table, from an
  environment closure, home and temp folder), `caches/measure.rs` (checks,
  walk without following links, a minute kept, background after 2 s),
  `caches/routes.rs`. Free space through `system/disk.rs`.
- **Tests first (inside):** `s19_33_each_row_from_its_variable_else_usual_folder`, `s19_33_matplotlib_patterns_only`, `s19_35_each_check_message`, `s19_35_a_variable_set_to_home_is_never_walked`, `s19_36_blocked_reasons_and_totals`, `s19_49_slow_rows_answer_last_size_with_refreshing`, `s19_48_pip_and_npm_asked_with_a_stand_in`.
  **Outside:** `s19_36_rows_and_sizes_in_the_temp_home`, `s19_36_bad_refresh_word_is_400`, `s19_37_hf_hub_entries_largest_first_and_other_keys_400`.

### 22j. Clear
- **IDs:** S-19.38, S-19.26 (clear part), the S-19.34 clear sizes.
- **Files:** new `library/caches/clear.rs`, reusing `remove/erase.rs`
  for every delete, `llama/loads/hold.rs` for "in use", and the
  conversation saves of S-10.18.
- **Tests first (inside):** `s19_38_runtime_cleared_except_in_use_links_and_copies`, `s19_38_models_folder_cleared_except_scan_and_remembered_folders_and_in_use`, `s19_26_s19_38_clear_keeps_files_local_model_entries_name_by_path` (conflict 1), `s19_38_a_link_or_junction_is_removed_never_followed`, `s19_38_other_keys_refused_with_blocked_reason`, `s19_38_key_list_checks`.
  **Outside:** `s19_38_clear_runtime_frees_and_reports_sizes`, `s19_38_hf_hub_named_is_refused_cache_untouched`.

## 3. The page

**In the mock (no sketch needed):** the Local list and a model's panel
(title, author, quant row, Load, Unload, Remove from disk with "Frees n
GB"). Models found on disk arrive as ordinary library rows, so they show
up with no page change; the greyed "Stored outside the Gateway's models
folder" note is built (decision 59). The Settings, System storage box is
in the mock but belongs to features 26 and 35.

**Not in the mock (sketch and owner's OK first; no page code planned).**
They are page items S-20.33, S-20.34 and S-20.41, which the menu puts in
feature 36:
1. **"Show in Explorer" (S-20.34):** a button in a local model's panel,
   near Remove from disk; it is left out in Workshop's panel for a model
   with no `repo`; what an error looks like (S-19.31's 404, 403, 500).
2. **Cache sizes and Clear (S-20.33), under Settings, System:** rows by
   group (packages, compile, models, gateway) with size, entry count and
   path; tick boxes only on the Gateway's own rows (models folder only by
   hand); `blocked_reason` text on the others; total, clearable total,
   free space; Refresh; a Hugging Face row opening its contents; the
   confirmation listing what goes and "cannot be undone"; the result
   (freed, errors, "in use"). Needs the Settings screen (feature 35).
3. **Scan folders (S-20.41):** the folder list with status chips (`ok`,
   `missing`, `permission_denied`, `unreadable`, `partial`, `slow`) and
   model counts; "include subfolders" switch; remove; "for this run only"
   for `--scan-dir` folders; a path box; suggested-folder chips; and the
   folder window (current path, parent, subfolders with a "has models"
   mark, "show hidden", model files here, suggestions, "truncated" note,
   S-19.22's refusals). It stages edits, so it also waits for feature 26.

## 4. The two PLAN.md question-10 conflicts

1. **Can "Clear" delete a file a `[[local_model]]` entry names (S-19.26
   against S-19.38)?** *The spec settles it:* S-19.26 lists "a file a
   `[[local_model]]` entry names by its path" among what is never
   deleted and says "clear never empties them". S-19.38's exception list
   only leaves it out. *Recommendation (safer, one function to change):*
   Clear never deletes a file any `[[local_model]]` key names by a path
   (the model, its projector, `chat_template_file`, adapters), nor the
   folders on the way to it. A file an entry names as `org/repo:QUANT`
   is a download, so Clear deletes it and the entry reads
   `downloaded: false` (S-19.38's last sentence). Kept files are left out
   of `clear_size_bytes` (S-19.34) and are not reported as errors.
2. **When does a remembered download folder leave the list (S-18.24 and
   S-19.19)?** *The spec mostly settles it:* S-18.24's only rule is the
   cap of 64, dropping the one used longest ago; S-19.19 says a gone or
   refused folder "stays remembered". *Recommendation (safer, one
   function):* the cap is the only way out. Removing a folder's last
   model, the folder going missing, or a check now refusing it never
   drops it, and no route forgets one (that would be an extra: LATER.md).
   "Used" means a download started into it; the file keeps the folders
   newest first. 22 only reads the list; feature 23 writes it.

## 5. Questions (each with a recommendation)

1. **Ollama's Linux folders on Windows (S-19.11, S-19.20).**
   `/usr/share/ollama/...` and `/var/lib/ollama/...` would be read as
   `C:\usr\...` on Windows, a real folder outside every test folder (the
   safeguard would refuse every test Gateway). *Recommendation:* look at
   them on Linux and macOS only (feature 40); on Windows, `OLLAMA_MODELS`
   and `~/.ollama/models`.
2. **HARD STOP for 22h's outside tests: drive roots (S-19.21, S-19.23).**
   Probing Windows drive letters includes mapped network drives, and
   touching one makes Windows contact the server with the user's sign-in
   (CLAUDE.md: tests must never trigger Windows authentication). The
   spec names no way to give a test Gateway stand-in drives.
   *Recommendation:* (a) in the product, list only local drives
   (`GetDriveTypeW` fixed or removable; `windows-sys` already has the
   feature), probing each for at most 2 s, for S-2.18's own reason;
   (b) inside tests pass a fake drive list; (c) for outside tests, a
   test-build-only variable under R-49, `RUNVIL_GATEWAY_TEST_DRIVE_ROOTS`
   (empty means none), which `env.rs` always sets. Until (c) is agreed,
   22h is built with inside tests only.
3. **Folders named `.unsloth` / `.studio_links` in tests.** CLAUDE.md says
   never read any such folder. *Recommendation:* never make one; test
   "leads into" by giving the check a resolved path as text. If an
   outside test is wanted later, ask the owner whether an empty temp
   folder of that name, made by the test, is acceptable.
4. **S-19.18 and staged scan-folder edits need `GET`/`PUT /admin/config`
   (feature 26).** *Recommendation:* build the status work now, tested
   inside; S-19.15, S-19.16 and S-19.18 stay "partly built: staged edits
   and the report in `GET /admin/config` (feature 26)".
5. **S-9.23 and S-19.2's `/v1/models` part need feature 10's list** (today
   `/v1/models` lists only `[[local_model]]` entries, S-9.1).
   *Recommendation:* move them to feature 10, which comes next.
6. **S-19.42 and S-19.44** list safetensors, full models, image folders,
   unfinished cache downloads and speech repos for other engines and
   speech. *Recommendation:* move them to features 33 and 32. Without
   those, the rows could not load.
7. **S-19.43 changes decision 55:** files you put into the models folder
   become removable (with the page's confirmation). It is in the spec and
   in feature 22. *Recommendation:* build it in 22f, and tell the owner in
   the summary.
8. **S-19.41's "too long"** has no number. *Recommendation:* 5 s per scan
   folder, so the library still answers within its 10 s.
9. **S-19.48 runs `pip cache dir` and `npm config get cache`.** No time
   limit is given. *Recommendation:* only when found on `PATH`; 5 s each,
   then stopped by its handle; inside tests use a stand-in runner. The
   test environment passes no `PATH`, so nothing real runs.
10. **Where the code goes.** *Recommendation:* all inside existing areas
    (`library/disk/`, `library/browse/`, `library/caches/`,
    `library/reveal*`, `settings/protected.rs`, `settings/scan_dirs.rs`,
    `startup/places/others.rs`, `llama/links.rs`); no new top-level area.
    A separate `caches` or `folders` area would need the owner.
11. **Libraries:** none needed. Walking, JSON, TOML (`toml`), hashing
    (`sha2`), links (`std`), drive types (`windows-sys`) are all present.

## 6. Test safety

- The Hugging Face cache, LM Studio, Ollama and Hermes folders are other
  apps' folders. In tests they are only fake copies made inside the
  test's own temp folder, built by `gateway-fakes/src/apps.rs`, and
  removed afterwards.
- **How each place points at temp.** Outside tests: `env.rs` already sets
  the home folder (LM Studio's `~/.lmstudio` and `~/.cache/lm-studio`,
  `~/.ollama`, `~/.cache/huggingface/hub`), `LOCALAPPDATA` (Hermes on
  Windows), `TMP`/`TEMP`, `APPDATA`, XDG, and the test sets
  `OLLAMA_MODELS`, `HERMES_HOME`, `HF_HUB_CACHE`/`HF_HOME` or `[hf]
  cache_dir`, `[local] scan_dirs` or `--scan-dir` to temp paths. These are
  all variables and settings the spec names; no test-only variable except
  question 2's. Inside tests: every scanner takes its folders as
  arguments or an environment closure, never `std::env`.
- The cache list's variables (`UV_CACHE_DIR`, `PIP_CACHE_DIR`, npm, bun,
  torch, triton, CUDA, numba, matplotlib, vLLM, `HF_*`) are never passed
  on by `env.rs`, so every row lands in temp. Add them to `CLEARED`'s
  list and to the suite's own place check (`gateway-conformance/src/places.rs`).
- The safeguard (R-41.3) also checks scan folders, `--scan-dir` folders,
  other apps' folders, remembered folders and cache rows at start.
- The Hugging Face cache is only read. Every test with a fake cache ends
  with the `untouched` check; Remove from disk and Clear tests also check
  its files are all still there.
- "Show in Explorer" never opens a window in tests: test builds write
  the command to `test-revealed.txt` (22g). The real Explorer is checked
  by hand (QA.md).
- Ollama links are made only in the temp home's `runtime`. On this laptop
  file links fall back to hard links (same temp drive).
- No test lists a real drive root (question 2), runs real pip/npm, or
  makes a `.unsloth` folder (question 3).

## 7. The 500-line limit

Near the limit now: `library.rs` 419, `startup/cli.rs` 420,
`library/remove/routes.rs` 385, conformance `tests/library.rs` 335,
`tests/safeguard.rs` 345. Plan: new code in new files only (section 2);
`cli.rs` moves its tests to `cli-tests.rs`; `places.rs` gives
`places/others.rs`; new outside tests in `tests/found/*.rs`. All splits
stay inside existing areas (no approval needed; mention in each summary).

## Done: 22a

Behind the scenes only; nothing on the page changed, and no route answer
changed.
- **Other apps' private folders (S-2.19, R-55):** a folder setting with a
  part named `.unsloth` (any letter case; on Windows also with trailing
  dots or spaces, which Windows drops), judged after `.` and `..` are
  worked out, now makes the settings invalid at start-up with S-2.19's
  words: `[local] cache_dir` and `model_storage_dir` (S-2.16),
  `[local] llama_server_path` (S-13.1), `[hf] cache_dir` and each
  `[local] scan_dirs` folder. A network or device scan folder is refused
  too, with S-19.16's words (S-2.18). The check reads text only; nothing
  is looked at on disk. The same check judges a path the disk has
  resolved, for the parts that resolve paths later (22e, feature 23).
- **The other two lists (S-2.19)** are built and tested, ready for scan
  folders and download folders: the system folders (on Windows
  `%SystemRoot%`, `%ProgramFiles%`, `%ProgramFiles(x86)%`, each with its
  usual place when the variable is missing) and the credential and
  configuration folder names. So is "never walked" (R-56): the private
  folders, `.studio_links` and the Gateway's own Ollama link folder.
- **Other apps' folders and scan folders are now places the test
  safeguard checks at start (R-41.3):** LM Studio's settings file and two
  models folders, Ollama's folders (`OLLAMA_MODELS`, `~/.ollama/models`),
  Hermes' root and two models folders (from `LOCALAPPDATA` and
  `HERMES_HOME`, S-19.13's rules), and every scan folder. A test Gateway
  given `OLLAMA_MODELS` or `HERMES_HOME` outside the temporary folder stops
  before it touches anything. The test harness checks the same folders
  before it starts a Gateway.

Files: new `settings/protected.rs` (+ `protected-tests.rs`) and
`startup/places/others.rs` (+ `others-tests.rs`), split out beside
`startup/places.rs` inside the startup area; changes in
`settings/folders.rs` (the checks; `folded` moved to `protected.rs`),
`settings.rs`, `startup/places.rs`, `startup/places-tests.rs`,
`startup/safeguard-tests.rs`; conformance `src/places.rs` and the new
`tests/found.rs` + `tests/found/protected.rs`. No new library.

Left for later parts: `--scan-dir` (22e, with the command line); the
remembered download folders as safeguard places (22e, with their reader);
LM Studio's `downloadsFolder` (22d, read only after the safeguard has
checked it); S-19.11's two Linux folders (feature 40, question 1).

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md):
`%ProgramFiles%` and `%ProgramFiles(x86)%` default to their usual places
when not set; S-19.11's Linux folders are left out until feature 40; on
Windows a trailing dot or space, or a stream name after `:`, in a part
does not get around the private-folder check.

Review fixes (each test written first; which failed before the fix):
- Release builds: three `expect(dead_code)` marks that a release build
  never needed are gone (`Places.scan_dirs`, `Places.others`, `Others`);
  `cargo clippy -p gateway --release` failed before and passes now.
- A folder name followed by `:` and a stream name
  (`.unsloth::$INDEX_ALLOCATION`, `.unsloth:stream`), which Windows opens
  as the folder itself, is now refused like the folder for every setting
  the check guards (`s2_19_a_part_named_as_a_private_folder_is_refused_any_case`
  failed first).
- Scan folders at start-up now get all of S-19.16's text steps (1 to 4, 7
  and 8): a blank one is refused with `Path cannot be empty`, a bare drive
  or `/` with `The filesystem root cannot be registered`, a credential or
  configuration folder with `Credential or configuration directories are
  not allowed`. Every refusal reads `local.scan_dirs (<folder>): <message>`,
  the private one with S-2.19's sentence as its message (S-19.16 step 3).
  The checks moved into a new `settings/scan_dirs.rs` (+
  `scan_dirs-tests.rs`), a split inside the settings area
  (`s19_16_the_start_up_steps_in_order_with_their_messages` and
  `s2_19_a_scan_folder_in_a_private_folder_is_a_problem` failed first).
- A relative scan folder is read from the settings file's folder, like the
  other `[local]` folders (decisions 84 and 229), never the working folder
  (`s19_16_a_relative_scan_folder_is_read_from_the_settings_file_s_folder`
  failed first).
- Missing tests added: a scan folder outside the temporary folder is
  refused by the safeguard, inside (`safeguard-tests.rs`) and from outside
  (`found/protected.rs` `r41_3_a_scan_folder_outside_temp_is_refused`);
  both passed at once.
- not-yet-built.txt: S-2.19 and S-2.16 say the resolved-path half is not
  built (8.3 short names such as `UNSLOT~1` and links are not followed
  yet, with S-2.20); S-19.16 is partly built.

## Done: 22b

Behind the scenes only; nothing on the page changed. Models in the Hugging
Face cache now arrive as ordinary rows of the Local list.
- **The Hugging Face cache (S-19.6, S-19.14, S-9.8):** every GGUF version in
  the newest snapshot of each `models--<org>--<repo>` folder is listed as
  `<org>/<repo>:<label>` (the repo spelled as its folder spells it), with
  `added_by` and `location` `hf_cache`, `removable` false, `repo` null, its
  files and the projector S-17.16 picks. Datasets, files, bad repo names,
  older snapshots and split models missing a part are left out; at most
  2,000 entries of the cache are looked at. The cache is only read:
  nothing there is created, changed, renamed or deleted, a folder reached
  through a link is never entered, and a cache named as a network path or
  inside another app's private folder is never read. Remove from disk
  refuses these models (with the general refusal until 22f).
- **The found-on-disk store (S-19.1 to S-19.3):** the models found on disk
  are kept between updates, in S-19.1's order (the models folder's
  downloads, then the cache). One update runs at a time: at start-up (in
  the background), at each library call, and when a download finishes. A
  model no longer on disk is unloaded and removed once it answers nothing;
  until then it stays. An entry wins by name, by its file or by its
  `source`; a file found twice is listed where it was found first.
- **Fixed on the way:** a download sharing its projector with a download a
  `[[local_model]]` entry names was hidden from the list; only the model
  file counts now (S-19.3).

Files: new `library/disk.rs` (+ `disk-tests.rs`) and `library/disk/hf_cache.rs`
(+ `hf_cache-tests.rs`), inside the library area; changes in `library.rs`
(the store, `with_hf_cache`, `update_now`), `known.rs` (the listing rules
moved to `disk.rs`), `remove.rs` (reads the cache too, for what other
models use), `routes.rs` and the `list_library` example, `downloads.rs` and
`downloads/run.rs` (the update when a job ends), `startup/services.rs`,
`hf.rs` and `hf/versions.rs` (the version grouping shared). Fakes: new
`gateway-fakes/src/apps.rs` (a stand-in cache in Hugging Face's layout and
the `Untouched` check). Conformance: new `tests/found/hf_cache.rs`, and
`s19_2_a_finished_download_appears_without_restart` in `tests/downloads.rs`
(beside its helpers). No new library. `docs/openapi.json` refreshed.

Left for later parts: hidden repos (S-19.5) and loading from the cache
(S-19.4), part 22c; S-19.24's own refusal texts, part 22f; the update at
`GET /admin/config` and applies (feature 26); the `/v1/models` side
(feature 10).

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): a model loading
when its file vanishes stays until a later update; a snapshot is walked at
most 16 folders down and 2,000 entries per folder; the library's other
routes (model details, loads, Remove from disk) also update first, as they
read the disk today; folder links in the cache are not entered; the update
at a finished download runs after the job has ended; `models--` is matched
in lower case, as Hugging Face writes it; the first update at start-up runs
in the background.

Review fixes (each test written first and seen failing, except where said):
- **Links are judged before they are followed (S-2.18, S-2.19):** every
  link on the way to a cache file, the cache folder itself and the paths
  Remove from disk resolves is read with `read_link` first; a target naming
  another computer or a device, or leading into another app's private
  folder, is refused (the file is not listed, nothing is followed). A
  relative target is read from the link's folder, `..` worked out from the
  text. New `library/disk/links.rs` (+ `links-tests.rs`); the three tests
  failed first. A junction test (folder links in the cache are never
  entered) passed at once.
- **Remove from disk on a cache model** answers 409 `not_removable` with
  S-19.24's words; inside and outside tests check status, code and text.
- **No reload is cancelled by the disk update:** the "idle?" check and the
  unload are one step under the states' lock (`Models::unload_if_idle`);
  a loading or busy model stays (`s19_2_an_unload_when_idle_...` failed
  first).
- **An older list never overwrites a newer one:** the last list is kept
  while the one-at-a-time lock is still held (no test: a timing race).
- **A cache in a system or credential folder is never read** (S-2.19 as
  S-2.17 checks a cache), checked when the library is made.
- **The update compares names with a set**, and a snapshot without GGUF
  files is skipped at once (no test: speed only).
- **S-2.20 is built from the text:** a models folder or llama.cpp folder
  that is the cache, inside it or holds it stops start-up with S-2.20's
  words (inside and outside tests failed first); a cache refused by S-2.18
  or S-2.19 is never compared. Links are not followed yet (not-yet-built).
- **Outside download test:** nothing seen from outside shows the found
  models without a library call (which updates first), so it cannot tell
  the job's update from the call's; the inside test does (noted in it).

More decisions proposed: S-2.20's `local.cache_dir (<folder>)` names the
llama.cpp folder, the one that overlaps; at most 32 links are followed on
the way to one path.

## Done: 22c

Behind the scenes only; nothing on the page changed. The Local list now
also shows files put into the models folder by hand, and leaves out helper
models.
- **Hidden models (S-19.5):** llama.cpp's test models (`ggml-org/models`,
  `stories260k.gguf`), the speech and embedding helpers (SPEC's 32 repos,
  R-67's 14, `bge-small-en-v1.5` files, a folder whose `config.json` names
  Whisper, at most 4 MiB read) and the embedding model in use
  (`[local] embedding_model` and its GGUF repo) are left out of the models
  folder and the Hugging Face caches. `[[local_model]]` entries are never
  hidden.
- **Files put into the models folder (S-19.8, S-19.9, S-19.14):** GGUF files
  directly in the models folder and one folder down are listed by their full
  path (`added_by` `models_folder`, `location` `gateway`, not removable),
  with S-19.9's projector rule; a split model is listed once, by its first
  part, with the other parts found beside it. At most 2,000 entries are
  looked at.
- **Downloads without a record (S-19.7):** GGUF files in an `<org>/<repo>`
  folder that no record lists are labelled into versions and listed as
  downloads (a download whose record could not be written still shows).
  Any folder two levels down counts as `<org>/<repo>`, as the spec says.
- **Copies in the Hugging Face cache (S-17.18):** a record whose files are
  in the cache (same size; a cache link's blob name is its SHA-256) is
  listed, with `location` `hf_cache`, not removable; Remove from disk
  refuses it with the cache's words. The version list counts cache copies
  for `downloaded`. Downloads do not yet reuse cache copies (S-18.2).
- **Loading a found model (S-19.4):** it loads from its file where it was
  found (the cache's own files, never fetched, the cache untouched), as an
  entry whose `source` is that file. The projector is found with it but is
  not given to the model server until vision (S-14) is built.
- **The default cache (S-19.40):** `<home>/.cache/huggingface/hub` is listed
  too, read only, after the cache in use, when another one is set.

Files: new `library/disk/hidden.rs`, `disk/folder.rs`, `disk/models_folder.rs`
(each with its `-tests.rs`) and `disk/sources-tests.rs`; changes in
`library.rs` (the cache builder moved to `disk.rs`, now 460 lines), `disk.rs`
(`Sources`, the builders), `known.rs`, `found.rs`, `target.rs`, `remove.rs`,
`disk/hf_cache.rs` (`cache_copy`), `download/record.rs`
(`Copies::with_cache`), `hf.rs`, `hf/routes.rs`, `hf/versions.rs`,
`settings.rs` (`embedding_model` read), `startup/services.rs`,
`downloads/job.rs` and `downloads/run.rs` (models folder only, as before),
the `list_library` description and example. Conformance: new
`tests/found/models_folder.rs` and `tests/found/loads.rs`. No new library.
`docs/openapi.json` refreshed.

Left for later parts: S-19.40's earlier cache locations from
`hf-cache-history.toml` and "an older cache location some tools used"
(asked: S-2.17 says that list is used only for cache sizes, and the spec
names no older location); the projector at load (S-14); an adapter refused at
load (S-15.7); downloads reusing cache copies (S-18.2); hidden models in
other apps', remembered and scan folders (22d, 22e).

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): a split model's
other parts go with its first part; in the models folder a folder link is
never entered and a file link is judged before it is followed; the models
folder's own files come first, then each folder in name order; unrecorded
versions get S-17.16's projector among all the folder's projectors; a found
model's `source` is its first file; `[local] embedding_model` is read as
written for hiding (S-15.39's checks come later); a download with any file in
the cache is `hf_cache` and not removable.

Review fixes (each test written first and seen failing, except where said):
- **Remove from disk's words:** a `[[local_model]]` entry whose download's
  files are copies in the Hugging Face cache now gets S-19.24's cache text,
  not "a file you set in gateway.toml"
  (`s19_24_s17_18_an_entry_whose_download_is_a_cache_copy_gets_the_cache_text`).
- **Folder links are never entered in the models folder's downloads walk:**
  an owner or repo folder that is a link or junction, and a folder link on
  the way to a recorded file, are skipped, so nothing leads into another
  app's folder or to another computer
  (`s19_7_s2_19_the_downloads_walk_never_enters_a_folder_link`). The same
  test for the hand-put walk passed at once. Two Remove from disk tests
  (inside and outside) that used a linked repo folder now expect the version
  not to be listed at all (404 `model_not_found`, nothing deleted).
- **Cache copies and hidden-model checks judge every link first:** a linked
  `snapshots` folder or a linked folder inside a snapshot is never entered
  (`s17_18_s19_6_a_folder_link_on_the_way_to_a_cache_copy_is_never_followed`,
  also for the cache listing); `config.json` is read only once every link on
  its way is judged, and a linked `snapshots` folder is never read for it
  (`s19_5_a_linked_snapshots_folder_is_never_read`).
- **A download being written is not listed early:** while a download job is
  writing into a repo's folder, its files without a record are not listed
  (the record is written last). Its finished, recorded versions stay listed,
  so a model already running is not unloaded mid-download
  (`s19_7_s18_17_a_folder_a_download_is_writing_lists_no_unrecorded_version`).
  The library asks the download manager's jobs.
- **The copy-identity rule is tested from text** (a blob's name, the
  SHA-256 comparison), since this account cannot make file links and a
  junction cannot point at a file
  (`s17_18_a_blob_s_name_decides_a_copy_by_text`, passed at once: a
  refactor); the file-link half still runs where links can be made.

## Done: 22d

Behind the scenes only; nothing on the page changed. The Local list now also
shows the models of LM Studio, Ollama and Hermes, and an Ollama model loads
through links, never a copy.
- **LM Studio (S-19.10):** the `downloadsFolder` in `~/.lmstudio/settings.json`
  (with or without a byte-order mark; anything else is ignored),
  `~/.lmstudio/models` and `~/.cache/lm-studio/models`. GGUF files there, one
  folder down and two folders down (`publisher/model`) are listed by their
  path with S-19.9's projector rule, at most 2,000 entries per folder.
  Test builds read the `downloadsFolder` only when the test safeguard passes
  it (inside the temporary folder).
- **Ollama (S-19.11):** every manifest under `manifests`, any depth, name
  order, with S-19.11's repo names and every skip rule, listed as
  `ollama/<repo>:<tag>` with the blob files, `quant` from the config's
  `file_type`. Two tags sharing one blob are two models. The two Linux
  folders wait for feature 40.
- **Hermes (S-19.13):** the top level of `<root>/models` and `<home>/models`,
  name order; projectors, helper and calibration files left out; a split
  model once, by its first file, only when every part is there.
- **Rows (S-19.14):** `added_by` `lmstudio`, `ollama` or `hermes`, `location`
  `path`, not removable (Remove from disk refuses them; nothing is deleted).
  Hidden models (S-19.5) are left out of these folders too.
- **Loading an Ollama tag (S-19.12, S-19.46):** when its load starts, the
  manifest is read again, then links to the model's and projector's blobs are
  made in `<home>/.runvil/runtime/ollama-links/<16 hex of the Ollama
  folder>/<16 hex of repo:tag>/` as `<repo with / as ->-<tag>.gguf` and
  `...-mmproj.gguf`, one tag at a time: a symbolic link, else a hard link
  (this laptop: hard links), made under a temporary name and renamed into
  place. A link that is already the same file is kept; a tag with no
  projector loses only its old projector link. Every folder from
  `ollama-links` down must be a real folder of the Gateway's own; a link or
  junction there gives `... link directory is unavailable` and nothing is
  made. Failures answer 502 `model_load_failed` with S-19.12's words. The
  projector link is made but not given to the model server until S-14.
- **Only read:** nothing in LM Studio's, Ollama's or Hermes' folders is
  created, changed, renamed, locked or deleted; folder links are never
  entered (under `manifests`, and in LM Studio's walk), file links and the
  places themselves are judged by their target's text first, and the
  Gateway's own link folder is never walked.

Files: new `library/disk/lmstudio.rs`, `disk/ollama.rs`, `disk/hermes.rs`,
`disk/others.rs` (the places and their rows; each with its `-tests.rs`) and
`llama/links.rs` (+ `links-tests.rs`); `llama/loads/files.rs` split out of
`llama/loads.rs` (which files a load starts with), inside the llama area;
changes in `disk.rs` (`with_other_apps`, the Ollama sharing rule),
`disk/links.rs` (`read_judged`, `json_object`), `known.rs` (`ollama`),
`target.rs` (`Source::Ollama`), `settings/protected.rs`,
`startup/services.rs`, `llama.rs`, the `list_library` description and
example. Fakes: `Ollama` in `gateway-fakes/src/apps.rs`. Conformance: new
`tests/found/others.rs`. No new library. `docs/openapi.json` refreshed.

Left for later parts: remembered download folders and scan folders (22e);
S-19.24's own refusal texts for these rows (22f); the projector at load
(S-14); S-19.11's Linux folders (feature 40).

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): each Ollama tag gets
a link folder of its own (`<hex of folder>/<hex of repo:tag>`), since
`foo-bar:x` and `foo:bar-x` both read `foo-bar-x.gguf`; a manifest or config
file over 4 MiB reads as not JSON (also LM Studio's settings file); a file
link under `manifests` is read when its target is allowed, and the `blobs`
folder is judged like any path (not refused for being a link); a manifest
that no longer names a model at load gives `... could not materialize model
blob`; load failures keep the usual `model "<name>": ` start before
S-19.12's words; the Ollama walk has no entry cap (KNOWN-ISSUES K-14 says to
ask the owner before adding one); Hermes' folders have no entry cap (the
spec names none); a test build skips a `downloadsFolder` the safeguard
refuses, with a warning.

Review fixes (each test written first; which failed before the fix):
- **Calibration files (S-17.16):** now exactly the spec's rule: a name part
  `imatrix` at the start, or at the end unless a quant comes before it
  (`X-Q4_K_M-imatrix.gguf` is a model, `X-imatrix.gguf` is not), or a name
  ending `.imatrix`; before, only names starting `imatrix` counted. Shared by
  downloads, the version list, the cache and Hermes
  (`s17_16_calibration_files_imatrix_at_the_start_or_end_unless_a_quant_comes_before`
  failed first).
- **The link folders:** every level from `.runvil` down (`runtime`,
  `ollama-links`, both hex folders) is checked to be a real folder, one at a
  time, before anything is made in it; nothing follows a link any more
  (`create_dir_all` is gone). The new test (junctions at each level) passed
  at once: on this laptop the old code also failed there, by chance.
- **A folder, or a link or junction to one, at a link's own name** is never
  replaced; the load fails with S-19.12's model words
  (`s19_12_a_folder_or_junction_at_the_link_s_own_name_is_refused` failed
  first: the junction was replaced).
- **From outside:** a link folder that cannot be made answers 502
  `model_load_failed` with `Invalid Ollama manifest: link directory is
  unavailable` and starts no model server (passed at once).
- **LM Studio:** a relative `downloadsFolder` is ignored, never read from
  the working folder (the test passed at once in test builds, where the
  safeguard already refused it; release builds now check too).
- **Hermes:** split parts match with `-of-` and `.gguf` in any letter case,
  and `-00001-of-00000` is not a split (a plain model)
  (`s19_13_split_parts_match_in_any_letter_case_and_a_count_of_zero_is_no_split`
  and the title test failed first).

## Done: 22e

Behind the scenes only; nothing on the page changed. The Local list now also
shows the models in scan folders, from `gateway.toml` and from `--scan-dir`.
- **Scan folders (S-19.15, S-19.17):** each `[local] scan_dirs` folder (with
  its `subfolders` switch) is looked at after every other place. In each, in
  this order, each file once, at most 200 models: Hugging Face caches inside
  it (the folder and its `hub` folder), the Gateway's download records two
  levels down, the GGUF files in it (and with `subfolders` in every folder
  below, at most 2,000 entries, the models folder skipped), LM Studio's
  layout one and two folders down, and an Ollama layout. Rows are `added_by`
  `scan_folder`, `location` `path`, not removable, named by the first file's
  path (an Ollama tag as `ollama/<repo>:<tag>`); hidden models are left out.
  The same folder given twice is looked at once.
- **Only read:** nothing in a scan folder is created, changed, renamed or
  deleted (inside tests compare every file before and after; outside tests
  use the `Untouched` check). Folder links are never entered, file links and
  the folders themselves are judged by their target's text first, and
  another app's private folder or link folder and the Gateway's own link
  folder are never entered.
- **`--scan-dir` (S-1.5):** repeatable, several folders joined by `;`, empty
  parts ignored, for this run only (`gateway.toml` is never written). Each
  folder gets all of S-19.16's steps, the disk ones too (does not exist, not
  a folder, inside a system folder, not readable; a link on the way judged
  before it is followed, then the resolved folder checked again for a
  private folder), in the spec's order. A refused folder is logged as
  `--scan-dir folder skipped: <reason>` and start-up goes on; one already in
  `gateway.toml` is not added twice. Without a value: `--scan-dir needs a
  folder`, the usage text, exit status 2. The folders are places the test
  safeguard checks at start (R-41.3), except those their text already
  refuses.
- **A scan folder's status (S-19.18):** worked out and tested inside only
  (`ok`, `missing`, `permission_denied`, `unreadable`, `partial`; two
  levels, `snapshots` one more, `hub` as deep again, at most 64 opens, the
  spec's Windows error numbers). Shown in `GET /admin/config` with feature 26.

Files: new `library/disk/scan.rs` (+ `scan-tests.rs`) and
`library/disk/scan_status.rs` (+ `scan_status-tests.rs`), inside the
library area; `startup/cli.rs`'s tests moved to `startup/cli-tests.rs` (a
split inside the startup area, to stay under 500 lines); changes in
`library/disk.rs`, `disk/others.rs`, `disk/links.rs`, `library/found.rs`
(`recorded`), `library/routes.rs` (the `list_library` description),
`settings.rs`, `settings/scan_dirs.rs` (the `subfolders` switch, the text
steps for `--scan-dir`), `settings/folders.rs`, `settings/protected.rs`,
`startup/places.rs` (+ a test), `startup/services.rs`, `main.rs`.
Conformance: new `tests/found/scan.rs`. No new library.
`docs/openapi.json` refreshed.

Left for later: remembered download folders (S-19.19: their layout of one
subfolder per revision comes with feature 23, which writes them); a slow
scan folder (S-19.41: given up after a time and reported `slow`); the
report in `GET /admin/config` and staged scan-folder edits (feature 26).

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): a relative
`--scan-dir` folder is read from the folder the Gateway was started in; a
`--scan-dir` folder is listed as typed, not as the disk resolves it; a link
on the way to a `--scan-dir` folder that may not be followed is refused with
S-19.16 step 2's words; step 3's reason names `--scan-dir`; the 200-model
cap counts before hidden models are left out; a model file found in an
earlier step is left out of S-19.9's choice in later steps; `--scan-dir`
folders have `subfolders` off; the status's folder links are never opened;
the GGUF walk stops 64 folders down.

Review fixes (each test written first; which failed before the fix):
- **A shared projector no longer hides a version:** only model files count
  when a scan folder's files are matched, never the projector, so a vision
  repo's Q8_0 is listed beside its Q4_K_M (cache versions and download
  records alike), and two Ollama tags sharing one file are two models
  (`s19_17_versions_sharing_a_projector_are_all_listed` and
  `s19_1_s19_17_two_ollama_tags_sharing_a_blob_are_two_models` failed first).
- **The skip line is S-1.5's exactly:** `--scan-dir folder skipped:
  <reason>`, without the folder (the outside test now checks the whole end
  of the line; written with the fix).
- **S-19.16's order for `--scan-dir`:** steps 5 and 6 (does not exist, not a
  folder) now come before 7 and 8 (bare drive, credential folder), so
  `--scan-dir X:\` with no X: drive says `Path does not exist`
  (`s19_16_s1_5_disk_steps_5_and_6_come_before_steps_7_and_8` failed first;
  the test picks a free letter from Windows' list of drive letters and
  looks at no drive). A bare root is never a safeguard place.
- **Missing tests added (passed at once):** a junction whose target is in
  another app's private folder, and a network path, are refused with step
  2's words and never walked (the private target is never made); a helper
  model in a scan folder is hidden (S-19.5); Remove from disk refuses a
  scan-folder model and leaves its file (S-19.24).
- **The GGUF walk no longer calls itself:** it keeps a list of folders to
  look at and stops 64 folders down
  (`s19_17_the_walk_stops_64_folders_down` failed first).

## Done: 22g

Behind the scenes only; nothing on the page changed (the "Show in Explorer"
button waits for the sketch and your OK).
- **A model's path (S-19.29, S-19.30):** `GET /admin/model-path?model=`
  gives where a repo or one version sits: the repo's folder in the models
  folder, else its newest snapshot in the Hugging Face cache, else its cache
  folder; a version's first file, found as a load finds it (its download
  record, else matching names; the models folder first, then the cache),
  never asking Hugging Face. Answers 400 for a bad repo or version, 404
  `model_not_found` with the spec's two texts, 403 `not_revealable` for
  another app's private folder.
- **"Show in Explorer" (S-19.31):** `POST /admin/reveal` by repo
  (`{"model": "org/repo[:label]"}`) or by file (`{"path": ..., "model":
  ...}`) for a listed model outside the Hugging Face cache (a file set in
  `gateway.toml`, the models folder, scan folders, LM Studio, Ollama,
  Hermes). The spec's checks in order: blank; another computer or a device
  (refused from the text alone, before any file call, so no computer is
  ever contacted); another app's private folder from the text; then the
  listed models, compared where each file really leads (links judged by
  their target's text before they are followed), letter case ignored on
  Windows: several share it (400), none (404), it leads into a private
  folder (403), it is gone (404). The file manager not starting is 500
  `reveal_error`. Paths are shown to every caller these routes admit
  (S-3.9).
- **How it is opened (S-19.32):** Windows `explorer /select,"<file>"` (one
  raw argument; the folder above when the path holds `"`) or `explorer
  "<folder>"` (see the review fixes); macOS `open -R` / `open`; elsewhere `xdg-open` on the folder.
  Started, not waited for. Test builds never start it: like the browser
  (`startup/hand_off.rs`), they write the command line to
  `<home>/.runvil/test-revealed.txt` in the test's own home, and unit
  tests use an opener that fails or a record. The real Explorer is checked
  by hand (QA.md Q-87).
- **Access:** both routes this computer only, with the key or the sign-in
  cookie (C-10.4, S-3.4, S-3.6); `/admin/reveal` is in the cross-site and
  cookie tests' list of routes that change something.

Files: new `library/reveal.rs` (+ `reveal-tests.rs`), `library/reveal/opener.rs`,
`library/reveal/routes.rs` (a new file inside the library area, to keep
`reveal.rs` small) and three examples; changes in `library.rs` (the opener),
`library/remove.rs` and `remove/routes.rs` (the repo and version checks
shared), `library/disk/hf_cache.rs` (`newest_snapshot` shared),
`startup/places.rs` (`revealed`), `startup/services.rs` (test builds'
record), `http-tests.rs`, `http-keyless-tests.rs`. Conformance: new
`tests/found/reveal.rs`; `tests/security.rs` (CHANGING). No new library.
`docs/openapi.json` and the page's generated types refreshed.
`not-yet-built.txt`: S-19.29 to S-19.32 removed; C-10.4 now "partly built"
(its routes not built yet listed).

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): a body with a text
`path` is the by-file form even when blank (then 400 `path or model is
required`); a body not JSON, or with neither as text, is that same 400;
every reveal not-found is 404 `reveal_path_not_found` "Model not found on
the computer", a missing version included; the private-folder message
names the setting `path`; a place whose links may not be followed is
refused as a private folder; the by-file match is on each model's first
file; the C-10.4 test is inside the code (a peer address put on the
request), as feature 7 does, since no test may listen where another
computer could reach it.

Review fixes (each test written first where it could be; which failed
before the fix):
- **Explorer by its full path:** `explorer.exe` in the Windows folder
  Windows names (`GetSystemWindowsDirectoryW`), never looked for, as the
  browser's `rundll32.exe` is (decision 128); a unit test checks the
  program path (the Windows command test was rewritten with the fix).
- **The private-folder text check before the disk is read:** by file, a
  path in another app's private folder is now refused beside the network
  check, before the model list is read (moved; already tested by text).
- **Explorer outside the Gateway's job:** started through
  `startup/detached.rs` (no console, its own process group, outside the
  job), so its window stays open when the Gateway stops; `detached.rs`
  now takes one argument written as it is on the command line. Checked by
  hand only (test builds never start it).
- **Nothing opened late:** when the time to answer has run out, the file
  manager is not started even if the disk work finishes afterwards
  (`s19_31_nothing_is_opened_once_the_time_is_up` failed first).
- **A folder always quoted:** `explorer "<folder>"`, so a comma in its name
  cannot split it (in the rewritten Windows command test).

## Done: 22f

Behind the scenes only; nothing on the page changed (its Remove from disk
button and confirmation were already there).
- **Files put into the models folder by hand can now be removed (S-19.43):**
  their rows read `removable: true`, and Remove from disk deletes the file
  (a split model's other parts too) and its projector when no other listed
  model uses it, as for downloads: every target checked before anything is
  unloaded or deleted, each file checked again through its own handle, a
  link deleted only as a link, a file whose bytes another name keeps
  counted as 0. Decision 55's "later" item is now built.
- **Location codes (S-3.11):** `POST /admin/library/remove` takes a model's
  exact name or, for a model named by its path, its location code (what a
  program holding the key sees). It no longer takes a model's public name
  (the file name alone), which S-9.11 does not list for this route.
- **Each kind is refused with its own words (S-19.24, S-19.26), 409
  `not_removable`, nothing deleted:** the Hugging Face cache; `it belongs
  to LM Studio|Ollama|Hermes; the Gateway never deletes another app's
  files`; `it is in a folder you chose; the Gateway does not delete files
  there` (scan folders); a file a `[[local_model]]` entry names by its path,
  also when the entry reaches it another way (a linked folder).
- **Places inside the models folder stay safe (S-19.26):** a scan folder or
  an LM Studio, Ollama or Hermes folder placed inside the models folder
  keeps its files: a file put in by hand or a download sitting there reads
  `removable: false`, is refused with that place's words, and counts 0 in
  the preview. A place that holds the models folder keeps nothing of it.
- **The preview (S-19.28):** the cache's versions count 0 (tested).
- **`GET /admin/orphans` (S-19.27, C-8.5):** always `{"orphans": [],
  "total_bytes": 0}`; this computer only, with the key or the sign-in cookie
  (C-10.4).

Files: new `library/remove/kept.rs` (+ `kept-tests.rs`), inside the library
area; changes in `library/remove.rs`, `remove/routes.rs` (texts, description),
`library/known.rs`, `library/disk.rs` (rows in kept places not removable),
`library/routes.rs` (the orphans route, kept beside the library's routes as
the route-area check asks) and its example, `library.rs`, the `list_library`
description and example, `http-tests.rs`, `http-keyless-tests.rs`,
`disk/scan-tests.rs`, `disk/sources-tests.rs`, `remove-tests.rs`.
Conformance: new `tests/found/remove.rs`; `tests/found/models_folder.rs`
(`removable` true). No new library. `docs/openapi.json` and the page's
generated types refreshed by `cargo xtask docs`.
`not-yet-built.txt`: S-19.27 removed; S-19.24, S-19.26 and S-19.28 now miss
only the remembered download folders (feature 23); S-19.43 partly built
(the preview question below); `/admin/orphans` left C-10.4's line.

Left for later: remembered download folders (S-19.19's versions, each only
inside its own subfolder, `... is outside the folder it was downloaded
into`): feature 23 writes those folders and their layout, so their tests
(`s19_24_a_remembered_folder_version_deletes_only_its_subfolder_files`,
`s19_26_an_older_version_beside_a_newer_one_leaves_the_newer`) wait for it.

Question for the owner: S-19.43 says "the preview counts it", but the
preview (S-19.28) names models only by `repo` and `version`, and a file put
in by hand has no repo, so it is never counted there. The page already shows
such a row's own size as "Frees n GB". Nothing extra was built.

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): Remove from disk
takes exact names and location codes only, never public names; a scan or
other app's folder inside the models folder keeps its files (rows read not
removable, refused with that place's words), while one holding the models
folder keeps nothing of it; a downloaded version inside such a folder is
kept too; a hand-put file that a `[[local_model]]` entry reaches through
another spelling is refused as "a file you set in gateway.toml"; a projector
an entry names by its path is kept (S-19.25), not a refusal; the orphans
list's items are described as plain JSON objects (it is always empty).

Review fixes (each test written first; which failed before the fix):
- **A settings entry naming a download inside a kept place** (a scan folder
  or another app's folder placed inside the models folder) now reads
  `removable: false` like the download itself, and is refused with that
  place's words; the check runs over every listed model, entries included
  (`s19_26_an_entry_naming_a_download_in_a_kept_folder_is_not_removable`
  failed first).
- **Checked again where each file is opened for deleting:** the kept places
  and the files the settings name by path are now judged on the handle's own
  path too, not only the models folder, so a folder swapped for a junction
  into a scan folder between the check and the delete deletes nothing
  (`s19_26_a_folder_swapped_for_a_junction_into_a_kept_folder_deletes_nothing`
  failed first).
- **Each kind has its own arm:** a kind Remove from disk does not know gets
  a general refusal, `'<name>' was not removed: the Gateway does not delete
  it`, not the scan-folder words (`s19_24_an_unknown_kind_gets_the_general_refusal`
  and the route's text test failed first).
- **Test added (passed at once):** a file put in by hand that is a hard link
  to LM Studio's file is removed only as that name, frees 0, and LM Studio's
  file stays (this account cannot make file links).
- One shared `compared()` (in `remove/erase.rs`) instead of three copies.

More decision proposed: the general refusal's words above (the spec has
none for a kind it does not list).

## Done: page for features 9 and 22 (first part)

Built from the two sketches the owner approved (decisions 280 and 281).
Nothing in the Gateway itself changed; only the page.

What the owner sees now:
- **Settings in the rail**, under Local. It opens the Settings screen with
  its list on the left. Only built sections are listed, in the mock's
  order; today that is only **llama.cpp** (`#/settings/llama-cpp`;
  `#/settings` alone opens the first built section until System is
  built). It shows in the browser and in Workshop's panel.
- **The llama.cpp section** (S-20.31), as the sketch: the Installed card
  (release, build, age, "Update available: … (size)" or "Up to date",
  "Update to …", "What's new" with the release notes, links only to
  GitHub, everything else as plain text); the Builds card with Switch; the
  Install card when the Gateway has no install of its own (Automatic
  first). Questions open in place under the button: a download over 1 GB,
  a model answering while updating, a folder holding other files. While a
  job runs (also the automatic first install) a bar and its message are
  asked every second; at the end the page says how it went, and "Load your
  models again to use it." when the job says so. Other refusals show as
  red notices with their own words.
- **"Show in Explorer"** (S-20.34) in a local model's panel, between Unload
  and Remove from disk. It sends the model's Hugging Face name, or in the
  browser its first file and name. In Workshop's panel a model without a
  Hugging Face name has no button (paths are hidden there). Once it opens,
  the panel says "File Explorer opened at the model's file."; a refusal is
  a red notice.

How it is built: Settings sections sign themselves up like the frame's
parts (`registerPart` with the slot `settings`, a key, a label and an
order), so no file lists them; the router shows a screen's own sub-pages
(`#/settings/<key>`). The section lives in `web/src/parts/llama-cpp/`, the
screen in `web/src/screens/settings/`.

Tests: 20 new unit tests (registry and router, the llama.cpp answers,
words and controller, the library's first file, Show in Explorer), each
failing before its code; 7 new browser tests (5 for llama.cpp, 2 for
Show in Explorer) and the frame test now expects Local and Settings in the
rail. One full browser run: 62 passed, alarm quiet. S-20.31 and S-20.34
are off the not-yet-built list.

Choices made where the sketch or spec said nothing (proposed decisions):
1. "Show in Explorer" is offered only for a model with files on disk.
2. The large-download question comes first (from the size the page
   already has); the "model answering" question comes after the Gateway's
   refusal.
3. The page asks `GET /admin/llama/update` only while a job runs, not
   while idle; a job started elsewhere shows when the section is opened.
4. When the latest release cannot be looked up, the Installed card says
   "Could not check for an update: <reason>"; failed release notes say
   "What's new could not be read."
5. With the program named in gateway.toml or RUNVIL_LLAMA_SERVER, the
   section shows only the Gateway's reason, in an Installed card.
6. Each release-notes row, as the sketch: the tag in bold (the change's
   first link's label), the summary, then "release page" (only to GitHub).
7. After a page review: an install ends "llama.cpp <tag> is installed.",
   an update or switch "llama.cpp <tag> is in place.", and either "… is in
   place. Load your models again to use it." when the job says to reload
   (so also an automatic install says "is installed", since it never needs
   a reload). The CUDA build shows its version from the build's file name
   ("NVIDIA (CUDA 12.4)"), else "NVIDIA (CUDA)". "Already set to …" after
   Switch is a green notice. The job is not asked again while an answer is
   still out (up to 5 seconds), and late answers are ignored; core/poll.ts
   is unchanged.

## Done: 22h

Behind the scenes only; nothing on the page changed (the folder window
belongs to the model-folders screen, which waits for feature 26).
- **Suggested folders (S-19.20):** `GET /admin/folders/suggested` gives
  LM Studio's folders (its `downloadsFolder`, `~/.lmstudio/models`,
  `~/.cache/lm-studio/models`), then `OLLAMA_MODELS` and `~/.ollama/models`,
  each once, as the disk names it, only when it holds a downloaded model:
  an Ollama layout whose manifest's model file is there, or (breadth first,
  hidden folders skipped, at most 4,000 entries) a `.gguf` that is not a
  calibration file, a `.safetensors`, or a weights `.bin`. Files are judged
  by name only, never opened.
- **The folder browser (S-19.21 to S-19.23):** `GET /admin/folders?path=&show_hidden=`
  lists a folder's subfolders inside the allowed places (home folder,
  fixed drive roots, the Hugging Face caches, scan folders, LM Studio's,
  Ollama's and Hermes' folders, `~/models`), with S-19.22's nine checks in
  order and their statuses, codes and words, and S-19.23's answer
  (`current`, `parent`, sorted `entries` with `has_models` and `hidden`,
  `suggestions`, `truncated` after 2,000, `model_files_here`). It only reads.
- **Never contacting another computer:** a network or device path is
  refused from its text before any file call. Before any file call a
  path's drive letter must be one of this computer's own: Windows' own
  table says what the letter names (`QueryDosDeviceW`); a network device
  stops there, and only otherwise is the drive's type asked
  (`GetDriveTypeW`). A mapped network drive gets the network refusal; a
  letter not in use counts as not existing. The same check judges every
  link's stored target (read, never followed first), the allowed places
  and the suggestions. Drive roots are the fixed drives only, probed at
  once for 2 seconds; removable and CD drives are never probed. Test
  builds list no drive roots (question 2, decision 226).
- **macOS `._` files (S-19.45)** are left out of the browser, the
  suggestions and the library's lists (models folder, LM Studio, Hermes,
  scan folders, the Hugging Face cache, downloads without a record).
- **Access:** both routes this computer only, with the key or the sign-in
  cookie (C-10.4, S-3.4, S-3.6); in the cross-site and keyless outside
  tests.

Files: new `library/browse.rs`, `browse/allowed.rs`, `browse/drives.rs`,
`browse/entries.rs`, `browse/routes.rs` and two examples, and
`library/suggested.rs` (each with its `-tests.rs`), inside the library
area; changes in `library.rs`, `disk/links.rs` (`followable_where`),
`disk/folder.rs`, `disk/hf_cache.rs`, `found.rs`, `startup/services.rs`,
`http-tests.rs`, `http-keyless-tests.rs`. Conformance: new
`tests/found/browse.rs`; `tests/access.rs`, `tests/security/cross_site.rs`.
No new library (`windows-sys` already had the feature). `docs/openapi.json`
and the page's generated types refreshed. The two answers are written in
place in the document, not as named shapes, so `web/src/types/api.ts`
stays under 500 lines (now 491: the next routes will need its generator
to split it).
`not-yet-built.txt`: S-19.20, S-19.22 and S-19.23 removed; S-19.21 partly
built (the outside test of drive roots waits for decision 226); S-19.45
partly built (oMLX and Linux/macOS external drives, feature 40); S-2.18
now lists the folder browser as built.

Tests (each seen failing first, except where said): 20 inside tests for
22h, 18 failed against stubs (the device-text test and the "refused places
are never suggested" test passed against the stubs); 3 inside tests for
`._` files in the library's lists failed first; the access test and the
3 outside tests were written after the routes and passed at once.

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): drive roots are
the fixed drives only, judged by device name before type; test builds list
no drive roots; a mapped network drive is refused with the network words
and a letter not in use counts as missing, both without touching it;
another app's link folder and the Gateway's own Ollama link folder are
refused like a private folder; a place whose links may not be followed is
refused as a private folder (as reveal, decision 276); `show_hidden` is
checked before the path, its 400 reading `show_hidden must be true, false,
1 or 0`; `<name>` in the messages is the path as worked out from what was
asked; a hidden folder with models sorts with the folders with models;
`model_files_here` gives names, sorted, hidden ones only with
`show_hidden`; `has_models` never enters a link one level down; steps 6
and 7 judge both the path asked and where it leads; the two answers are
written in place in the OpenAPI document; `._` files are left out of the
library's lists too.

Review fixes (each test written first and seen failing):
- **Mapped network drives everywhere, not only in the browser:** the
  Gateway's one network-path check (`is_network_path`, which every link
  judgement uses) now also asks Windows' own table of drives, so a path
  or link target on a mapped drive (`Z:\...`) counts as another
  computer's and is never opened. This covers every place that judged by
  text only: scan folders, LM Studio's, Ollama's and Hermes' folders, the
  Hugging Face caches, the models folder walks, hidden-model checks,
  "Show in Explorer", Remove from disk, the llama.cpp program search, and
  the settings checks at start-up, where such a folder gets S-2.18's
  network message. Unit tests use a stand-in table, never the real one
  (`s2_18_a_folder_on_a_mapped_network_drive_is_a_network_folder`,
  `s2_18_a_link_to_another_computer_s_drive_is_never_followed`, and the
  library scan `s2_18_s19_11_an_ollama_folder_on_another_computer_s_drive_is_never_read`).
- **The safe direction:** only devices known to be this computer's own
  (disk volumes, CD, floppy, and `subst` letters on them) count as local;
  any other device, known network kinds and unknown ones alike, counts as
  another computer's and its type is never asked
  (`s19_21_s2_18_only_known_local_devices_count_as_this_computer_s`).
- **Only "nothing there" passes a link walk:** any other disk error
  refuses (`s2_18_only_nothing_there_counts_as_nothing_to_follow`).
- **Browser order:** a mapped drive gets step 1's refusal before step 2
  (`Z:\x\.unsloth`); a link to another computer's drive gets step 1's
  refusal; a path on a removable or CD drive outside the allowed places is
  refused before it is looked at (decision 298); a drive still being
  probed is not probed again (one thread per hung drive, not one per
  request). New browser tests: `\\?\C:\`, `\\.\C:`, an unused `Q:\x`, a
  junction to a stand-in remote folder, a junction into a private folder;
  entry names checked, not only counts; the suggestions route added to
  the keyless outside test.

- **A drive letter with no device is never touched** (a remembered
  network drive that is not connected can have none, and touching its
  letter makes Windows reconnect it and sign in): such a path is answered
  from Windows' table only. Every link walk refuses it; a `--scan-dir`
  folder there "does not exist"; a saved scan folder's status is
  `missing` without opening it; a `[[local_model]]` file there is "not
  downloaded" (a load answers `model_file_missing`); the llama.cpp setting,
  `RUNVIL_LLAMA_SERVER` and `PATH` folders there (and network `PATH`
  folders) are not looked in; a settings file there is not read or
  created; and `[local] cache_dir` or `model_storage_dir` there stops
  start-up with `<setting> (<folder>): Path does not exist` (the Gateway
  writes into them). `[hf] cache_dir` there is kept and never read. Tests
  (stand-in table): the decision, link walks, settings, status, the
  settings file failed first; the scan-folder and model-entry tests passed
  at once (the same answers as before, now without looking).

## Done: 22i

Behind the scenes only; nothing on the page changed (the cache sizes
screen comes after 22j, with the sketch already approved).
- **Cache sizes (S-19.33, S-19.34, S-19.36):** `GET /admin/caches` lists 19
  rows in the spec's order: other programs' caches (uv, pip, npm, bun,
  torch, Triton, CUDA, Numba, matplotlib, vLLM), the four Hugging Face
  rows and the Gateway's own four folders, each from its variable else its
  usual folder; with `paths`, `measured_paths`, sizes, entry counts,
  `clearable` (only the runtime and models folders), `blocked_reason`
  (the spec's words), the totals, and the free space and size of the drive
  of `<home>\.runvil`. `refresh=1` (and the spec's other words) measures
  again; any other word is 400.
- **Only read (S-19.35):** every folder is first judged as 22h judges
  places (another computer, a mapped or device-less drive, another app's
  private folder, links on the way by their stored targets): such a folder
  is never touched and is left out. Then the spec's checks in order, each
  with its message: not absolute, a link or junction, cannot be resolved,
  under two folders deep, not a folder, a protected place (the home folder,
  `.runvil`, the program's folders, Hugging Face homes and tokens) or
  holding one, inside the program's folders, holding another opt-in or
  matplotlib row's folder. So a variable set to the home folder or a drive
  root is never walked. Walks never follow links or junctions and never
  enter private folders, `.studio_links` or the Gateway's own Ollama link
  folder; at most 64 folders down, 2 minutes per row. Nothing is created,
  written or deleted.
- **Hugging Face rows:** also the same folder in every known Hugging Face
  home (the cache's home, earlier locations from `hf-cache-history.toml`,
  `~/.cache/huggingface`), none inside another; `system_disk_bytes` on the
  drive Windows runs from.
- **Kept a minute, slow rows in the background (S-19.49):** one measuring
  per row at a time; a row that took over 2 s answers its last size with
  `refreshing` true while measured again; a request waits at most 10 s.
- **pip and npm (S-19.48):** asked only when found on `PATH` (absolute
  folders on this computer's drives only, links judged), 5 s each, stopped
  by its handle; answers kept a minute. Test builds run only a program
  inside the temporary folder; unit tests use a stand-in; outside tests
  give an empty `PATH`.
- **`GET /admin/caches/{key}` (S-19.37):** the Hugging Face rows' entries,
  largest first; any other key is 400 with the spec's words.
- **Safeguard (R-41.3):** folders named by the cache variables (and
  `LOCALAPPDATA`, `APPDATA`, `XDG_CACHE_HOME`, `HF_HOME`) are places the
  test safeguard and the test harness check; the harness passes none on.
- **Access:** both routes this computer only, with the key or the sign-in
  cookie; in the cross-site, access and keyless tests.

Files: new `library/caches.rs` and, inside the library area,
`caches/rows.rs`, `caches/hf.rs`, `caches/ask.rs`, `caches/measure.rs`,
`caches/plan.rs`, `caches/answer.rs`, `caches/routes.rs` and two examples
(`hf.rs` split from `rows.rs`, `plan.rs` and `answer.rs` from `caches.rs`,
to stay under 500 lines), with `caches-tests.rs`, `rows-tests.rs`,
`ask-tests.rs`, `measure-tests.rs`; changes in `library.rs`, `system.rs`
(`drive_space`), `startup/places.rs` (+ test), `startup/services.rs`,
`http-tests.rs`, `http-keyless-tests.rs`. Conformance: new
`tests/found/caches.rs`; `found/protected.rs`, `access.rs`,
`security/cross_site.rs`, `safeguard.rs` (the real HF_HOME now gives two
lines), `src/env.rs`, `src/places.rs`. No new library. `docs/openapi.json`
and the page's types refreshed; answers written in place, `api.ts` at 493
lines, so its generator was not split.
`not-yet-built.txt`: S-19.33, S-19.36, S-19.37, S-19.48, S-19.49 removed;
S-19.34 partly built (clear sizes do not yet leave out what Clear keeps,
22j); S-19.35 partly built (Linux and macOS hard links and system drive,
feature 40); S-19.50 left (remembered folders, feature 23; storage pools).

Tests (each seen failing first, except where said): 15 of 17 inside tests
failed against stubs (the refresh-word test, written with the route, and
the "another computer is never touched" test passed against the stubs);
the safeguard places test failed first; the 4 outside tests were written
after the routes and passed at once.

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): a folder on
another computer, a device-less drive or behind a link that may not be
followed is left out silently, like a missing one; `paths` shows folders
as written, compared by where they lead; a link root is shown in `paths`
and blocked; the matplotlib message is `Refusing to empty <p>: it holds
the matplotlib cache <q>`; a row's `blocked_reason` comes from its own
folders only; before a row's first measuring ends it answers 0 with
`refreshing` true; `refresh` also measures slow rows in the background;
a walk stops 64 folders down and after 2 minutes (size so far, logged);
`clear_size_bytes` is the whole size until 22j; a link counts as an entry
of no size; the refresh 400 reads `refresh must be one of 1, true, yes,
on, t, y, 0, false, no, off, f or n`; test builds ask only a pip or npm
inside the temporary folder.

Review fixes (each test written first; which failed before the fix):
- **pip and npm end with everything they started:** each runs in a job
  object of its own set to end its processes when closed (new
  `llama::job::spawn_tree`, beside the Gateway's own job), placed there
  before it runs; past 5 s, or when it ends, the whole tree is ended, so a
  `.cmd` file's `node` or `python` never lingers and the readers end too
  (`s19_48_a_program_past_its_5_s_is_stopped_with_everything_it_started`:
  a stand-in `.cmd` starting a program that would outlive it; failed
  first). The shared runner (`llama/place.rs`) now has bounds; llama.cpp's
  `--version` tries and the other callers keep their behaviour (no job of
  their own), and keep at most 1 MiB of each stream.
- **Only the first 64 KiB of standard output is read** for pip and npm;
  standard error is not part of the answer; a failing program gives no
  answer (`s19_48_a_program_that_fails_or_answers_too_much` failed first).
- **They run in the temporary folder**, judged as any place first, never
  the Gateway's working folder
  (`s19_48_programs_run_in_the_folder_given_never_the_working_folder`
  failed first). The system asker with a stand-in on `PATH` and the
  test-build guard got a test (passed at once).
- **One ask at a time:** requests arriving while pip and npm are being
  asked wait and share the answers, `refresh=1` too
  (`s19_48_one_ask_at_a_time_shared_by_requests` failed first).
- **The breakdown answers in time:** its walk stops 1 s before the
  request's end and answers what was counted with `truncated: true`; one
  breakdown per row at a time
  (`s19_37_a_breakdown_out_of_time_answers_what_was_counted_and_says_so`
  failed first).
- **The time limit is checked at every entry**, not only between folders
  (`s19_35_s19_37_the_time_limit_is_checked_at_every_entry` failed first).
- **A link at a cache root** counts as a folder now only when, judged by
  22h's rules, it leads to one; folders are shown once by where they
  really lead, blocked ones too
  (`s19_35_a_link_root_counts_once_by_where_it_leads_and_only_to_a_folder`
  failed first).
- **Tests added (passed at once):** the 64-folder depth limit;
  `system_disk_bytes` is the Hugging Face bytes on the system drive (inside,
  and outside against the real `SystemDrive`). A duplicated test name was
  renamed (`s19_48_pip_s_and_npm_s_answers_place_their_rows`).

More decisions proposed: the breakdown answer gains `truncated` (the spec
has no mark; S-19.23's word); the breakdown's walk stops 1 s before the
request's 10 s; pip and npm run in the temporary folder; the shared
runner keeps at most 1 MiB of each stream for its other callers.

## Done: 22j

Behind the scenes only; nothing on the page changed (the cache sizes and
Clear screen waits for the approved sketch and the Settings, System
section).
- **Clear (S-19.38):** `POST /admin/caches/clear` with `{"keys": [...]}`
  empties only the Gateway's own caches: `gateway_runtime`, and
  `gateway_models` only when named. Every other key (other programs'
  caches, the Hugging Face rows, the logs, the llama.cpp install), and an
  own folder refused by S-19.35's checks, gets its `blocked_reason` in its
  result and nothing is touched. The answer: each key's `freed_bytes`,
  `removed_entries` and `errors`, the total freed, and the cache sizes
  measured again. Bad bodies are 400 `malformed_request` with the spec's
  words; a key named twice counts once.
- **Every delete is checked as Remove from disk's are** (`remove/erase.rs`):
  the entry is opened as itself, where its handle really is must be inside
  the folder being cleared and not kept, and it is deleted through that
  same handle. A link or junction is deleted as the link, never followed;
  a folder only once it is empty. Another app's private or link folder is
  never entered or deleted. Walks go at most 64 folders down.
- **Kept and reported `<path> is in use`:** the files of a model that is
  downloading, loading or loaded, and the whole folder of such a model's
  Hugging Face repo and of a download under way; an Ollama tag's links
  while its model starts or runs; a processor-only copy while the process
  its owner file names runs (S-1.16's rule). Ollama's own files are never
  touched (only the Gateway's links go).
- **Kept quietly (S-19.26, decision 224):** the Hugging Face caches,
  LM Studio's, Ollama's and Hermes' folders and scan folders that sit
  inside the folder; remembered download folders (read from
  `download-folders.toml`, only to keep them); files a `[[local_model]]`
  entry names by its path (a download it names as `org/repo:QUANT` is
  cleared and the entry reads `downloaded: false`); the program's other
  folders and the settings file with its companions; everything directly
  in `<home>/.runvil` when the models folder is that folder.
  `runtime/llama-slots` stays, emptied, while a model server starts or
  runs.
- **While it clears:** new loads wait, and while the models folder is
  cleared a new download gets the removal's 409 `remove_in_progress`.
- **Clear sizes (S-19.34):** `clear_size_bytes` and `clear_entry_count`
  of the two own caches now count what a clear would remove now, by the
  same walk without deleting.
- **Access:** this computer only, with the key or the sign-in cookie; in
  the cross-site, cookie, access and keyless tests.

Files: new `library/caches/clear.rs` (the walk, the library's clear) and
`library/caches/keep.rs` (what is kept), with `clear-tests.rs`, and two
examples, inside the library area; changes in `library/caches.rs`
(`Measured` clear sizes), `caches/answer.rs` (the answer, `blocked_reason`
shared), `caches/routes.rs` (the route, the key checks), `caches/rows.rs`
(`KEYS`, the settings file in `Own`), `remove/erase.rs` (Clear's entries:
links and empty folders), `settings/protected.rs` (`other_apps_folder`),
`llama/loads/hold.rs` (`held`), `llama/fallback/leftovers.rs` (two helpers
shared), `downloads.rs`, `downloads/job.rs`, `downloads/removal.rs` (the
hold), `startup/services.rs`, `http-tests.rs`, `http-keyless-tests.rs`.
Conformance: new `tests/found/clear.rs`; `security.rs` (CHANGING),
`access.rs`. No new library. `docs/openapi.json` and the page's types
refreshed; `api.ts` is at 495 lines, so its generator was not split.
`not-yet-built.txt`: S-19.34 removed; S-19.26 now misses only Remove from
disk in remembered folders (feature 23); S-19.38 partly built (a save
being written and the kept saved conversations: saving before an idle
unload, S-10.18, is feature 11's and not built).

Tests (each seen failing first, except where said): the 5 clear walk tests
and the 2 erase tests failed first; the refusals test passed against the
stub (the refusals were written with it); the key-list test was written
with the route and the download-hold test after it, both passed at once;
the 4 outside tests were written after the route and passed at once. The
models-folder test found that a library made without other apps kept no
scan folder (its link folder was empty); the keeper now names the
Gateway's own link folder itself.

Decisions proposed (not yet in OVERNIGHT-DECISIONS.md): new loads, and new
downloads while the models folder is cleared, wait or are refused with the
removal's words; a repo folder in use is kept whole (its versions share a
projector); a copy is in use while its owner runs; `llama-slots` stays
while a model server runs; the program's other folders, the settings and
the state folder's own files are kept; `clear_size_bytes` counts what is
freed (a link or a file another name keeps counts 0); `removed_entries`
and `clear_entry_count` count entries directly in the folder that go
entirely; the key count is checked as sent; results follow the order
first named; failures read `could not delete <path>: <reason>`; paths are
shown to every caller; Clear is not limited in time, as Remove is not.

Review fixes (each test written first and seen failing, except where said):
- **A folder that is, or lies inside, a place Clear never empties is
  refused whole:** when another app's models folder (LM Studio, Ollama,
  Hermes), the Hugging Face cache, a scan folder or a remembered download
  folder is the models folder or holds it, `gateway_models` answers `<path>
  is or lies inside <place>; it is not cleared`, nothing is touched and its
  clear size is 0. Such places inside the folder are kept whole. Before,
  Remove from disk's rule (a place holding the models folder keeps nothing
  of it) let Clear delete that app's files
  (`s19_26_s19_38_an_app_or_scan_folder_that_is_or_holds_the_models_folder_refuses_the_row`;
  the outside Ollama test passed at once).
- **The holds last as long as the deleting:** the held-back loads and
  downloads now go with the disk work (owned guards), so a caller going
  away mid-clear no longer lets a load or download start while files are
  deleted. Remove from disk had the same gap; fixed the same way
  (`s19_38_s19_24_the_holds_outlive_a_dropped_request`).
- **Checked again right before deleting:** each key's row is judged again
  just before it is emptied, and a link or junction on the way from
  `.runvil` to it refuses it with `Cache root is a symlink: <path>`,
  nothing followed
  (`s19_35_s19_38_a_state_folder_turned_link_is_refused_nothing_followed`).
- **Links to kept files are kept:** a `[[local_model]]` file (or a file in
  use) reached through a junction keeps that junction
  (`s19_26_s19_38_an_entry_file_reached_through_a_junction_keeps_the_junction`).
- **Hard links:** a file's bytes count once when all its names inside the
  folder go; the clear-size walk stops after two minutes (decision 310)
  (`s19_34_s19_38_a_hard_linked_file_counts_once_when_all_its_names_go`).
- **The settings file is known by what it is**, also when written in its
  8.3 short form (`s19_34_s19_38_the_settings_file_is_kept_by_what_it_is_not_its_spelling`).
- **Test added (passed at once):** a download under way keeps its files.
- Files: the walk moved to a new `library/caches/empty.rs` (split from
  `clear.rs`, to stay under 500 lines); new `caches/clear-safety-tests.rs`;
  changes in `remove/kept.rs` (`all`, `at_or_holding`), `remove/erase.rs`
  (an entry's identity and names), `remove.rs` and `remove/routes.rs`
  (holds), `llama/loads.rs` and `loads/hold.rs` (owned guards).

More decisions proposed: the refusal's words above; such a refused row's
`blocked_reason` in the cache sizes stays as the spec gives it (only the
clear size is 0); a scan folder holding the models folder (your home
folder, say) now stops Clear of the models folder (Remove from disk is
unchanged, decision 288).

Second review fixes (each test written first and seen failing, except where
said; new `caches/clear-spelling-tests.rs`):
- **The way from `.runvil` is worked out by what each folder is:** each
  folder on the way to the cleared folder is compared with the state folder
  where it really leads (letter case and 8.3 names do not matter), so a
  link on the way is found however the folders are written; a folder whose
  text says it lies in `.runvil` but whose way cannot be worked out is
  refused (`s19_35_s19_38_a_link_on_the_way_is_found_however_the_folders_are_spelled`).
- **8.3 names of kept links:** a place's last part is read as its long name,
  so `<models>\MYLONG~1\Mine.gguf` keeps the junction
  (`s19_26_s19_38_an_entry_through_a_short_named_junction_keeps_it`).
- **When Clear cannot tell what to keep, it clears nothing:** a
  `download-folders.toml` or `hf-cache-history.toml` that is there but over
  64 KiB, not text, not TOML, without its list, holding something other than
  absolute paths, or naming over 64 remembered folders, or an LM Studio
  settings file that cannot be read, refuses both own caches with `<path>
  is not cleared: <file> could not be read (<why>), so what it must keep is
  not known` (`s19_38_a_list_of_kept_places_that_cannot_be_read_stops_the_clear`).
  Earlier Hugging Face cache locations are now kept places too.
- **A scan, app or remembered folder reached through a junction inside the
  folder keeps that junction**
  (`s19_26_s19_38_a_scan_folder_reached_through_a_junction_keeps_the_junction`).
- **Test added (passed at once):** kept places spelled another way (capitals
  and a trailing separator; `\?\`) still count
  (`s19_26_s19_38_kept_places_spelled_another_way_still_count`).

## Done: page, cache sizes and Clear

Built from the approved sketch's "Caches (Settings > System)" view
(sketches/models-on-computer.html, decision 280). Only the page changed.

What the owner sees now:
- **Settings > System**, first in the Settings list (before llama.cpp), and
  what `#/settings` opens; in the browser and in Workshop's panel. It holds
  only the **Caches** card for now: the mock's other System content comes
  with feature 35.
- **The Caches card** (S-20.33): "Free space: …" and Refresh (which measures
  again, `refresh=1`) beside the title; one row per cache that has a folder,
  the Gateway's own first, then Hugging Face, then other programs', each
  with its size, folder(s), entry count and, where it is not cleared, the
  Gateway's reason; the total. A tick box only where the Gateway says the
  cache can be cleared; none is ticked for you, and the models folder says
  "Never ticked for you. Clearing it deletes every model in it, files you
  put there by hand included." A Hugging Face row has "Contents" (its
  breakdown, largest first; "Hide" closes it; a cut-short answer says so).
  When a size is still being measured, the card says so.
- **Clear** asks first, in place: "Delete these? This cannot be undone.",
  each ticked cache with what it would free now (the models folder adds
  "files you put there by hand included"), and with the models folder
  ticked the sketch's note "Models named by their own path in the settings
  are kept." Delete sends the ticked keys, then says "Freed … from N
  caches." and either "No errors." (green) or each error and "in use" line
  with its cache's name (amber); the sizes shown are the answer's. A
  refusal is a red notice and the ticks stay.

Files: new `web/src/parts/system/` (register.ts, draw.ts, caches-card.ts,
caches-controller.ts, caches-read.ts, caches-words.ts, caches.css, and
three Node tests beside them); `screens/settings/draw.ts` (comment);
`web/tests/caches.spec.ts` (new) and `llama-cpp.spec.ts` (System now comes
first, so the llama.cpp tests open its section). No new library.
`not-yet-built.txt`: S-20.33 removed.

Tests: 13 Node tests (words, answers, controller), all failing first (no
code yet); 4 browser tests (both modes: sizes, Refresh and contents; Clear
asking first, the result and a refusal), written after the card and passing
on their first run. One full browser run: 66 passed, alarm quiet.

Choices made where the sketch or spec said nothing (proposed decisions):
1. Row order: the Gateway's own, then Hugging Face, then other programs'
   (the sketch's order), each in the Gateway's order; caches with no
   folder are not shown.
2. The free-space pill reads "Free space: 112.0 GB": the answer does not
   name the drive (the sketch's "on C:").
3. Sizes: GB with one decimal, whole MB below 1 GB, whole KB below 1 MB.
4. A cache the Gateway could clear but blocks (a failed safety check) shows
   its reason and has no tick box.
5. The question lists what a clear would remove now (`clear_size_bytes`),
   not the whole size.
6. While sizes are still measured (`refreshing`), the card says "Some caches
   are still being measured; Refresh shows their newest sizes." and does not
   ask again by itself.
7. Each Clear error is shown as "<cache name>: <the Gateway's text>"; with
   any error the result note is amber, not green.
8. A Hugging Face breakdown is asked once and kept until Refresh or Clear;
   each entry shows its name and size, its path on hover.

Review fixes (the conductor's review; unit tests written first):
- **Nothing is ticked while a size is still measured** (the conductor's
  decision): the answer says only that some cache is still measured
  (`refreshing`), not which, so while it is true every tick box is shown
  disabled with the "still being measured" words, ticks already made go, an
  open question closes, and Clear sends nothing; so the question never shows
  a 0 or old size. (`s20_33_s19_49_a_row_being_measured_…`, failed first.)
- **A Clear without a usable answer** clears the ticks and asks the sizes
  again. A refusal from the Gateway is its red notice (nothing was cleared);
  no answer at all (a time limit, the network, the bridge, an answer that
  can't be read) says "Clear's result is not known: it may still be running.
  The sizes were asked again." (`s20_33_a_clear_without_a_usable_answer_…`,
  failed first.) Before, a refusal kept the ticks.
- **Keyboard focus:** the card is drawn afresh at each change; the control
  that had the focus (a tick box, Contents/Hide, Refresh, Clear, Delete,
  Cancel) gets it back, also Refresh once it is usable again.
- **Tests added (passed at once, the behaviour was already right):** Delete
  pressed twice sends once; Refresh closes an open question and keeps a tick
  on a cache still clearable; contents asked before a Refresh are not used;
  closing the card during a Clear uses no late answer.
- Browser tests: the focus, the disabled boxes while measuring, and the
  "not known" note after a 502 were added to `caches.spec.ts`. One full
  browser run: 66 passed, alarm quiet.
