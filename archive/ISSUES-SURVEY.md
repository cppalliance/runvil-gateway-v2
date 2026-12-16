# Old bugs checked against the new Gateway

Written 2026-11-21 for the owner. Checked again on 2026-11-22: see
"Second check, 2026-11-22" at the end (8 new issues; 6 bugs from (b)
below can now be tested, marked "now (a)").

**What was read.** The GitHub issues, open and closed, of the public
cppalliance repos runvil, runvil-docs, runvil-gateway, runvil-harness, the
runvil-plugin repos (bashkit, std, web) and runvil-workshop: 115 issues in
all (pull requests left out). Only what each bug was (its title,
description and the comments describing the problem) was used. No fixes,
pull requests, commits or code were opened or used, and no link was
followed.

**Skipped: 5** issues, because they lean on Unsloth Studio (none was about
the proof of concept): runvil-gateway#18, #32, #33, #34 and
runvil-workshop#20. Nothing from them is used below.

**Kept: 21** issues about what the Gateway does, as seen by Workshop, the
Harness, a browser or another program: 7 in (a), 14 in (b). The other 89
are in (c).

- (a) the new Gateway already has the feature: worth a test that the old
  bug cannot happen. The IDs are the spec (S-) and contract (C-) items it
  touches.
- (b) the feature is not built yet: the feature number and name are from
  ROADMAP-MENU.md.
- (c) not about the Gateway's behavior, or out of scope for now.

## (a) Features the new Gateway already has (7)

- `runvil-gateway#10` — A settings file with an empty key was refused with
  a message naming a setting that does not exist. The new Gateway names
  `server.api_key`; a test should pin the wording. **S-2.5, S-2.15**
- `runvil-gateway#22` — The Discover search box lost letters when typing at
  a normal speed, because the list refreshed under the typing. **S-20.15**
- `runvil-workshop#6` — With a Gateway left running from an earlier
  session, a new launch never came up and Workshop kept retrying; the
  running Gateway's `gateway.json` was not accepted. **C-1.4, C-3.3, C-3.5**
- `runvil-workshop#11` — One model in the list with an unfamiliar
  "thinking" value made Workshop throw away the whole model list. The
  Gateway side: only ever send `never`, `always` or `switchable`.
  **C-5.1, C-5.2**
- `runvil-workshop#17` — A model downloaded through the Gateway and
  running did not appear in Workshop's model menu. The Gateway side: once a
  load finishes, the model list and the progress stream must show it at
  once, without a restart. (Adding it to a profile is feature 5 and 26.)
  **S-20.11, S-10.4, C-7.4**
- `runvil#64` — A model server's refusal came back only as "returned 400",
  without its own explanation, and nothing was logged, so a bad request
  took a long hunt to find. The new Gateway passes the model server's
  status and message on. (Rewriting older tool calls for online providers
  is feature 15 and 29.) **S-4.18, C-4.4**
- `runvil#70` — Thinking models were cut off after a fixed 2 minutes even
  while still working, and thinking could not be switched off on models
  that allow it. The new Gateway's local chats use a long first-reply limit
  and a pause limit instead, and switch thinking the way each template
  expects. (Online providers are feature 29.) **S-8.5, S-8.6, S-6.13 to
  S-6.15, C-4.5**

### Tests (2026-11-21)

Outside tests that would catch each bug, run against the current Gateway.
Nothing in the Gateway was changed.

- `runvil-gateway#10` (empty key) → already caught by
  `c12_5_s1_1_a_broken_settings_file_is_logged_and_nothing_is_published`
  and `c3_2_c12_5_a_detached_launch_that_fails_says_why_in_the_log`, which
  check the exact words `server.api_key must not be empty` → **PASSES**;
  nothing added. NOT TESTED: a `${VAR}` key that turns out empty (`${...}`,
  S-2.3, is not built), and a file with no key at all (S-2.15: a key is
  then made and saved, not built yet).
- `runvil-gateway#22` (Discover box losing letters) →
  `s20_15_typing_quickly_while_results_arrive_keeps_every_letter_in_a_browser`
  and `..._in_workshops_panel` (`web/tests/discover-typing.spec.ts`) → **PASSES** in Chrome (browser
  run 13, 2026-11-21; run 12 failed only on the test's own long made-up
  name, which the page shortens on purpose, since fixed).
- `runvil-workshop#6` (running Gateway not accepted) →
  `c1_4_c3_5_a_gateway_left_running_from_an_earlier_session_is_attached_to_and_kept`
  → **PASSES** (started by Workshop or directly).
- `runvil-workshop#11` (unfamiliar "thinking" value) →
  `c5_1_c5_2_s6_21_every_entry_says_never_always_or_switchable_whatever_the_template`
  and `s6_21_c5_1_a_thinking_setting_other_than_the_three_stops_start_up_naming_it`
  → **PASSES**.
- `runvil-workshop#17` (downloaded model missing from the list) →
  `s10_4_c7_4_s10_23_s9_1_a_downloaded_model_once_loaded_is_listed_and_shown_at_once`
  → **PASSES**. The page's refresh after a load is already in the
  `s20_11_...` browser tests. NOT TESTED: a chat that waits for a load
  already running (that part of S-10.4 is not built).
- `runvil#64` (model server's message lost) → already caught for streamed
  chats by
  `c4_3_c4_4_s4_18_c11_2_the_model_servers_own_errors_keep_their_status_and_message`;
  added
  `s4_18_c4_4_a_plain_chat_gets_the_model_servers_own_status_and_message_whatever_its_body`
  (plain chats, a 403, a body without a message, a long message) →
  **PASSES**. NOT TESTED: the other model routes (not built); a log line
  (the spec does not ask for one).
- `runvil#70` (thinking cut off; thinking not switchable off) →
  `s8_5_s8_6_c4_5_a_long_steady_thinking_phase_is_never_cut` and
  `s6_15_s6_14_c4_1_thinking_is_switched_off_the_way_each_switchable_template_expects`,
  beside the existing time-limit tests in `tests/models/limits.rs` →
  **PASSES**. NOT TESTED from outside: the default 20-minute and 2-minute
  limits themselves (an inside test checks them; waiting minutes is too
  slow); online providers (not built).

## (b) Features not built yet (14)

- `runvil-gateway#2` — Starting without a home folder failed even for
  `--help` and the diagnostics report, which do not need one. Feature 6
  (Tray, Launch at Login, installer and command line). **Now (a), second
  check.**
- `runvil-gateway#20` — Opening the address the Gateway prints shows only
  "not found". The spec keeps this for the first release (S-20.44 is on
  its "later" list). Feature 42 (The spec's own "later" items).
- `runvil-gateway#21` — Speech on Windows only worked with an NVIDIA card,
  because one fixed speech build was used whatever the hardware. Feature 32
  (Dictation).
- `runvil-gateway#24` — After "Apply" the page showed the new settings
  while the Gateway still ran the old ones until a manual restart.
  Feature 26 (Settings: staging, applying and saved keys).
- `runvil-gateway#25` — "Test Connection" said a made-up Hugging Face token
  was valid. Feature 25 (Hugging Face token, gated and private models).
- `runvil-gateway#26` — Any program on the computer could read every saved
  provider key in plain text without the Gateway's key. Feature 26 (and 7,
  Who may connect). **Now (a), second check** (`/admin/env` itself still
  feature 26).
- `runvil-gateway#27` — The Profiles screen showed its heading twice and
  left a wide empty gap. Feature 35 (Settings, Secrets and Profiles screens).
- `runvil-gateway#28` — The status line said "0 models" while the active
  profile had two. Feature 35.
- `runvil-gateway#29` — Removing one speech model from a profile failed
  with a raw error, and the page gave no hint which one could go first.
  Feature 35 (and 32).
- `runvil-gateway#30` — "Set Active" on a new, unapplied profile chose "No
  profile" instead, which then stuck after a restart. Feature 35 (and 5,
  Profiles and switching them). **Now (a), second check** (the page's
  button still feature 35).
- `runvil-harness#12` — A local model never got several tool calls in one
  reply, because the Gateway never asked llama.cpp for that. Feature 17
  (Tool-call repair; S-7.21). Note: the spec says the Gateway does not
  send this setting to the model server, so this may need your answer.
  **Now (a), second check** (settled by D-116).
- `runvil-workshop#16` — Dictation stopped working while a model was
  downloading. Feature 32 (and 23, Downloads: the rest).
- `runvil#72` — A settings file from an older version stopped the Gateway
  at start, and the reason was only in the log. Feature 4 (The contract's
  file places and old settings files; C-12.3). **Now (a), second check.**
- `runvil#171` — On a fresh install a small model was started with a
  4,096-token context although it supports 32K, so Workshop refused it
  after download; Discover had shown it as a fit. Feature 13 (Graphics
  cards, memory and fitting) and 36 (Local and Discover extras). **Now
  (a), second check** (the context part).

## (c) Not relevant (89)

### Docs only
- `runvil-docs#4` — README and guide wording for macOS installs. Docs only.
- `runvil-docs#6` — Guide names the wrong error kind for a too-long prompt.
  Docs and Harness only.
- `runvil-docs#7` — Guide describes the wrong moment a missing Pack is
  refused. Docs and Harness only.
- `runvil-gateway#5` — README said there were no releases. Docs only.

### Feature requests
- `runvil-gateway#14` — Look into a faster Apple speech engine. Feature
  request, macOS.
- `runvil-gateway#15` — A catalog of paid online models with a key screen
  per provider. Feature request.
- `runvil-gateway#16` — An updatable file listing providers and models.
  Feature request.
- `runvil-gateway#17` — Vendor logos on the Settings page. Feature request.
- `runvil-gateway#31` — Apply a new style guide and a left side menu.
  Feature request.
- `runvil#20` — A text-to-speech route. Feature request (the spec keeps it
  for later, C-15.3).
- `runvil#26` — Installer writes an `.env` file with empty key slots.
  Feature request.
- `runvil#86` — One installer for all parts on every system. Feature
  request.
- `runvil#173` — A running list of Gateway ideas (updates, context size,
  token counts). Feature request.
- `runvil#196` — A command-line way to step through prompts. Feature
  request; its comments mention a key needing a restart (see
  runvil-gateway#24).

### Linux or macOS only
- `runvil-gateway#19` — Speech downloads about 640 MB on first start on
  macOS and Linux without asking. macOS/Linux installs.
- `runvil-gateway#23` — The secrets file was readable by other users on
  Linux. Linux only (feature 40 later).
- `runvil#53` — The macOS app was reported as damaged (not signed). macOS
  only.
- `runvil#55` — Tracking list for the macOS install. macOS only.
- `runvil#59` — Build warnings in the tray code on macOS. macOS, code only.

### Releases, build and code layout (not behavior)
- `runvil#56` — Workshop release and download links out of date. Release
  housekeeping.
- `runvil#114` — Whether to upgrade older settings files; the old team
  chose not to. A decision, and a duplicate of runvil#72.
- `runvil#152` — Switch the command-line parser library. Code only.
- `runvil#174` — Toolchain setting broke builds for some developers. Build
  only.
- `runvil-workshop#18` — Tidy the old Gateway's error code. Code only.
- `runvil-workshop#19` — Make one old Gateway function testable. Code only.

### Workshop only
- `runvil-workshop#1` — Shortcuts wrong on non-QWERTY keyboards.
- `runvil-workshop#4` — Save and replay agent windows.
- `runvil-workshop#5` — No way for the page to save account settings.
- `runvil-workshop#7` — A session failed when an older connection was
  pushed (closed).
- `runvil-workshop#8` — A session looked closed while it went on (closed).
- `runvil-workshop#9` — An error lost its cause in the message.
- `runvil-workshop#10` — A session ignored its first model list (closed).
- `runvil-workshop#12` — Clean up a test shortcut.
- `runvil-workshop#13` — Agent window kept a model after its context was
  lowered.
- `runvil-workshop#14` — Closing the agent tab left no way back.
- `runvil-workshop#15` — Workshop's update check always failed.
- `runvil-workshop#26` — Workshop sent a round to the menu's model, not
  the one the prompt named.
- `runvil-workshop#27` — Workshop's chat prompt describes model switching
  wrongly.

### Harness, Engine and plugins only
- `runvil#30` — Make the store ordinary tool calls (done).
- `runvil#31` — Tool packs and a Task tool (done).
- `runvil#38` — A tool that writes crate READMEs (done).
- `runvil#48` — A Runvil command-line runner (done).
- `runvil#65` — A tool-less model call sent no reply event (closed).
- `runvil#69` — Prompts could no longer set temperature (closed).
- `runvil#111` — MCP support in prompts (done).
- `runvil#146` — JSON in Lua (done).
- `runvil#164` — MCP calls from scripts lacked their wrapper (done).
- `runvil#182` — Standard schema for prompt arguments (done).
- `runvil-harness#2` — Pack start-up scripts cannot pause.
- `runvil-harness#3` — Several tool calls at once in the Harness.
- `runvil-harness#4` — Prompts offered as MCP tools.
- `runvil-harness#5` — MCP results with several parts.
- `runvil-harness#8` — A URL library for Lua.
- `runvil-harness#9` — Outside crates cannot build file-system entries
  (closed).
- `runvil-harness#10` — A folder accepted as a run's input file.
- `runvil-harness#11` — Default model should meet the prompt's needs.
- `runvil-harness#20` — Avoid a needless copy (closed).
- `runvil-harness#22` — Remove randomness from Lua.
- `runvil-harness#29` — A model named directly gets a fixed small window.
- `runvil-harness#30` — One model call skips the size check.
- `runvil-harness#31` — The client misses a "too long" phrase late in an
  error.
- `runvil-harness#32` — The client always needs a key.
- `runvil-harness#33` — A code comment wrong about refused Packs.
- `runvil-harness#34` — A crash reads the same as a stop.
- `runvil-harness#35` — The client waits forever for a silent model list.
- `runvil-harness#36` to `#38` — Three code comments that say the wrong
  thing (run id, cancel handles, unread text). Counted as 3.
- `runvil-harness#39` — A refused prompt is not logged.
- `runvil-harness#40` — An empty model name starts a run with no model.
- `runvil-harness#41` — Unread messages left out of a report.
- `runvil-harness#42` — A heading on two lines loses its line break.
- `runvil-harness#43` — A saved reference fails after a tool call.
- `runvil-harness#44` — A store call fails after a cancelled task.
- `runvil-harness#45` — Plan mode judges a folder by its name.
- `runvil-harness#46` — A test can pass with the wrong number of rounds.
- `runvil-harness#47` — One tool setting has no effect.
- `runvil-harness#48` — The client cuts an error in mid-character.
- `runvil-harness#49` — A prompt can reach a timer by its id.
- `runvil-harness#50` — Prompts can replace basic Lua functions.
- `runvil-harness#51` — A tool that changes files can run beside others.
- `runvil-harness#52`, `#53` — Two code comments that say the wrong thing.
  Counted as 2.
- `runvil-harness#54` — A refusal message nothing can reach.
- `runvil-harness#55` — Inconsistent handling of broken text.
- `runvil-plugin-bashkit#1` — A sleeping script holds up its run.
- `runvil-plugin-std#3` — Delete can remove a folder made meanwhile.
- `runvil-plugin-std#4` — A text replace can lose another task's change.
- `runvil-plugin-web#1` — Page fetch returns a small piece of some pages.

## Points for you

- `runvil-harness#12`: the spec leaves the "several tool calls at once"
  setting out of what reaches the model server. **The owner's answer
  (2026-11-21):** taken to the spec side; the Gateway stays as it is, and
  ROADMAP-MENU.md lists it as an open spec question (feature 17).
- `runvil-gateway#20`: the spec keeps "not found" at the bare address for
  the first release; a page there is on its "later" list.
- `runvil#114` and `runvil#72`: the old team chose to break on old settings
  files; our contract (C-12.3) asks old files to keep working. **The
  owner's answer (2026-11-21):** agreed, old settings files keep working,
  as C-12.3 says (feature 4).

## Second check, 2026-11-22

**What was read.** The same repos again, plus three that have only pull
requests and no issues (runvil-classroom, runvil-cloud-providers,
runvil-plugin-api): 123 issues in all, open and closed (pull requests left
out). Read without signing in. Same rules as the first survey: only what
each bug was; no pull request, commit, code or fix was opened, and no link
was followed.

**New since the first survey: 8**, all in (c) below: runvil-harness#63 to
#69 (the Harness's script engine) and runvil-workshop#35 (Workshop's build
tool). No Gateway issue was filed, changed or closed since 2026-11-21.

**Skipped: 5**, the same Unsloth Studio issues as before.

**Kept: 21**, the same as before: now 13 in (a), 8 in (b). The other 97
(89 + the 8 new) are in (c).

### (a) Testable now against the built Gateway (13)

The 7 from the first survey keep their tests (above). Six more can now be
tested from outside, because features 4, 5, 6, 7 and the D-116 change were
built since:

- `runvil-gateway#2` — With no home folder, even `--help` and the
  diagnostics report failed. **S-1.27, C-3.6.** Already caught by
  `s1_27_c3_6_help_version_and_diagnostics_work_without_a_home_folder`
  (the Gateway started with `USERPROFILE` and `HOME` left out). Nothing to
  add.
- `runvil-gateway#26` — Any program could read every saved provider key
  without the Gateway's key. **S-3.6, S-3.2.** Already caught by
  `s3_6_s3_2_no_route_shows_a_secret_without_the_key` (every documented
  route asked without a key). `GET /admin/env` itself is not built yet
  (feature 26); it joins that test when it is.
- `runvil-gateway#30` — "Set Active" on a profile not yet in effect chose
  "No profile", which stuck after a restart. **C-7.3, C-12.2.** Already
  caught by
  `c7_3_c12_2_a_profile_added_after_the_start_is_refused_and_the_selection_kept`
  and
  `c7_3_c12_2_an_undefined_or_malformed_name_changes_nothing_across_a_restart`.
  The page's button waits for feature 35.
- `runvil#72` — An older settings file stopped the Gateway at start, and
  the reason showed only on the command line. **S-2.5, C-12.3, C-12.5.**
  Files of the existing Gateway (`config-version = 0`) keep working:
  already caught by `c12_3_s2_32_s2_3_s2_5_an_old_gateway_toml_keeps_working`.
  The documents differ from the issue's wish to accept every older
  version: S-2.5 refuses a file whose `config-version` is missing or not 0,
  with the reason in the log; the documents win. Proposed:
  `s2_5_c12_5_a_settings_file_with_another_config_version_is_refused_and_the_log_says_why`
  — a temporary home's `gateway.toml` begins `config-version = 2` (then
  has none); the Gateway stops, writes no `gateway.json`, and the log and
  standard output name `config-version`. (Only an inside test checks this
  today.)
- `runvil#171` — On a fresh install a small model that supports 32K was
  started with 4,096 tokens, so Workshop refused it. **C-5.3, S-11.4,
  S-12.37, S-1.2.** Already caught by
  `c5_3_s11_4_s12_37_a_download_loads_with_32768_tokens_or_its_own_smaller_limit_and_a_note`
  and
  `s1_2_s11_4_c5_1_the_first_run_model_is_listed_with_the_context_workshops_chat_agent_needs`;
  these only need the issue's address added in a comment (R-93). The rest
  of the issue is Workshop's or waits (see the question below; feature 13
  for fitting).
- `runvil-harness#12` — A local model never got several tool calls in one
  reply, because the Gateway never asked llama.cpp for that. **S-5.13
  (D-116).** The issue asked for this only where the model's sheet allows
  it; D-116 says: the caller's choice, else several. The documents win.
  `c4_1_c4_2_s4_3_s5_13_s5_16_a_streamed_tool_round_goes_through_and_comes_back_unchanged`
  already checks the default `true` for one streamed chat. Proposed:
  `s5_13_a_chat_with_tools_asks_the_model_server_for_several_calls_unless_the_caller_says_no`
  — the fake model server records what it gets: tools and nothing said →
  `parallel_tool_calls: true`; the caller's `false` → `false`; no tools →
  no such field. (Enforcing one call, S-7.21, is feature 17.)

One left-over part of a first-survey bug can now be tested too:

- `runvil-gateway#10`, a `${VAR}` key that turns out empty (S-2.3 is
  built now). **S-2.5, S-2.3.** Proposed:
  `s2_5_s2_3_an_api_key_whose_variable_is_empty_is_refused_as_server_api_key_must_not_be_empty`
  — `gateway.toml` has `api_key = "${EMPTY_KEY}"`, the `.env` beside it
  `EMPTY_KEY=`; the Gateway stops and the log says
  `server.api_key must not be empty`. (A file with no key at all still
  waits: S-2.15 makes a key there, feature 26.)

### Results, 2026-11-22 (milestone 12.14)

The three proposed tests were written as outside tests and every old-bug
test was run against the current Gateway. Nothing in the Gateway was
changed. No test failed, so none is marked as waiting.

Before the `runvil#72` test, the documents were compared: they agree.
C-12.3 and DECISIONS.md D-88 are what cover the existing Gateway's files:
a `gateway.toml` it wrote keeps working. COMPATIBILITY.md's open questions
note that the existing format is marked `config-version = 0` (C-12.1 only
describes the default file the new Gateway writes). S-2.5 refuses only a
file whose `config-version` is missing or not 0, so the two do not clash.

Every test below names the spec ID it checks and gives the issue's address
in a comment (R-93).

| Bug | Status | Test(s) |
|---|---|---|
| `runvil-gateway#2` | passes | `s1_27_c3_6_help_version_and_diagnostics_work_without_a_home_folder` |
| `runvil-gateway#10` | passes | `c12_5_s1_1_a_broken_settings_file_is_logged_and_nothing_is_published`, `c3_2_c12_5_a_detached_launch_that_fails_says_why_in_the_log`, **new** `s2_5_s2_3_an_api_key_whose_variable_is_empty_is_refused_as_server_api_key_must_not_be_empty` (a file with no key waits for feature 26) |
| `runvil-gateway#20` | waits for feature 42 | none (the documents keep "not found" for the first release) |
| `runvil-gateway#21` | passes (sprint 20, 20.3) | `s23_4_a_computer_without_an_nvidia_card_gets_the_cpu_build` |
| `runvil-gateway#22` | passes (browser run 13, 2026-11-21; not run again in this step) | `s20_15_typing_quickly_while_results_arrive_keeps_every_letter_in_a_browser`, `..._in_workshops_panel` |
| `runvil-gateway#24` | waits for feature 26 | none |
| `runvil-gateway#25` | waits for feature 25 | none |
| `runvil-gateway#26` | passes (`GET /admin/env` waits for feature 26) | `s3_6_s3_2_no_route_shows_a_secret_without_the_key` |
| `runvil-gateway#27` | written, browser test not yet run (17.8) | `s20_22_s20_21_c7_3_the_profiles_screen_lists_switches_and_stages_in_a_browser` and `..._in_workshops_panel` (web/tests/profiles.spec.ts) |
| `runvil-gateway#28` | passes in the page's unit tests (17.8); browser test not yet run | `s20_22_each_card_names_its_models_with_no_count`, and the profiles.spec.ts tests |
| `runvil-gateway#29` | passes (sprint 20: 20.11; the page half 20.12, browser test run 2026-11-29) | `e1_13_s23_3_removing_the_interim_model_a_final_needs_is_refused_in_plain_words`, `s20_22_s23_3_speech_models_tag_ticks_and_hints_in_a_browser` and `..._in_workshops_panel` (web/tests/profiles.spec.ts) |
| `runvil-gateway#30` | passes (17.8: the page greys Activate until Apply, `s20_22_d538_a_profile_waiting_for_apply_has_activate_greyed`, `s20_22_c7_3_a_profile_staged_with_the_whole_settings_is_listed_and_chosen_only_after_apply`; browser test not yet run) | `c7_3_c12_2_a_profile_added_after_the_start_is_refused_and_the_selection_kept`, `c7_3_c12_2_an_undefined_or_malformed_name_changes_nothing_across_a_restart` |
| `runvil-harness#12` | passes (keeping one call, S-7.21, waits for feature 17) | `c4_1_c4_2_s4_3_s5_13_s5_16_a_streamed_tool_round_goes_through_and_comes_back_unchanged`, **new** `s5_13_a_chat_with_tools_asks_the_model_server_for_several_calls_unless_the_caller_says_no` |
| `runvil-workshop#6` | passes | `c1_4_c3_5_a_gateway_left_running_from_an_earlier_session_is_attached_to_and_kept` |
| `runvil-workshop#11` | passes | `c5_1_c5_2_s6_21_every_entry_says_never_always_or_switchable_whatever_the_template`, `s6_21_c5_1_a_thinking_setting_other_than_the_three_stops_start_up_naming_it` |
| `runvil-workshop#16` | passes (sprint 20, 20.6 and 20.10) | `s1_2_speech_loads_beside_a_local_model_s_download`, `s23_5_dictation_works_while_a_model_downloads` |
| `runvil-workshop#17` | passes (a chat waiting for a running load waits for feature 11) | `s10_4_c7_4_s10_23_s9_1_a_downloaded_model_once_loaded_is_listed_and_shown_at_once` |
| `runvil#64` | passes (other model routes and online providers wait) | `c4_3_c4_4_s4_18_c11_2_the_model_servers_own_errors_keep_their_status_and_message`, `s4_18_c4_4_a_plain_chat_gets_the_model_servers_own_status_and_message_whatever_its_body` |
| `runvil#70` | passes (online providers wait for feature 29) | `s8_5_s8_6_c4_5_a_long_steady_thinking_phase_is_never_cut`, `s6_15_s6_14_c4_1_thinking_is_switched_off_the_way_each_switchable_template_expects` |
| `runvil#72` | passes | `c12_3_s2_32_s2_3_s2_5_an_old_gateway_toml_keeps_working`, **new** `s2_5_c12_5_a_settings_file_with_another_config_version_is_refused_and_the_log_says_why` |
| `runvil#171` | passes (the context part; fitting waits for feature 13) | `c5_3_s11_4_s12_37_a_download_loads_with_32768_tokens_or_its_own_smaller_limit_and_a_note`, `s1_2_s11_4_c5_1_the_first_run_model_is_listed_with_the_context_workshops_chat_agent_needs` |

In all: 16 pass, 0 fail, 5 wait (sprint 20 added `runvil-gateway#21`, `#29` and `runvil-workshop#16`).

### (b) Still waiting (5)

- Feature 35 (Settings, Secrets and Profiles screens): `runvil-gateway#27`,
  `#28`.
- Feature 26 (Settings: staging, applying and saved keys):
  `runvil-gateway#24`.
- Feature 25 (Hugging Face token): `runvil-gateway#25`.
- Feature 42 (the spec's "later" items): `runvil-gateway#20`; the
  documents keep "not found" at the bare address for the first release.

Parts of (a) bugs that still wait: `GET /admin/env` (`runvil-gateway#26`,
feature 26); a file with no key (`#10`, feature 26); a chat waiting for a
load already running (`runvil-workshop#17`, feature 11); the other model
routes and online providers (`runvil#64`, `runvil#70`, features 14, 15 and
29); enforcing one tool call (`runvil-harness#12`, feature 17).

### (c) New and not relevant (8)

- `runvil-harness#63` to `#69` **(new, 2026-11-22)** — Seven bugs in the
  Harness's script engine (list order, memory limits, error text, a tool
  schema, a slow loop). Harness only. Counted as 7.
- `runvil-workshop#35` **(new, 2026-11-22)** — Workshop's build tool looks
  in the wrong build folder. Build only.

### Points for you (second check)

- `runvil#171`: the documents show a model's own context in Discover
  ("<n>k context") and give a plain note only after loading when it is
  under Workshop's 32,768 (D-122). Should Discover also flag such a model
  before download? Nothing is built for it until you say.
