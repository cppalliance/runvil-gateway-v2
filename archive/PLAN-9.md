# Plan for feature 9: llama.cpp, newest build, updates and fallback

Written 2026-11-21 (sprint 10) by a planning helper. Nothing here is built
yet. ROADMAP-MENU.md feature 9; spec section 13, S-1.4, S-1.6, S-1.16.

## In short (for the owner)

- **Today** the Gateway installs one fixed, tested llama.cpp build
  (`b12503`, the Vulkan build for Windows), only when it finds no llama.cpp
  at all. It checks the download's fingerprint and swaps it in safely.
- **Feature 9 adds:** the newest official build instead of the fixed one;
  the right build for the computer's graphics card (NVIDIA, AMD, Intel,
  or processor only); an install command; checking for updates, reading
  what changed, updating and switching builds through the Gateway's admin
  routes; and a safety net that retries a model on the processor when the
  graphics driver crashes.
- **Seven parts**, each one session and pushed on its own (9a to 9g).
  Tonight: **9a, 9b, 9c** (newest build and right card; the install
  command; install progress and the update check).
- **The page:** your mock has no llama.cpp screen at all, so every button
  (install, update, release notes, switch build, "this is a big download")
  needs a sketch and your OK first. Only the behind-the-scenes routes are
  built now.
- **Two things need you:** building llama.cpp from its source code
  (S-13.18) cannot be checked against a published fingerprint, so it is
  not built (question 1); and part of the processor safety net needs
  feature 13 first (question 2).

## 1. What exists and what feature 9 adds

**Exists (MVP 2, `crates/gateway/src/llama/`):** finding the program
(`find.rs`, S-13.1 without S-2.19); the record (`record.rs`, S-13.2);
asking GitHub for one tag (`github.rs`); download plus digest check and
one retry (`fetch.rs`, S-13.11); `.zip` unpacking (`unpack.rs`); `--version`
try and the safe swap plus repair (`place.rs`, S-13.13 to S-13.15); the
pinned automatic install (`install.rs`, `llama.rs`, S-13.41 in part). The
fake GitHub (`gateway-fakes/src/github*`) already serves release lists
with pages, drafts, digests (right, wrong or none), slow files, redirects
and rate-limit rules. Outside tests: `gateway-conformance/tests/llama.rs`
(413 lines) and `tests/llama/`.

**Adds:** the release list and "latest" (S-13.3, 13.4, 13.8); the hardware
look and backend choice (S-13.5, 13.6); every build name, CUDA/ROCm
versions and NVIDIA's libraries (S-13.7, 13.17); the large-download rule
(S-13.10); the remembered choice (S-13.19, 13.20); the command (S-1.6,
13.16); the job and the admin routes (S-13.9, 13.22 to 13.34, 13.42); the
release notes (S-13.28 to 13.30); the processor fallback (S-13.35 to 13.40,
S-1.16). Not in feature 9: `.tar.gz` (S-13.12, Linux/macOS: feature 40);
S-13.21's "kept when an apply writes" (feature 26); S-2.19/S-2.20 checks
in S-13.1/S-13.2 (they come with S-2.19/S-2.20 themselves).

## 2. The parts, in build order

Every part: tests first, named with the ID; each new route gets
`Access::ThisComputerKeyOrCookie` (feature 7), a description and an
example file, and `cargo xtask docs` refreshes `docs/openapi.json` (38a);
lines leave `not-yet-built.txt` only when fully built.

### 9a. The newest release and the right build (tonight, first)
- **IDs:** S-13.3, S-13.4, S-13.5, S-13.6, S-13.7, S-13.8 (lists), S-13.17;
  S-13.41's "latest release, automatic choice" piece.
- **Files:** `llama/github.rs` split: `llama/github/releases.rs` (list
  pages, `latest`, tag check); `llama/pick.rs` (S-13.7's table, versions,
  step-down, cudart file); `llama/choose.rs` (S-13.6). New in the
  **system** area, so feature 13 reuses it: `system/nvidia.rs` (S-12.3's
  program lookup, `RUNVIL_NVIDIA_SMI`, the compute_cap query and the CUDA
  version line) and `system/hardware.rs` (S-13.5: once per run, kept;
  Windows adapter names, Linux `/sys/class/drm/*/device/vendor`,
  `hipinfo`/`rocminfo` gfx targets; every tool via `run_with_limit`, 15 s).
  `install.rs`: a second file (cudart) downloaded, checked and unpacked
  into the same staging folder; record gets `runtime_asset`,
  `runtime_sha256`. `llama.rs`: the automatic install uses latest + auto
  (move it into `llama/automatic.rs` to keep `llama.rs` small).
- **Fakes:** new `gateway-fakes` program `fake-gpu-tool` (prints the text
  of a file beside it, chosen exit code and delay), copied as
  `nvidia-smi.exe` / `hipinfo.exe` into a test folder, reached through
  `RUNVIL_NVIDIA_SMI` and `PATH`. Fake GitHub configs with several
  releases (a newer draft, a `v1.0.0` without Windows builds, several
  `b<n>`), CUDA builds `win-cuda-12.4-x64` / `win-cuda-13.1-x64` with and
  without their cudart files.
- **Tests first (inside):** `s13_4_latest_is_newest_b_release_by_published_date`, `s13_4_drafts_other_tags_and_releases_without_builds_are_skipped`, `s13_4_the_prerelease_mark_is_ignored`, `s13_4_a_tag_with_other_characters_is_refused_before_asking`, `s13_5_nvidia_smi_gives_generations_and_cuda_version`, `s13_5_adapter_names_mean_intel_or_amd`, `s13_5_linux_vendor_ids`, `s13_5_amd_targets_are_the_gfx_words`, `s13_5_a_missing_tool_adds_nothing`, `s13_6_the_automatic_choice_for_each_hardware` (Arc 140V gives `vulkan`), `s13_6_unknown_backend_and_missing_card_texts`, `s13_7_system_part_for_each_computer_and_backend` (whole table, os and arch passed in), `s13_7_cuda_highest_version_not_above_driver_major`, `s13_7_rocm_highest_version`, `s13_7_automatic_steps_down_to_vulkan_then_cpu`, `s13_7_chosen_backend_without_build_text`, `s13_17_cuda_build_without_libraries_counts_as_not_published`.
  **Outside:** `s13_41_s13_4_automatic_install_takes_newest_build_release`, `s13_3_s13_8_release_list_is_read_page_by_page`, `s13_6_s13_41_automatic_install_records_auto` (fake serves the same zip as vulkan and cpu builds; either is accepted: question 11), `s13_17_s13_5_cuda_install_puts_nvidia_libraries_beside_program` (fake nvidia-smi says CUDA 12.6: expects the 12.4 build plus its cudart).
  Existing pinned-tag tests are changed to the list (`b12503` stays only
  as a test tag); `PINNED_TAG`/`BACKEND` go.
- **Libraries:** none. `windows-sys` gains the `Win32_Graphics_Gdi`
  feature for `EnumDisplayDevicesW` (same library, MIT/Apache-2.0).
- If time runs short: S-13.17's download half moves to 9b.

### 9b. The install command (tonight, second)
- **IDs:** S-1.6, S-13.16, S-13.10, S-13.19, S-13.20; S-13.15 "before
  every install" already holds.
- **Files:** `startup/cli.rs` (options only: `--install-llama-cpp`,
  `--backend`, `--llama-tag`, `--confirm-large`; split its tests out if it
  passes 500); new `llama/command.rs` (runs S-13.4 to S-13.15, prints
  S-13.16's lines, exit 0/1, never serves); `llama/size.rs` (S-13.10,
  shared with the routes later); `install.rs` (choice kept or replaced,
  `backend_choice_unavailable`).
- **Fakes:** fake GitHub assets listed over 1,000,000,000 bytes (only the
  listed `size`; never downloaded).
- **Tests first (outside, temp home):** `s1_6_s13_16_install_command_prints_its_steps_and_exits_0`, `s1_6_backend_and_tag_options_are_used`, `s1_6_missing_value_or_unknown_backend_prints_usage_non_zero`, `s13_10_large_build_refused_without_confirm_and_nothing_downloaded` (requests.jsonl shows no download), `s13_16_failure_prints_reason_exits_1_old_install_kept`, `s13_19_remembered_choice_kept_unavailable_one_marked`, `s13_19_unsupported_remembered_choice_refused`, `s13_20_old_record_without_choice_keeps_its_backend`. **Inside:** `s13_10_limit_counts_build_and_libraries`, `s13_10_message_text`, `s13_19_auto_and_unavailable_count_as_automatic`.
- **Libraries:** none.

### 9c. The llama.cpp job, install progress and the update check (tonight, third)
- **IDs:** S-13.26, S-13.22, S-13.23, S-13.24, S-13.9; the rest of S-13.41
  (job fields, 503 `model_provisioning`, loads failing with the install's
  reason); the rest of S-1.4 (request and load-route loads fail with the
  reason).
- **Files:** new subfolder `llama/manage.rs` + `llama/manage/` (`job.rs`:
  the S-13.26 job, one at a time; `cache.rs`: S-13.23's 24 h / 60 s
  latest; `hold.rs`: S-13.9; `update_check.rs` + `routes.rs`: `GET
  /admin/llama/update`). Named `manage`, because `llama/job.rs` is
  already the Windows job object. A new doc tag `Tag::Llama` (section 13).
  Loads: a small `llama/loads/provisioning.rs` hook, not in `loads.rs`
  (482 lines).
- **Fakes:** fake GitHub rules for 403 with `X-RateLimit-Remaining: 0`,
  429 with `Retry-After`, slow files (`bytes_per_second`) to catch the job
  mid-download.
- **Tests first:** inside `s13_24_update_available_rule` (b-numbers, same number with suffix, no number), `s13_24_age_days_and_stale`, `s13_9_hold_length_and_never_shortened`, `s13_9_rate_limit_is_recognised`, `s13_26_progress_steps`, `s13_23_kept_a_day_or_a_minute`. Outside `s13_26_job_idle_with_nulls_before_first_job`, `s13_24_s13_22_unsupported_for_path_env_and_config_file_sources`, `s13_24_reports_installed_latest_size_and_job`, `s13_9_rate_limit_hold_answers_without_asking_github`, `s13_41_loads_during_automatic_install_get_503_model_provisioning`, `s13_41_failed_automatic_install_fails_loads_with_reason`, `s1_4_load_route_without_program_fails_with_reason`; keyless 401 / other computer 403 (feature 7's pattern).
- **Libraries:** none.

### 9d. The install button's route and the build list
- **IDs:** S-13.42, S-13.31, S-13.1's "look again after install".
- **Files:** `llama/manage/install_route.rs`, `llama/manage/builds.rs`.
- **Tests first:** `s13_42_installs_when_source_is_path_or_none`, `s13_42_refusals_in_order` (400s, 409 unsupported / already installed / running / folder not empty, then `replace`), `s13_42_large_build_without_confirm_ends_job_with_limit_message`, `s13_42_nothing_is_unloaded`, `s13_31_one_option_per_backend_in_order`, `s13_31_backend_choice_applied_rules`, `s13_1_program_picked_again_after_install`.

### 9e. Updating and switching while running
- **IDs:** S-13.25, S-13.27, S-13.32, S-13.33, S-13.34.
- **Files:** `llama/manage/update.rs`, `switch.rs`; a load gate
  `llama/loads/gate.rs` (S-13.27's 503); unload-all through the existing
  loads code. Needs a count of requests in progress per local model
  (check what feature 8 left; add it in `loads/` if missing).
- **Fakes:** fake llama-server holding a reply (exists) to test `force`
  and `model_busy`.
- **Tests first:** `s13_25_refusals_in_order`, `s13_25_update_unloads_installs_and_says_reload`, `s13_25_failed_update_keeps_build_and_allows_loads`, `s13_27_loads_refused_503_during_update`, `s13_32_steps_and_reasons_in_order` (200 `started: false` cases), `s13_33_same_build_rewrites_record_only`, `s13_33_failure_before_stopping_models_says_no_model_stopped`, `s13_34_dropped_request_ends_the_job`.

### 9f. Release notes
- **IDs:** S-13.28, S-13.29, S-13.30.
- **Files:** `llama/manage/notes.rs` (+ `notes/summary.rs` for the
  Markdown-to-plain-text line). 6-second limit per read, 4 MiB cap.
- **Tests first:** `s13_29_summary_is_first_line_as_plain_text`, `s13_29_at_most_50_newest_first_with_total_and_truncated`, `s13_30_only_github_links_are_links_and_text_stays_json`, `s13_28_query_checks_and_defaults`, `s13_28_force_refresh_at_most_every_30_s`.

### 9g. The processor fallback
- **IDs:** S-13.35, S-13.36 (part, question 2), S-13.37, S-13.38, S-13.39,
  S-13.40, S-1.16, S-1.1's step-6 piece.
- **Files:** `llama/fallback.rs` + `llama/fallback/` (`when.rs` S-13.35,
  `copy.rs` S-13.38 hard links then copies, `limits.rs` S-13.36,
  `leftovers.rs` S-1.16). `server.rs` (487) and `models.rs` (466) only
  get one-line calls.
- **Fakes:** fake llama-server control `crash_code` as a full 32-bit
  Windows code (0xC0000005; today `crash_at_start` is a `u8`) and
  `crash_unless_device_none` (crashes on the card, starts with
  `--device none`); fake build zips holding `ggml-vulkan.dll`,
  `ggml-cpu.dll` stand-ins (empty files).
- **Tests first:** `s13_35_only_own_automatic_vulkan_with_automatic_placement` (each option and variable), `s13_37_hard_crash_replays_once_on_processor`, `s13_37_ordinary_error_exit_is_not_replayed`, `s13_38_copy_leaves_out_graphics_libraries_and_adds_owner_file`, `s13_38_no_cpu_library_no_replay`, `s13_39_kept_until_unloaded`, `s13_40_cpu_fallback_in_load_report`, `s1_16_leftover_copy_removed_only_when_owner_gone`.

## 3. The page (S-20.31): waiting for a sketch and your OK

The mock (promptforge_gateway_ui.html) has Settings sections System,
Gateway, Workshop, Dominions, Endpoints, Tools and About; only System is
drawn, and nothing in it is about llama.cpp. So **none** of these is in
the mock, and each needs a sketch (e.g. `sketches/llama-cpp.html`, a
"llama.cpp" area under Settings) before any page code:
installed release and build, update available, size and age; release
notes list; Update button (with the "cut off replies?" question for
`force`); build list and Switch; **Install llama.cpp** button with build
choice; the "replace this folder?" question (`replace`); the large-
download question (`confirm_large`); the job's message and progress
(asked every second) and "load your model again". The automatic install's
progress already shows through the existing progress summary. A notice
for `cpu_fallback` is not asked for by the spec on the page: nothing to
sketch. All of S-20.31 stays on `not-yet-built.txt`.

## 4. Questions (with what a conductor could do meanwhile)

1. **Building from source (S-13.18)** — HARD STOP (download rule). GitHub's
   source archives have no published SHA-256, but S-13.11 and CLAUDE.md
   say every download is checked against one. It also needs C++ tools
   this laptop lacks. *Recommendation:* do not build it; ask you and the
   spec side; keep its line.
2. **Fallback needs the Vulkan reading (S-13.36, S-13.37's stall case,
   `vulkan_no_device`)**, which is S-12.5 (feature 13). *Recommendation
   (easy to change):* build 9g with the hard-crash replay; until S-12.5
   exists the reading counts as "other" (not suspect), so normal time
   limits apply; S-13.36 stays "partly built". Or put 9g after feature 13.
3. **How Windows reports display adapters (S-13.5)** isn't named.
   *Recommendation:* `EnumDisplayDevicesW` through `windows-sys` (no new
   library, no PowerShell, nothing that signs in).
4. **How far down the release list to read (S-13.4)**: not said.
   *Recommendation:* pages of 100, stop after the first page with a
   qualifying release, at most 10 pages; the existing 30 s connect / 60 s
   read limits per call.
5. **Where the command's progress goes:** S-1.6 says "in the log",
   S-13.16 says "prints". *Recommendation:* standard output only; never
   `gateway.log`, which a running Gateway owns.
6. **`--backend auto`:** S-1.6's list leaves it out, S-13.16 allows it.
   *Recommendation:* accept it (S-13.16 is the more specific).
7. **Progress text before the release is known** (S-13.41 gives texts
   with a tag only). *Recommendation:* leave as built; ask the spec side;
   keep the "partly built" note.
8. **The command while a Gateway runs:** no lock in the spec.
   *Recommendation:* none (no extras); the safe swap already refuses when
   files are in use. On LATER.md.
9. **LATER.md "also check the pinned digest":** no pinned build once the
   newest is followed (D-110). *Recommendation:* mark it obsolete; your
   call, since it was yours.
10. **`loading_models` leaving out a model waiting for the install**
    (LATER.md): S-10.24 lists only `loading`/`downloading` models.
    *Recommendation:* keep as is (matches the spec).
11. **Outside tests can't choose the Windows adapter names**, so the
    automatic choice depends on the test machine. *Recommendation:* serve
    vulkan and cpu builds, accept either, test the exact rules inside;
    point `RUNVIL_NVIDIA_SMI` at a missing file and `PATH` at a temp folder
    so no real NVIDIA/AMD tool runs. No test-only variable (an extra).
12. **Code places, for your information:** S-13.5 and the nvidia-smi
    lookup go in the existing `system` area (new files, nothing moved) so
    feature 13 reuses them; the job lives in a new `llama/manage/`
    subfolder. No new top-level area.

No conflict with COMPATIBILITY.md found (C-11.3's `model_provisioning`,
C-12.3's `llama_backend` and C-3.6 agree with section 13). Spec notes kept
as written: the switch accepts no `metal` while update/install do; the
switch answers 200 `started: false` where the update answers 409 (K-45).

## 5. Test safety

- Every test uses a temp home/cache made per test and removed; the
  safeguard (R-41) makes a test fail if it touches the real `.runvil`,
  Hugging Face cache or the Workshop install.
- Quick tests never call the real GitHub: `RUNVIL_GITHUB_API_URL` points
  at the fake; inside tests have no network.
- Real-network runs (opt-in, never beside quick tests): only the
  Vulkan/cpu build (~40 MB), with 5 GB free checked first, into a temp
  folder deleted and checked gone; never a CUDA build (over 1 GB) or
  anything over 3 GB.
- NVIDIA and AMD: unit tests and fake tools only (QA.md Q-57, H and I).
- Hardware looks in tests run only stand-ins or nothing; the Windows
  adapter read is read-only and cannot cause a sign-in.

## 6. The 500-line limit

Near the limit now: `llama/loads.rs` 482, `llama/server.rs` 487,
`llama/models.rs` 466, conformance `tests/llama.rs` 413. Plan: new code in
new files inside the `llama` area (`automatic.rs`, `pick.rs`, `choose.rs`,
`command.rs`, `size.rs`, `github/releases.rs`, `manage/*`, `fallback/*`,
`loads/provisioning.rs`, `loads/gate.rs`); `install.rs` moves its tests to
`install-tests.rs`; new outside tests go in `tests/llama/latest.rs`,
`command.rs`, `job.rs`, `routes.rs`, `update.rs`, `notes.rs`,
`fallback.rs`. All splits are inside existing areas (no approval needed;
mention in each summary). Nothing moves between areas.

## Done: 9a

The Gateway's automatic llama.cpp install now takes the **newest official
release** instead of the fixed `b12503`: it reads GitHub's release list
(pages of 100, at most 10) and takes the newest `b<number>` release by
date that is not a draft and has build files. Before choosing, it looks
at this computer's graphics once per run: `nvidia-smi` (or
`RUNVIL_NVIDIA_SMI`) for NVIDIA cards and their CUDA version, the display
adapters Windows reports (Intel, AMD), and `hipinfo`/`rocminfo` for AMD
targets. It then picks the matching build: CUDA (the highest version the
driver allows, always with NVIDIA's libraries unpacked beside the
program), ROCm, Vulkan or processor-only, stepping down to Vulkan and then
processor-only when the release has no build for the first choice. On the
owner's laptop (Intel Arc) that is still the Vulkan build. The record now
also names NVIDIA's libraries file and its fingerprint for a CUDA install.
A tag with odd characters is refused before GitHub is asked. Tests never
run a real graphics tool: `RUNVIL_NVIDIA_SMI` points at a missing file, and
a new stand-in program (`fake-gpu-tool`) plays `nvidia-smi` where a test
needs one. Files: new `llama/github/releases.rs`, `llama/choose.rs`,
`llama/pick.rs`, `llama/automatic.rs` (moved out of `llama.rs`),
`system/nvidia.rs`, `system/hardware.rs`; `llama/install.rs`'s tests moved
to `install-tests.rs` (splits inside existing areas only). Still to come in
later parts: `--backend`/`--llama-tag` and the remembered choice (9b), the
update check's size (9c).

Fixes after the review (test first):
- `nvidia-smi` now gets 10 seconds (S-12.2); the adapter names,
  `hipinfo` and `rocminfo` keep 15 (decision 177). Tests:
  `s13_5_each_tool_has_its_time_limit`, and from outside
  `s13_5_an_nvidia_smi_that_runs_past_10_s_is_stopped` (the fake answers
  after 12 s; it is stopped and no CUDA build is installed).
- The hardware look is tested when a tool fails, runs too long or
  answers exit code 6 (S-13.5): `s13_5_a_failing_nvidia_smi_adds_nothing`,
  `s13_5_an_nvidia_smi_that_runs_too_long_adds_nothing`,
  `s13_5_s12_3_nvidia_smi_exit_code_6_is_an_empty_answer`, and from outside
  `s13_5_a_failing_nvidia_smi_or_exit_code_6_means_no_nvidia_card`. They
  found nothing else to fix.
- An automatic processor choice no longer falls to Vulkan: an automatic
  choice only steps down, and the log says which build was missing
  (decision 179). Tests: `s13_7_automatic_steps_down_to_vulkan_then_cpu`
  (cpu case added), `s13_7_a_step_down_says_why`.
- For a CUDA build, NVIDIA's libraries file is downloaded and checked right
  after the program's file, before any unpacking, so the progress never
  goes back from "unpacking" to a percentage (decision 178); and it is
  unpacked into the program's own folder (S-13.17). Test:
  `s13_17_cuda_libraries_come_before_unpacking_and_sit_beside_a_packed_program`
  (a build with the program in `build/bin`).

## Done: 9b

There is now an install command: `runvil-gateway --install-llama-cpp`.
It installs llama.cpp into the Gateway's own llama.cpp folder by the same
steps as the automatic install, prints each step on the screen (standard
output only, never into `gateway.log`), and exits: 0 when installed, 1
with the reason when not, leaving any earlier install as it was. It never
serves and takes no lock (decisions 169, 172, 181).
- `--backend auto|cpu|cuda|rocm|vulkan|metal` picks the build (`auto` is
  the automatic choice, decision 170); `--llama-tag b12503` picks the
  release (else the newest). A missing value or an unknown backend prints
  the reason and the usage text and exits 2; the three options need
  `--install-llama-cpp`.
- Without `--backend` it uses the choice the install record remembers; an
  older record without one counts as the build it names (S-13.19,
  S-13.20). When this computer or the release has no build for that
  choice, it says "the <b> backend chosen earlier isn't available here;
  installing the automatic choice", installs the automatic build, and the
  record keeps the choice marked unavailable so a later install tries it
  again. A remembered choice that is not a real backend is refused before
  GitHub is asked.
- A build (with NVIDIA's libraries) over 1 GB is refused before anything
  is downloaded unless `--confirm-large` is given (S-13.10). The automatic
  install is never checked.
- Asking for a CUDA build when `nvidia-smi` sees a card but gives no CUDA
  version now says exactly that (decision 179).
- The command reads the settings file for `[local] cache_dir` but never
  writes one.

Files: new `llama/command.rs`, `llama/remember.rs`, `llama/size.rs` (with
`remember-tests.rs`, `size-tests.rs`); `llama/install.rs` takes a request
(tag, backend, large allowed) and holds the shared runner, so
`llama/automatic.rs` is now a short call; `llama/choose.rs` (name check,
CUDA-version message); `startup/cli.rs` (the four options);
`startup/config_file.rs` (settings read without writing); `log.rs`
(plain lines on standard output); `main.rs`. Outside tests in
`gateway-conformance/tests/llama/command.rs`. All inside existing areas.
Still to come: the routes' `backend` and `confirm_large` (9d, 9e) and the
processor fallback's use of the remembered choice (9g).

Review fixes (9b):
- A refused or failed install command now cleans up the download and
  staging folders only once it has begun downloading, so a refusal (too
  large, an unknown remembered choice, GitHub out of reach) leaves another
  install's folders alone (decision 182). Tests:
  `s13_16_a_failure_before_downloading_leaves_the_working_folders_alone`
  (inside) and `s13_10_large_build_refused_without_confirm_and_nothing_downloaded`
  (a marker in each folder survives).
- On the command line the large-download refusal says "ask again with
  --confirm-large"; the message takes the confirmation's name, so the
  routes can still say S-13.10's `confirm_large` (decision 183). Tests:
  `s13_10_message_text`, and the outside test above.
- The settings file and the command, tested from outside (nothing needed
  fixing): `[local] cache_dir` installs into `<cache_dir>/llama.cpp`
  (`s1_6_s2_16_install_goes_into_the_cache_dir_setting`); `--config`
  naming a missing file exits 1 (`s1_6_config_naming_a_missing_file_exits_1`);
  no first-run `gateway.toml` is ever written
  (`s1_6_install_command_never_writes_a_first_run_settings_file`), and an
  existing one is left unchanged (added to
  `s1_6_s13_16_install_command_prints_its_steps_and_exits_0`). These live
  in the new `gateway-conformance/tests/llama/command_settings.rs`, split
  from `command.rs` to stay under 500 lines.
- `startup/cli.rs`: the usage line break is written as `\n` (no change in
  behavior).

## Done: 9c

The Gateway now runs its llama.cpp work as **the llama.cpp job** (S-13.26):
one at a time, with its state, what it does, the backend asked for, a
message, the releases before and after, whether models must be loaded
again, the error, the progress (0 to 0.9 while downloading, 0.9 unpacking,
0.95 trying, 0.98 putting in place, 1.0 done), the step, and when it
started and ended; `idle` with nulls before the first job. The automatic
first install is that job (operation `install`, backend `auto`) and ends
with `Installed llama.cpp <tag> (<backend>).` or `The automatic llama.cpp
install failed.` and the reason.
- **While the automatic install runs**, a load of a local model (the load
  route, or a restart for a request) and a chat naming a start-up model
  waiting for it are answered at once: 503 `model_provisioning`,
  `Retry-After: 5`, `llama.cpp is being installed; try again shortly`
  (S-13.41). A load that came during the start-up look still waits, then
  gets that answer once the install begins.
- **When it fails**, every later load fails with `llama.cpp could not be
  installed automatically (<reason>); install it from the Settings page or
  with runvil-gateway --install-llama-cpp`. With no program for any other
  reason, a load route call fails with that reason (S-1.4).
- **Where the program came from** is recorded (S-13.22): `config_file`,
  `env`, `own`, `path` or `none`, with the spec's reason when it is not the
  Gateway's own.
- **New route `GET /admin/llama/update`** (S-13.24; this computer only,
  with the key or the sign-in cookie): the installed release, build and
  date, the latest release, whether it is newer (by build number, never a
  downgrade), how many days old the install is, `stale` from 3 days, the
  download size of the newest build for the installed backend, any error,
  and the job. Only the Gateway's own install is looked up. The latest
  release is kept 24 hours (60 seconds after a failure); `force_refresh=true`
  asks again (S-13.23).
- **GitHub's rate limit** (S-13.9): a 403 or 429 that is a rate limit
  starts a hold (Retry-After, else the reset time, else 15 minutes; at most
  an hour; never shortened). During it the update check does not ask
  GitHub and says `GitHub is rate limiting the Gateway's requests; asking
  again in <s> s`.

Files: new `llama/manage.rs` with `llama/manage/` (`job.rs`, `cache.rs`,
`hold.rs`, `update_check.rs`, `routes.rs`, their tests and example), new
`llama/loads/provisioning.rs`; changes in `llama.rs`, `llama/automatic.rs`,
`llama/install.rs` (reports its steps to the job), `llama/loads.rs`,
`llama/github.rs` and `github/releases.rs` (the hold), `chat.rs`,
`http/gate.rs`, `http/registry/operation.rs` (new doc tag for section 13),
`startup.rs`, `startup/services.rs`. All inside existing areas.
`docs/openapi.json` and the page's generated types were refreshed by
`cargo xtask docs`; nothing on the page itself changed. Outside tests in
the new `gateway-conformance/tests/llama/job.rs`; the chat test for a
start-up model waiting for the install now expects `model_provisioning`
(it said `model_loading`), and two download tests expect the new failure
wording. Still to come: the job for the install route, update and switch
and their refusals while it runs (9d, 9e); the hold for the build list,
switch and release notes (9d to 9f).

Review fixes (each test written first and seen failing):
- The outside test of the 503 during the automatic install now waits (at
  most a while) for the job's `phase`, which is null until the install's
  first step (S-13.26 lets it follow the steps); it no longer fails by
  chance.
- The job's progress never goes backwards (decision 185): a second
  download after a checksum mismatch holds at the first one's highest
  until it passes it (`llama/fetch.rs`;
  `s13_12_progress_never_goes_backwards_when_downloading_again`).
- The update check stops after 30 seconds overall (decision 186) and then
  answers as when GitHub cannot be reached, kept as a failure; the limit is
  shorter in tests (`s13_24_the_update_check_stops_at_its_overall_limit`).
- Every rate-limit answer starts the hold (decision 187): the automatic
  install's lookups share the running Gateway's hold
  (`s13_9_a_rate_limit_to_an_install_lookup_starts_the_hold`).
  not-yet-built.txt's S-13.9 line now leaves only the routes still to come.
- Update checks that arrive together with nothing kept share one GitHub
  request (decision 189; `s13_23_checks_arriving_together_share_one_request`).
- The hardware look (decision 188) was already kept for the whole run
  (`hardware::once`); the update check's size reuses it. No change but a
  note in the code.
- Test folders: the two-minute head-limit test removes its folder when it
  ends (checked: none left after a full run). The 16 leftover `rgw-*`
  folders came from runs stopped from outside part way (their Gateways had
  only just started); they were deleted and checked gone.

## Done: 9d

Two new admin routes, for this computer only, with the key or the sign-in
cookie (feature 7's rules; cross-site requests blocked as for every route):
- **`GET /admin/llama/backend`, the build list** (S-13.31): one entry per
  build type, in the order `cpu`, `cuda`, `rocm`, `vulkan`, `metal`, saying
  whether the newest official release has that build for this computer,
  its file and download size (NVIDIA's libraries included), or why not.
  It also gives the installed build and release, the automatic choice for
  this computer, the remembered choice and whether it is the one
  installed, where the program came from, and the llama.cpp job. It uses
  the newest release kept for a day, never asks GitHub while GitHub is
  rate limiting, and gives up after the same 30 seconds as the update
  check, the hardware look included. Only the Gateway's own install is
  managed (otherwise `reason` says why), but the builds are also listed
  when the llama-server is on `PATH` or none was found, for the Install
  button's choice; the list is empty only for a llama-server named in the
  settings or by `RUNVIL_LLAMA_SERVER`, or when the release can't be read.
- **`POST /admin/llama/install`, the install button's route** (S-13.42):
  when the Gateway has no install of its own (its llama-server is on
  `PATH`, or none was found), it installs the newest release into its own
  llama.cpp folder in the background, as the llama.cpp job, with the build
  asked for (`auto` when left out). Refusals, in order: a wrong body (400),
  an unknown build (400), a llama-server named in the settings or by
  `RUNVIL_LLAMA_SERVER` (409), its own install already in use (409), a
  llama.cpp job running, the automatic install's included (409), and a
  folder holding files that are not its own install, unless `replace` is
  true (409). A build over 1 GB is refused unless `confirm_large` is true;
  the job then ends with that message. Nothing is unloaded: a model running
  from the `PATH` program keeps running, and the job says it needs loading
  again. When it succeeds the Gateway looks for the program again, so its
  own install is used from then on (S-13.1), and the kept newest release is
  dropped. A rate limit on its GitHub lookups starts the hold, which it does
  not wait for itself (S-13.9).

Files: new `llama/manage/builds.rs` and `llama/manage/install_route.rs`
(with their tests and examples); changes in `llama/manage.rs` (the
`[local] llama_server_path` setting kept for looking again, one shared
30-second lookup), `llama/manage/routes.rs`, `llama/manage/cache.rs`
(dropping the kept release), `llama/size.rs`, `startup/services.rs`,
`http-tests.rs`. Outside tests in the new
`gateway-conformance/tests/llama/routes.rs`. All inside existing areas.
`docs/openapi.json` and the page's generated types were refreshed by
`cargo xtask docs`; nothing on the page itself changed (the install button
waits for a sketch). Still to come: update and switch (9e), release notes
(9f), the processor fallback (9g).

Review fixes (each test written first; which failed before the fix):
- Decision 191: the install route now waits (up to 30 s) for start-up to
  repair, stop leftovers and look for the program, then refuses as usual;
  the automatic install takes the job before the look counts as ended, so
  the route sees "job running" instead of racing it. Past 30 s it answers
  409 `llama_update_running` ("still looking for llama.cpp"). Tests
  `install_route-wait-tests.rs` (all three failed first) and
  `llama-tests.rs` `s13_42_s13_41_the_start_up_look_ends_only_once_...`.
- The cross-site and cookie tests (`security.rs` `CHANGING`) now also send
  to `POST /admin/llama/install` (passed at once).
- Missing tests added: `builds-manage-tests.rs` (reasons per source, own
  install, the rate-limit hold, the 30 s limit: passed at once);
  `install_route-run-tests.rs` (a failed install with `replace` leaves the
  folder, sets `error` and drops the kept release: passed at once);
  conformance `s13_42_s13_11_a_failed_install_with_replace_...` (wrong
  checksum: passed at once).
- Decision 192: the build list shows the options for `path` and `none`
  (`s13_31_options_are_listed_...` failed first; the conformance test from
  `PATH` now expects five options).
- Decision 193: the hardware look runs inside the 30 s
  (`s13_31_the_hardware_look_is_inside_the_overall_limit` failed first).
- Decision 194: `reload_required` is true when a model was loaded when the
  install started or is when it ends (conformance
  `s13_42_reload_required_when_a_model_was_loaded_...` failed first).
- Decision 195: the install clears only its own progress text
  (`s13_42_the_install_clears_only_its_own_progress_text` failed first;
  new `Progress::clear_if`).
- not-yet-built.txt: S-13.1's line reworded.
New test files sit beside their code in `llama/manage/`; no new area.

## Done: 9f (first half)

Built behind the scenes, not yet reachable from outside: how the release
notes are turned into a list of changes (S-13.29) and the rule that only
links to `https://github.com/` stay links (S-13.30).
- Each llama.cpp release names its change on the first line of its notes.
  The list takes every release newer than the installed one, newest first,
  drafts left out, at most 50, with the full count and whether more were
  left off. Each change is that first line as plain text (Markdown links
  become their words, backticks and `**` go, spaces are tidied) with links
  to the release's own page and to any GitHub address written in the line.
  Anything else in the notes, a script included, stays plain text.
- Files: new `llama/manage/notes.rs` and `llama/manage/notes/summary.rs`,
  with their tests (all three tests failed first, then passed). Inside the
  existing llama area; no new library.
- Review fix: a very long first line full of `[` no longer takes minutes;
  the line is read in one pass (test failed first, then passed).
- Review fix: removing markup can no longer leave a `**` behind ("a*`*b"
  now gives "ab"; test failed first, then passed).
- Decision 197: only build releases (`b` and a number) count as changes;
  a `v1.0` or `latest` release is skipped (test failed first, then passed).
- Still to come: the route `GET /admin/llama/release-notes` (S-13.28):
  reading each release from GitHub (6 seconds per read, 4 MiB cap, kept a
  day, the 60-second and 30-second rules, the hold), the query checks, and
  its docs and outside tests. not-yet-built.txt marks S-13.29 and S-13.30
  as partly built for that reason.

## Done: 9e

Two new admin routes, for this computer only, with the key or the sign-in
cookie (feature 7's rules; cross-site requests blocked as for every route):
- **`POST /admin/llama/update`, updating while running** (S-13.25): installs
  the newest official release into the Gateway's own llama.cpp folder and
  uses it from then on. Refusals, in order: a wrong body or an unknown
  build (400), a llama-server that is not the Gateway's own (409), a
  llama.cpp job running (409 `llama.cpp is already being updated`), and a
  local model answering requests without `force` (409 `model_busy`, `<N>
  request(s) are being answered; ...`). Then it refuses new loads, unloads
  every local model (with `force`, cutting off replies), and answers; the
  install runs in the background with the build asked for (left out: the
  one chosen before, an old record counting as its own build) and
  `confirm_large`. The job ends `Updated llama.cpp from <a> to <b>
  (<build>). Reload your model to use it.` or `The update failed; the
  installed build was kept.`.
- **`POST /admin/llama/backend`, switching builds** (S-13.32, S-13.33):
  always answers 200 with `started`, `reason`, `message` and the job, by
  the spec's steps (a job running; a llama-server set in the settings or
  by `RUNVIL_LLAMA_SERVER`, or not the Gateway's own; the newest release
  looked up again; no such build here; already set to it). Once started,
  it first checks the installed release's build for the choice and the
  1 GB rule (skipped for the build already installed) with no model
  stopped; only then it refuses loads, unloads every local model (cutting
  off replies) and installs the build, or, for the build already
  installed, only rewrites the record's remembered choice. The job ends
  `llama.cpp is now running on <build>.` (plus ` Reload your model to use
  it.` when a model had been loaded), or says no model was stopped, or
  `Could not switch llama.cpp to <b>.`.
- **Loads during an update or switch** (S-13.27): every new load of a local
  model (the load route, a restart for a request) gets 503 `model_busy`,
  `Retry-After: 5`, `llama.cpp is being updated; try again shortly`; a
  start-up profile load does not begin. Loads are allowed again as soon as
  the job ends.
- **A dropped request** (S-13.34): if the caller goes away while an update
  unloads models, or before a switch has started, the job ends `error`
  with the spec's message and loads are allowed again.
- After either, the program is looked for again (S-13.1) and the kept
  newest release is dropped (S-13.23). Their GitHub lookups start the
  rate-limit hold; the switch's forced lookup uses a kept answer during a
  hold (S-13.9).
- The error envelope can now carry `param` (the switch's body refusals
  name `backend` or `confirm_large`).

Files: new `llama/manage/update.rs`, `switch.rs`, `switch_run.rs`,
`body.rs` (the install and update routes' shared body reading), with their
tests and examples; new `llama/loads/gate.rs` (the 503, unloading every
model; the unload route's loop moved here from `loads.rs`); changes in
`llama/manage.rs` (`look_again`, `conflict`), `manage/routes.rs` (the two
routes), `manage/job.rs` (refusing loads, the switch's messages, the
dropped-request guard), `manage/install_route.rs`, `llama/loads.rs`,
`loads/hold.rs`, `models/usage.rs` (requests in progress across models),
`http/error.rs` (`param`), `http-tests.rs`. Outside tests in the new
`gateway-conformance/tests/llama/update.rs` and `switch.rs`; `security.rs`
`CHANGING` now sends to both routes. All inside existing areas.
`docs/openapi.json` and the page's generated types were refreshed by
`cargo xtask docs`; nothing on the page itself changed (the Update and
Switch buttons wait for a sketch). Decisions proposed: see the 9e report
(not yet numbered). Still to come: release notes' route (9f), the
processor fallback (9g).

Review fixes (9e; each test written first):
- A switch refused with `llama_backend_selected` now ends the job
  `success`, progress 1, with both `message` and `error` holding
  `llama.cpp is already set to <b>.`, as S-13.32 says; a switch that ran
  still ends with `error` null. `job-tests.rs`
  `s13_32_the_message_and_from_tag_...` failed first; the outside switch
  tests now check `error` too.
- A slow hardware look during a switch no longer replaces a good kept
  newest release with a failure: the hardware is looked at first, and a
  failure is kept only when the lookup itself ran late (as the build list
  does). `s13_32_s13_23_a_slow_hardware_look_keeps_the_kept_release`
  failed first.
- Missing outside tests added (all passed at once, nothing else to fix):
  `s13_32_the_latest_release_unavailable_ends_the_job`,
  `s13_32_a_llama_server_path_setting_is_not_switched`,
  `s13_32_a_llama_cpp_the_gateway_did_not_install_is_not_managed`,
  `s13_27_loads_refused_503_during_a_switch`.

## Done: 9f (route)

New admin route **`GET /admin/llama/release-notes`** (S-13.28), for this
computer only, with the key or the sign-in cookie (feature 7's rules;
cross-site requests blocked as for every route). It shows what the newest
llama.cpp release changes over the Gateway's own install, before updating:
- Only the Gateway's own install with an install record is looked at;
  otherwise the answer is the defaults (nothing listed). The newest release
  is the one the update check keeps for a day (`force_refresh` does not
  refresh it), or the query's `latest_tag` when the query also gives the
  installed release as `installed_tag`. If the newest can't be read, only
  the installed release is given; when the install is up to date, only the
  two releases are given.
- Otherwise it lists the changes (S-13.29): GitHub's release list is read
  newest first, from the newest release down to the installed one (decision
  199), and each build release in between gives one change, at most 50, with
  the full count. `release_url` is the newest release's page on GitHub.
  When the releases can't be read, `error` is `release_notes_unavailable`.
- Each read of GitHub has 6 seconds; an answer over 4 MiB, not a list of
  releases, or not a success counts as no release. A read is kept a day;
  after a failure GitHub isn't asked again for a minute (the day-old copy is
  used meanwhile); `force_refresh` reads again at most every 30 seconds, and
  never while GitHub is rate limiting (S-13.9). The whole read stops after
  the same 30 seconds as the update check.
- The query: `force_refresh` takes exactly the spec's words (`true`/`false`,
  `1`/`0`, `yes`/`no`, `on`/`off`, `t`/`f`, `y`/`n`, any letter case), else
  400 `force_refresh: must be true or false`; a tag over 200 characters gets
  400 `<name>: must be at most 200 characters`. Both name the field.
- The answer is JSON only, so a script in a release note stays text, and
  only links to `https://github.com/` are links (S-13.30). Decision 198:
  a bare GitHub address no longer takes in the `**`, quotes, `<>`, brackets
  or punctuation around it, and invisible characters (right-to-left
  overrides, zero-width spaces and the like) are removed from the summary
  and the links. A length limit for a summary is not built (the spec has
  none; proposed to the owner).

Files: new `llama/manage/notes/answer.rs`, `kept.rs`, `query.rs`, `read.rs`
with their tests and the example `get_llama_release_notes.json`; changes in
`llama/manage/notes.rs`, `notes/summary.rs`, `llama/manage.rs` (the kept
reads), `manage/routes.rs` (the route), `manage/hold.rs` (doc only),
`http-tests.rs`. Outside tests in the new
`gateway-conformance/tests/llama/notes.rs`. All inside existing areas.
`docs/openapi.json` and the page's generated types were refreshed by
`cargo xtask docs`; nothing on the page itself changed (the release notes
wait for the llama.cpp sketch). not-yet-built.txt: S-13.9, S-13.28, S-13.29
and S-13.30 are gone (fully built). Still to come: the processor fallback
(9g).

Review fixes (9f route; each test written first and seen failing unless
said):
- Real bug: llama.cpp's releases are about 73 KB each in GitHub's list
  (with their many build files), so a page of 100 is over 7 MB and always
  passed the 4 MiB cap: every real answer was `release_notes_unavailable`.
  The release notes now read pages of 25 (about 1.8 MB), at most 10 pages
  (250 releases); the cap and 6 s per read stay. Tests
  `s13_28_large_releases_are_read_in_pages_under_4_mib` (inside, and from
  outside with fake releases holding 150 build files each).
- When the installed release isn't reached (pages ran out, a page failed,
  or the 30 seconds ran out), the answer is not `matched` and says
  `release_notes_unavailable`, but still lists the newest changes read,
  `total_changes` counting those read and `truncated` true; it is kept like
  a failure (proposed decision). Tests
  `s13_28_s13_29_an_installed_release_not_reached_...` (read and answer),
  `s13_28_s13_29_a_partial_read_is_kept_as_a_failure_with_what_was_read`.
- The whole request now ends by one 30-second deadline, the wait for
  another read included; past it the answer is as when GitHub can't be
  reached (`s13_28_waiting_for_another_read_stops_at_the_overall_limit`).
- Markdown link addresses are cleaned like bare ones: no quotes,
  apostrophes, backticks or angle brackets, and a title after the address
  is left out (`s13_30_markdown_link_addresses_are_cleaned_like_bare_ones`).
- More invisible characters are removed: the Hangul fillers, the braille
  blank, the combining grapheme joiner and the variation selectors
  (`s13_29_s13_30_more_invisible_characters_are_removed`).
- A GitHub address with a backslash is no longer a link;
  `javascript:`, `HTTPS://` and `https://github.com@...` stay text
  (`s13_30_other_schemes_letter_case_user_info_and_backslashes_stay_text`).
- An answer that can't be written as JSON is a 500 `internal_error`, not an
  empty 200 (`s13_28_an_answer_that_cannot_be_written_is_a_500_error`).
- Added (passed at once): `s13_28_s3_4_s3_2_the_release_notes_need_this_computer_and_the_key`
  (inside: 403 from another computer, 401 without the key) and from outside
  `s13_28_s3_2_without_the_key_is_refused` (feature 7's pattern: another
  computer is tested only inside).
- Checked, no change: the install's, update check's and build list's
  release lookup (`github/releases.rs`, pages of 100) has no size cap, so
  real 7 MB pages are read whole (a few MB of memory, inside its existing
  time limits).
Files: `notes/read.rs`, `kept.rs`, `answer.rs`, `summary.rs`, `notes.rs`
(`complete`), `manage/routes.rs` (+ new `routes-tests.rs`),
`github/releases.rs` (a list request with its own page size),
`llama/scratch.rs` (a test-only fake release list), `http-keyless-tests.rs`,
conformance `tests/llama/notes.rs`.

## Done: 9g

The Gateway now has the **processor fallback** (S-13.35 to S-13.40) and
removes leftover processor-only copies at start-up (S-1.16).
- **When:** only for the Gateway's own llama.cpp install (`own`), a Vulkan
  build (by the file names beside the program, S-12.1) whose record counts
  as automatic (`auto`, marked unavailable, or an old record without a
  choice), with automatic placement. The rule also knows every placement
  option and variable of S-13.35; only the Gateway's own environment exists
  to check today (the model's own settings come with sections 11 and 12).
  A program from the settings, `RUNVIL_LLAMA_SERVER` or `PATH` never falls
  back.
- **The replay:** when such a start on the card crashes hard (on Windows an
  exit code of 0xC0000000 or above, or 3; elsewhere SIGILL, SIGABRT, SIGBUS,
  SIGFPE or SIGSEGV), and was not cancelled, the warning of S-13.37 is
  logged and the start is replayed once on the processor: from a new folder
  `<home>/.runvil/runtime/llama-cpu-<16 hex digits>` holding the owner file
  (the Gateway's process id, written first) and hard links (copies where
  linking fails) of the program and every library beside it except the
  graphics ones, with `--fit on` left out and `--gpu-layers 0 --fit off
  --device none` added. Without a processor library (`ggml-cpu*`) there is
  no replay and the folder goes. A failed replay ends the load with its
  error; there is never a second round. An ordinary error exit is not
  replayed.
- **Kept until unloaded:** a reload by the load route and a restart after
  the model server died start on the processor straight away (from a new
  copy); unloading, making room, a cancelled or failed load forget it. If
  the copy cannot be made again, the load fails with S-13.39's message.
- **Reported:** the load route's answer has `cpu_fallback`
  (`vulkan_startup_crash`, or null). `docs/openapi.json` and the page's
  generated types were refreshed by `cargo xtask docs`; nothing on the page
  changed.
- **Removed:** a copy's folder goes when its model server stops (retried
  for 3 seconds, the owner file last) or its replay fails. At start-up,
  after leftover model servers are stopped, each `llama-cpu-<16 hex>`
  folder whose owner file names a process that is no longer running is
  removed (retried for 3 seconds when a model server was just stopped); a
  folder without an owner file, or with anything else in it, is left
  alone, and nothing else in the runtime folder is touched.
- **Not yet (decision 166):** S-12.5's Vulkan reading is feature 13, so
  every reading counts as "other": a start on the card has S-13.36's limits
  for that case (the stall window, and a total of three times it or 180 s
  per GiB of the model, never above `load_max_seconds`); a stall is never
  replayed and `vulkan_startup_stall` / `vulkan_no_device` never happen.

Files: new `llama/fallback.rs` with `llama/fallback/` (`when.rs`,
`copy.rs`, `limits.rs`, `leftovers.rs`) and their tests; `llama/server.rs`
(the copy, the exit status, the replay's options) with its `/props`
reading split into the new `llama/server/props.rs` to stay under 500 lines;
`llama/load.rs` (the start goes through the fallback), `llama/models.rs`
and `models/usage.rs` (the kept reason), `llama/loads.rs` and
`loads/routes.rs` (`cpu_fallback`), `llama/manage.rs` (the program's
source shared), `llama/identity.rs` (whether a process runs), `llama.rs`
(start-up step 6), `startup/services.rs`, `system.rs` (`cards` visible to
the llama area). The fake llama-server can exit with a full 32-bit code
(`crash_code`), crash unless given `--device none`
(`crash_unless_device_none`), reads `--device`, finds its state folder
through `FAKE_LLAMA_SERVER_STATE_DIR` when no pointer file is beside it (a
processor-only copy), and can be zipped with empty library stand-ins.
Outside tests in the new `gateway-conformance/tests/llama/fallback.rs`; two
load-answer tests now expect `"cpu_fallback": null`. All inside existing
areas. not-yet-built.txt: S-1.16, S-13.19 and S-13.20 are gone; S-1.1 and
S-13.35 to S-13.40 say what is still missing.

Review fixes (9g; each test written first; which failed before the fix):
- A start on the card that may fall back and is ended by its time limits
  now says S-13.37's own words ("llama-server did not finish starting on
  the auto-selected Vulkan build (no loading progress | startup time limit
  reached). If this keeps happening, switch llama.cpp to the
  processor-only build ..."), not S-1.11's. Tests
  `s13_37_a_card_start_ended_by_its_limits_says_so` (inside) and, from
  outside, `s13_37_s13_36_a_card_start_ended_by_its_limits_says_so` (a
  fake that hangs quietly, and one that keeps printing); the outside one
  failed first.
- Removing a copy never goes through a link: before each try the folder is
  checked without following links, and a folder that is a link, junction
  or other reparse point loses only the link; links inside it lose only
  themselves. `s13_38_s1_16_a_folder_that_is_a_junction_loses_only_the_link`
  failed first (the files the junction pointed to were deleted);
  `s1_16_a_junction_named_as_a_copy_never_loses_what_it_points_to` passed
  at once (start-up already skipped links). Only the first 64 bytes of an
  owner file are read (`s1_16_only_the_start_of_the_owner_file_is_read`).
- A reload that keeps the fallback and then fails before starting (the
  model not found again) now forgets it, as any failed load does; the
  reload's unload and keeping the reason are one step under the models'
  lock. Test `s13_39_s13_40_a_processor_fallback_is_kept_until_unloaded_or_a_load_ends_otherwise`
  (inside). The "not found again" case itself has no test (it needs the
  model to disappear between two looks).
- Added tests (passed at once): `s13_39_a_failed_load_forgets_it` (a reload
  whose model file has gone; the next load tries the card again),
  `s13_37_s10_9_a_cancelled_card_start_is_not_replayed`, and the old copy is
  gone after a reload (in `s13_39_s13_40_kept_until_unloaded`). New outside
  file `tests/llama/fallback_more.rs`, split from `fallback.rs` to stay
  under 500 lines.
- not-yet-built.txt: S-1.16 is back as "partly built: Linux and macOS
  (nothing removed there yet)", like S-1.14 and S-1.15.
