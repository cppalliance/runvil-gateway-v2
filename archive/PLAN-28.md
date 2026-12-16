# Plan for feature 28, Logs and the request monitor (ROADMAP-ORDER.md item 7c)

Sprint 17, milestones 17.4 to 17.10 (draft by the plan helper, 2026-11-27;
not yet accepted). Spec read at gateway-spec `0441649`. Built from the
approved sketch `sketches/logs.html` and the owner's decision 538 (filter
on the later list; the first line of each prompt in the list; which errors
link to which log; the address `#/logs`, SPEC-QUESTIONS row 46), with
decision 479 (Logs is its own menu item, order 40).

## In short (for the owner)

A **Logs** item in the left menu, with two tabs, as in the sketch:
**Logs** (the 10 newest model server logs, then the Gateway's own log and
its 5 earlier runs; Follow; Export logs as one ZIP) and **Requests** (the
newest 50 chats, kept in memory only, with prompt, reply, tokens and speed;
"Clear finished" asks first). Keys always show as `<redacted>`. Red errors
for a failed load get "Open its log". Inside Workshop's panel both tabs show
one line saying to open the page from the tray. Seven milestones: routes
first (17.4 to 17.8), then the screen (17.9, 17.10). One question for you.

## Already there (no work)

- `gateway.log` with rotation and five kept runs (S-21.1, built) and the
  key masking rules (S-21.11 to S-21.13, S-21.26, S-21.29 built;
  `crates/gateway/src/log/mask.rs`, `mask(line, secrets)`), the Gateway's
  own key hidden by value in `gateway.log` (`log::Secrets`, S-21.28 partly).
- Model server logs `llama-<safe name>-<port>.log` in `Places::logs_dir`, the
  same folder as `gateway.log` (`llama/output.rs`; its header comment still
  says `gateway-v2\logs`: fix the comment in 17.5).
- The settings `[server] request_monitor` and `[local] stats_interval_seconds`
  are read and checked, unused (S-2.21, S-2.23 partly built).
- Routes sign up through `http/registry.rs` (`Access`, `Credential`); every
  route already gets the cross-site check (`trust::origin`, S-3.18) and the
  this-computer check. The keyless test already lists `/admin/logs` and
  `/admin/requests` as never keyless (`http-keyless-tests.rs`).
- Libraries already in use: `zip`, `sha2`, `time`. **No new library.**
- The page: screens sign up with `registerScreen` (`web/src/core/registry.ts`),
  rail orders Local 10, Remote 20, Profiles 30, Logs 40, API 50, Settings 60;
  panel mode is known (`core/mode.ts`); notices are text only
  (`core/notices.ts`).
- Not built and not part of this feature: `/v1/completions`, `/v1/messages`,
  `/v1/responses`; the waiting lines and stopping (S-8.10 to S-8.22).

## Keys and secrets (S-3.15), everywhere

- **Log routes and export:** every line returned or exported goes through
  `mask(line, secrets)` with the live `Secrets` (the Gateway's key first,
  S-21.28, then every saved secret), after colour codes are removed and long
  lines split (S-21.8). `gateway.log` lines were masked when written and are
  masked again on reading (harmless). A file that cannot be read gives its
  reason masked too (S-21.9). Export warnings name members only.
- **Model server logs:** from 17.5, each line is masked as it is written
  (`llama/output.rs`), and the in-memory last 200 lines too, so load error
  messages quote masked lines (closes S-3.15's "model servers' logs" part).
- **Request monitor:** keeps the prompt as text built from the messages
  only (S-21.16): never headers, the body, picture data or the request's
  key. The error kept is the error message, which already holds no key
  (S-3.15). Question 1 asks whether text typed inside a prompt or reply is
  also checked for keys. Nothing of the monitor is ever written to disk or
  to `gateway.log`; there is no monitor export.
- **Who may read:** all six routes are cookie-only (S-21.2): the key alone,
  any named key, loopback trust and other computers are refused.

## How much is kept

- Log reads: the last 1 MiB of a file, at most 2,000 lines (default 1,000);
  a follow read at most 512 KiB; lines over 32 KiB split. Sources: 10 model
  server logs plus `gateway.log` and 5 copies. Nothing kept between reads
  except a small per-run cursor secret.
- Export: built in memory (no temporary file), at most 8 MiB per log and
  32 MiB in all, one export at a time (S-21.10).
- Monitor: running rows plus the newest 50 finished; full prompts up to
  64 MiB for all rows, older ones keep only the 360-character preview;
  replies up to 12,000 characters; errors up to 1,000. Memory only; a
  restart empties it (S-21.14, S-21.20).
- Disk: the Gateway writes nothing new. Old model server logs still pile
  up, one per start: the spec keeps them on purpose (S-1.12, D-97, already
  on LATER.md); no question needed (ROADMAP-ORDER.md's "Before 28" line is
  settled by the spec).

## Time limits (every route)

- `GET /admin/logs/sources` and `GET /admin/logs`: the file work runs off
  the request threads with a 10-second limit. Past it, a read answers 200
  `status: "unreadable"`, reason "Reading the log took too long." (S-21.9's
  form); the source list answers the Gateway's usual 500 `server_error`.
- `GET /admin/logs/export`: 60 seconds; past it, 500 `log_export_failed`
  (S-21.10) and the one-at-a-time lock is let go.
- Monitor routes: memory only, no outside calls, no limit of their own.
- Speed readings (S-21.25): 3 seconds per `/metrics` and `/slots` call
  (spec), never holding up a request.
- The recording never delays a reply (S-21.17): gathering is done on each
  piece as it passes, with fixed caps.
- The page: its usual call limit; Follow and the Requests list read again
  every 2 seconds, only while the screen is showing.

## Cross-site blocking (S-3.18)

All six routes sign up through the registry, so a cross-site request is
refused before the cookie is looked at. Tests in 17.4 and 17.7 send a
foreign `Origin` and `Sec-Fetch-Site: cross-site` to each route and expect
the refusal. The page's export uses `fetch` (same-origin), never a link a
foreign page could open.

## Milestones

Conductor (2026-11-27): to save push rounds, the seven parts below are built as four milestones: **17.4** = parts 17.4 and 17.5 (routes, following, export, masking); **17.5** = parts 17.6 and 17.7 (recording, reading and clearing the monitor); **17.6** = parts 17.8 and 17.9 (speed lines, the Logs screen); **17.7** = part 17.10 (Requests tab, links from errors). The part headings below keep their first numbers.

Each: tests written first and seen failing; finishing checks of the helper
rules; `cargo xtask docs` and the web type check when routes or types
change; a review by a fresh helper afterwards. Fakes for tests go in
`crates/gateway-fakes` (the fake model server gets `/metrics`, `/slots`
and `timings` in 17.6 and 17.8).

### 17.4 (feature 28): who may read, the list of logs, reading and following

- **Files:** `http/registry.rs` (new `Access::ThisComputerCookieOnly`),
  `http.rs` (its check), `http/error.rs` (`sign_in_required`, 403
  `authentication_error`, S-21.2's message), `http/gate.rs` (a `logs`
  field), `startup/services.rs`; new in the `log` area: `log/sources.rs`,
  `log/read.rs`, `log/cursor.rs`, `log/lines.rs` (S-21.8), `log/routes.rs`,
  their `-tests.rs`, `log/examples/*.json`.
- **Tests first (inside):** `s21_2_key_alone_is_refused_sign_in_required`,
  `s21_2_no_credential_401`, `s21_2_loopback_trust_never_admits`,
  `s21_3_ten_newest_regular_files_ids_from_sha256`, `s21_3_links_skipped`,
  `s21_4_gateway_log_and_copies_after_model_logs`,
  `s21_5_default_running_then_newest_then_gateway_log`,
  `s21_6_last_lines_within_1_mib`, `s21_6_lines_out_of_range_400`,
  `s21_7_follow_returns_only_new_lines`, `s21_7_cursor_stale_rotated_truncated`,
  `s21_7_512_kib_dropped_bytes_more_pending`, `s21_8_half_line_held_back`,
  `s21_8_long_line_split_colour_codes_removed_keys_hidden`,
  `s21_9_empty_unreadable_unknown_source`, `s21_28_own_key_hidden_in_route_lines`.
- **Outside (gateway-conformance `tests/logs.rs`, `tests/logs/*.rs`):** a
  temporary home with written `llama-*.log` files; sign in through
  `/auth?key=`; the list, a read with a key in a line (shown `<redacted>`),
  follow after appending, the 401/403 refusals, the cross-site refusal.
- **Spec IDs:** S-21.2 to S-21.9 (S-21.2 for the log routes; the monitor
  routes join in 17.7); S-21.28's route part.
- **not-yet-built.txt:** remove S-21.3 to S-21.9; shrink S-21.2 ("the
  monitor routes"), S-3.6 (log routes done), S-3.4 (log routes join).

### 17.5 (feature 28): export, and masking model server logs as written

- **Files:** new `log/export.rs` (+ tests), `log/routes.rs`;
  `llama/output.rs` (mask each line; fix its header comment).
- **Tests first:** `s21_10_one_member_per_log_with_family_folder`,
  `s21_10_8_mib_per_log_32_mib_total_skipped_line`,
  `s21_10_warnings_name_members_only`, `s21_10_second_export_429`,
  `s21_10_headers_and_utc_file_name`, `s3_15_model_server_log_lines_masked_when_written`.
  Outside: `s21_10_export_zip_has_keys_hidden`.
- **Spec IDs:** S-21.10; S-21.28 (fully); S-3.15's model-server-log part.
- **not-yet-built.txt:** remove S-21.10, S-21.28; shrink S-3.15.

### 17.6 (feature 28): recording requests (the monitor's rows)

- **Files:** new `log/monitor.rs`, `log/monitor/prompt.rs` (S-21.16),
  `log/monitor/reply.rs` (S-21.17, S-21.18, S-21.19), `log/monitor/keep.rs`
  (S-21.20), their tests; `chat.rs` (start a row once the body is a JSON
  object, local and online alike; wrap the reply's body; add
  `X-Runvil-Monitor-Id`); `http/gate.rs`; `settings` apply (S-2.21 takes
  effect from the next request); `gateway-fakes` (`timings`).
- **Tests first (inside):** `s21_14_off_records_nothing_new`,
  `s21_14_refused_after_arrival_recorded_with_error`,
  `s21_14_not_json_object_not_recorded`, `s21_15_row_fields_and_previews_357_dots`,
  `s21_16_system_instructions_roles_images_tool_calls` (all four routes'
  shapes, as pure functions), `s21_17_stream_and_whole_reply_gathered_12000`,
  `s21_18_usage_then_timings_first_token_ms`,
  `s21_19_completed_error_cancelled_and_caller_gone`,
  `s21_20_50_finished_64_mib_prompts_let_go`, `s21_24_header_on_every_recorded_reply`,
  `s2_21_request_monitor_change_applies_next_request`.
  Outside (`tests/requests.rs`): `s21_24_monitor_id_header_on_chat_reply`.
- **Spec IDs:** S-21.14 to S-21.20, S-21.24, S-2.21's monitor part.
- **not-yet-built.txt:** remove S-21.15 to S-21.20, S-21.24; S-21.14 becomes
  "partly built: `/v1/completions`, `/v1/messages`, `/v1/responses` are
  recorded when those routes are built"; S-2.21 loses `request_monitor`.

### 17.7 (feature 28): reading and clearing the monitor

- **Files:** new `log/monitor/routes.rs` (+ tests, examples).
- **Tests first:** `s21_21_status_generating_ready_idle`,
  `s21_21_entries_newest_first_without_full_text`, `s21_21_queue_and_active_model`,
  `s21_22_one_row_with_prompt_and_reply_include_prompt_false`,
  `s21_22_unknown_id_404`, `s21_23_clear_keeps_running_rows`,
  `s21_2_monitor_routes_cookie_only`. Outside: the three routes with the
  cookie, the key alone refused, cross-site refused, a recorded chat's row.
- **Spec IDs:** S-21.21 to S-21.23; S-21.2 (fully).
- **not-yet-built.txt:** remove S-21.2, S-21.22, S-21.23; S-21.21 as
  proposed decision 3 says.

### 17.8 (feature 28): speed lines in the Gateway's log

- **Files:** new `llama/speed.rs` (+ tests), `startup/services.rs`, the
  apply of `stats_interval_seconds` (at once, S-2.23); `gateway-fakes`
  (`/metrics`, `/slots`).
- **Tests first:** `s21_25_two_readings_write_one_model_speed_line`,
  `s21_25_first_reading_after_load_writes_nothing`,
  `s21_25_nothing_moved_writes_nothing`, `s21_25_slots_else_predicted_total`,
  `s21_25_three_failures_debug_line`, `s21_25_zero_turns_off_change_at_once`,
  `s21_25_readings_not_recorded_by_monitor`.
- **Spec IDs:** S-21.25; S-2.23's `stats_interval_seconds` part.
- **not-yet-built.txt:** remove S-21.25; shrink S-2.23.

### 17.9 (feature 28): the Logs screen, Logs tab

- **Files:** new `web/src/screens/logs/` (`register.ts` with `#/logs`,
  menu order 40, icon as the sketch; `controller.ts`, `draw.ts`,
  `draw-logs.ts`, `logs.css`, tests); `web/src/services/logs.ts` (+ test).
- **What:** as the sketch: the list grouped "Model servers (newest first)"
  and "The Gateway (this run, then earlier runs)" with size, local time and
  "running"/"this run"; the folder; the chosen log's path, numbered lines,
  errors red, warnings amber, the command line set apart, `<redacted>` as
  the amber chip, "This log is empty.", the "Earlier lines are not shown"
  note when `truncated_head`; Follow (every 2 s, stays at the bottom, a
  divider when the log started again); Export logs ("Preparing the ZIP…",
  the 429 message); in Workshop's panel only the one line (S-20.36).
- **Tests first:** unit tests for the service and drawing;
  `web/tests/logs.spec.ts` (browser; the conductor runs it): the rail item,
  choosing a log, Follow adding lines, Export, the panel line, `<redacted>`.
- **Spec IDs:** S-20.36 (at `#/logs`, row 46); S-20.7's Logs rail entry.
- **not-yet-built.txt:** remove S-20.36; shrink S-20.7.
- Append to LATER.md the sketch's "could come later" items not there yet.

### 17.10 (feature 28): Requests tab, and links from errors

- **Files:** `web/src/screens/logs/draw-requests.ts`, `requests.css`,
  tests; `web/src/services/requests.ts` (+ test); `core/notices.ts` (an
  optional link on a notice); the Local screen's failed-model error and the
  changes bar's failed Apply (`screens/local/draw-details.ts`,
  `parts/changes/draw.ts`).
- **What:** as the sketch: the count on the tab; status, model loaded and
  context, queue, "Recording: on/off"; the table (Started, Model with the
  first line of the prompt, Route, From, Status, Time, Tokens in → out,
  Speed); a row opens its prompt, reply ("still writing"), numbers, the
  let-go and cut notes, "provider gives no speeds" for online models;
  refresh every 2 s; "Clear finished" asks first in the page's panel.
  Links: decision 538, as proposed decision 5.
- **Tests first:** unit tests; `web/tests/requests.spec.ts` (browser):
  rows, opening one, Clear asks first, a failed load's "Open its log"
  choosing that model's log with the quoted lines marked.
- **Spec IDs:** the page side of S-21.21 to S-21.23 (no new lines removed).

## Decisions (proposed 1 to 7; accepted by the conductor, 2026-11-27, as decisions 572 to 578 in order)

1. **Where the code lives:** the log routes and the request monitor go in
   the existing `log` area (spec section 21 is "Logs, monitoring and
   statistics"); speed lines in `llama`; the screen in `web/src/screens/logs/`.
   No new top-level area and no code moved.
2. **Cursor:** `c1.` plus hex of a per-run random tag, the source id, the
   file's creation time and the place; a wrong tag is `cursor_stale`, a
   different creation time `rotated`, a place past the end `truncated`.
3. **Queue before waiting lines exist:** `capacity` is the loaded local
   models' slots, `active` their running rows, `queued` 0, `free` the rest;
   S-21.21 stays "partly built" until S-8.11 to S-8.13 give the real line.
   `context_length` comes from what the Gateway started the model with.
4. **Export download:** the page fetches the ZIP and saves it with the
   file name the Gateway gives, so a 429 shows as a message, not a page.
5. **Links from errors (decision 538):** a failed load (Local's failed
   model, the load's red notice, and a Requests row whose local model is
   now "failed") links to `#/logs` with that model's newest
   `llama-<safe name>-<port>.log` chosen and the lines its error quotes
   marked red (kept in the page's memory, not the address); a failed Apply,
   and a model server that could not start at all (no model log), link to
   the current `gateway.log`; other errors get no link.
6. **Follow skipped lines:** when a follow read reports `dropped_bytes`,
   the view shows a divider "Some lines were skipped" like the "started
   again" one.
7. **Logs and Requests as two tabs** in the page's memory, `#/logs` only
   (no sub-address), Logs first, as the sketch.

Accepted from the 17.4 build and review (conductor, 2026-11-27): **580** `lines` counts whole lines in the file (SPEC-QUESTIONS row 58); **581** EXPORT_WARNINGS.txt only when a log was left out; **582** the cookie with the right key is let in, a wrong key is refused even with the cookie; **583** a follow read never starts mid-line (it skips to the next line start); **584** a list or read past its time limit is 500 `blocking_task_failed`; **585** a second export waits (429) until the first one's work really ends; **586** the sign-in cookie's value is hidden in logs like the key.

Accepted from the 17.5 build and review (conductor, 2026-11-27): **587** running rows first, then finished ones by finish time; **588** a model's slots are its `parallel` setting, else 1, until S-8.11; **589** a whole reply is gathered up to 4 MiB, and all running rows together gather at most 64 MiB (past it a row is marked cut; the reply itself is never touched); **590** a tool call is written "Tool call: name(arguments"; **591** `include_prompt` other than true or false is 400; **592** a caller who left is "cancelled" with no error; **593** a monitor read past 10 s is 500 `blocking_task_failed`; **594** the model name and stop reason are kept to 256 characters and hidden like prompts.

Accepted from the 17.6 build and review (conductor, 2026-11-27): **595** the list of logs is read when the screen opens and when a log is chosen, and Follow reads only the chosen log; **596** at most 5,000 lines stay on screen; **597** a model server line is red on "fail", "error", "out of memory" or "exiting", amber on "warn" or "warning"; **598** the "keeps failing" debug line is written once, at the third failure in a row; **599** generation speed comes from `/slots`, else from `tokens_predicted_total`; **600** the export note keeps the sketch's "to your Downloads folder"; **601** the chats wording under the title waits for 17.7.

Accepted from the 17.7 build and review (conductor, 2026-11-27): **602** "idle" shows as a plain "Idle" pill; **603** the online-model note shows for a finished row with no speeds whose model is not local; **604** a link to gateway.log marks no lines; **605** 503 `apply_cancelled`, 422 and 409 get no link; **606** a Requests row links to a log only when its own error is that model's failed load; **607** the Requests list is read every 2 s while the Logs screen shows (either tab), so the tab count stays right.

## Question for the owner

Conductor: built meanwhile as recommended (decision 579, open for the owner): the monitor hides the Gateway's own key and the saved keys by their exact value, and leaves other text as written.

1. **Keys typed inside a chat.** The monitor never keeps a request's key,
   but a person could paste a key into a prompt, or a reply could repeat
   one. Recommendation: hide the Gateway's own key and the saved keys
   (provider keys, Hugging Face token) by their exact value in the prompts,
   replies and errors the monitor keeps; leave other text as written (the
   log rules would also blank harmless words like `token: 12` in code).
   Alternatives: keep everything as typed (the spec's letter), or apply the
   full log rules.

## Later list (not built)

Filtering a log (already on LATER.md); finding a request by its monitor id;
loads, unloads and downloads as monitor rows (S-21.27, stays on
not-yet-built.txt as planned later); a clean-up of old model server logs
(S-1.12, D-97); saving one log alone; copying a line. Builders' hard
stops are the helper rules' (no new library or top-level area is needed).

## Done: 17.4 (milestone 17.4)

Parts 17.4 and 17.5 of this plan, behind the scenes only (no screen).

**What the Gateway now does.**
- Three new routes, for this computer and the Settings page's sign-in
  cookie only (S-21.2). The key alone gets 403 `sign_in_required`. No
  credential gets 401 with S-3.2's message, even with loopback trust on.
  Another website gets 403 `origin_not_allowed` (S-3.18).
  - `GET /admin/logs/sources` lists logs: the 10 newest `llama-*.log`
    (regular files only), then `gateway.log` and its 5 copies. Ids come
    from SHA-256 of the full path. It names the default log (S-21.3 to
    S-21.5).
  - `GET /admin/logs` gives a log's last lines from its last 1 MiB, or
    with a cursor only the new whole lines (at most 512 KiB, the rest
    counted in `dropped_bytes`, `more_pending`). A cursor from another
    run, for another file or past the end starts again with its reason.
    The answer is `empty` when there is no log or the file is empty,
    `unreadable` with its reason (keys hidden), and 404 for an unknown
    source (S-21.6 to S-21.9).
  - `GET /admin/logs/export` gives one ZIP built in memory. Each member is
    `llama-server/<file>` or `gateway/<file>`, at most 8 MiB per log and
    32 MiB in all, with a "skipped" line first when the start is cut.
    `EXPORT_WARNINGS.txt` names left-out logs by member name. One export
    runs at a time (429). It has the spec's headers and a UTC file name
    (S-21.10).
- Every returned or exported line has these done to it: a half line is
  held back, colour codes are removed, keys are hidden (the Gateway's own
  key by value first, S-21.28), and lines over 32 KiB are cut. Keys are
  hidden before a line is cut, so a cut never splits a key.
- Time limits: 10 s to list or read (past it, a read is `unreadable`
  "Reading the log took too long." and the list is a 500), and 60 s to
  export (500 `log_export_failed`; the one-export lock is let go).
- Model server logs now hide keys as each line is written, the first line
  too. The 200 lines kept in memory are hidden too, so load errors quote
  hidden lines (S-3.15). The header comment of `llama/output.rs` now
  names the right folder.
- The API page shows the log routes as "Only the Settings page's sign-in,
  in a browser opened from the tray; the key alone is refused". A ZIP
  answer counts as a file for Try it.

**Try it verdicts:** sources and read are "reading"; the export is "file"
(no Try it). Following has no route of its own: it is reading again.

**Files.** New: `log/{sources,read,cursor,lines,export,routes}.rs` and
their tests, `log/examples/*.json`, `llama/models/writing.rs`,
`gateway-conformance/tests/logs.rs`. Changed: `http.rs`,
`http/{registry,error,gate}.rs`, `http/registry/operation.rs`
(`Tag::Logs`), `docs/openapi.rs`, `log.rs`, `llama/{output,server,load,
loads,models}.rs`, `startup.rs`, `startup/services.rs`, tests touching
these, `docs/openapi.json`, `web/src/types/*`,
`web/src/services/{api-docs,try-it}.ts`,
`web/tests/try-it-guard.test.ts` (99 routes), `not-yet-built.txt`,
`gateway-conformance/Cargo.toml` (`zip` for the tests; already in the
tree).

**Left:** the request monitor's routes (S-21.2 stays partly built until
then), the screen (17.6, 17.7) and the speed lines.

**Review fixes (17.4).**
- A follow read whose cursor is inside a line skips to the next line
  start, and the skip counts in `dropped_bytes`. When no line break falls
  in a log's last 1 MiB, that line's rest is never given later as a line.
- The one-export lock is held by the export's own work, so an export
  past its time limit still blocks another until its work ends.
- `lines` takes digits only, so `+5` is refused.
- The sign-in cookie's value is hidden by value in every log line and
  log route, like the key.
- The web-token rule no longer reads the same stretch again and again,
  so a long line is read through once. New tests check that a 1 MiB line
  (plain, or built to make the rules look far ahead) is masked within
  5 s in a test build (about 0.5 s seen). They also check that an 8 MiB
  log exports within 60 s (about 5.5 s seen).

## Done: 17.5 (milestone 17.5)

Parts 17.6 and 17.7 of this plan, behind the scenes only (no screen).

**What the Gateway now does.**
- **Recording (S-21.14 to S-21.20, S-21.24).** While `[server]
  request_monitor` is on (the default), every `POST /v1/chat/completions`
  whose body is a JSON object is recorded in memory. This covers local and
  online models, keyless callers too, and requests the route refuses (kept
  with their error). A body that is not a JSON object is not recorded.
  - The prompt is kept as readable text (roles, `[image]`, `[tool calls]`),
    never the body, headers or picture data.
  - The reply is gathered as it passes to the caller, never held back: text,
    tool calls ("Tool call: name(arguments", on a line of their own), usage,
    else the model server's `timings`, the stop reason and the time to the
    first word for a stream.
  - Each row ends completed, error (a status that is not 2xx, an error
    event, a body that broke) or cancelled (`request_cancelled`, or the
    caller gone before the end).
  - The reply carries `X-Runvil-Monitor-Id`.
  - The reading of replies for `/v1/completions`, `/v1/messages` and
    `/v1/responses` is built too; those routes are recorded once they exist.
- **What is kept.**
  - Running rows and the newest 50 finished rows. Running rows are listed
    first, then finished rows by when they finished.
  - Full prompts up to 64 MiB in all; older full prompts are let go, and
    their preview stays.
  - Replies up to 12,000 characters and errors up to 1,000.
  - A whole reply is gathered up to 4 MiB; a longer one passes on with its
    text not gathered.
  - Nothing is ever written to disk or to the log.
- **Keys (decision 579).** When a row is read, the Gateway's key, the saved
  keys and the sign-in cookie are hidden by exact value, also ones saved
  later. Other text is left as written.
- **`request_monitor` (S-2.21).** It takes effect at the next request after
  an apply.
- **Routes (S-21.21 to S-21.23, S-21.2 now whole).** All are for this
  computer with the sign-in cookie only. Cross-site requests are refused.
  - `GET /admin/requests` gives status, active model and context, the queue
    and the rows. The queue's slots are each model's `parallel`, else 1, and
    none waiting until the waiting lines exist (S-21.21 stays partly built).
  - `GET /admin/requests/{id}` gives one row with its reply and prompt.
    `include_prompt=false` leaves the prompt out; any other value is a 400.
    An unknown id is 404 `request_not_found`.
  - `DELETE /admin/requests` drops the finished rows. Try it shows it as
    "red", so it asks first.
  - Reading runs off the request threads within 10 s; past that it gives
    500 `blocking_task_failed`.
- **Found while building.** When a reply has a known length, the server
  stops reading at its last byte and drops the body without reaching its
  end. A row now ends at that last byte, so it is not wrongly marked
  cancelled.

**Files.**
- New: `log/monitor.rs` and `log/monitor/{row,prompt,reply,keep,watch,routes}.rs`
  with their tests, `log/monitor/examples/*.json`, `chat/monitor-tests.rs`,
  `gateway-conformance/tests/requests.rs`.
- Changed: `chat.rs`, `http/gate.rs`, `log.rs`, `log/mask.rs` (exact-value
  hiding split out as `hide_values`), `llama/models/launched.rs`
  (`serving`), `settings.rs`, `settings/server.rs`,
  `settings/apply/effects.rs`, `startup.rs` (one doc paragraph reflowed to
  stay at 500 lines), `startup/services.rs`, the route-list and gate tests,
  `docs/openapi.json`, `web/src/types/*` (`web/dist` unchanged by a fresh
  build), `web/tests/try-it-guard.test.ts` (102 routes), `not-yet-built.txt`.

**Left:** the speed lines (part 17.8), the screen (17.9, 17.10); S-21.14 and
S-21.21 stay partly built as not-yet-built.txt says. The fake model server
was not given `timings` (optional; the inside tests cover them).

**Review fixes (17.5).**
- All running recordings together hold at most 64 MiB while gathering
  replies (line buffers, whole replies, error answers and gathered text).
  Past that, a row stops gathering and shows `reply_truncated`; the reply
  itself passes on unchanged.
- The model name and the stop reason are kept to 256 characters, with keys
  hidden by value when read, like the prompt and the reply.
- The prompt text is copied once when a row starts.
- Token sums never overflow; they stop at the largest number.
- A stream ends its row at `data: [DONE]` (or Anthropic's `message_stop`).
  A caller that leaves after that point still gets a completed row.
- Accepted: `include_prompt` other than true/false is a 400; a caller gone
  early is "cancelled" with no error message; a read past 10 s is 500
  `blocking_task_failed`.
- The recording wraps a reply as a body, not a stream, so a whole reply
  keeps its exact size and is sent with `Content-Length`, as before 17.5. A
  reply with an empty body ends its row at once.

## Done: 17.6 (milestone 17.6)

Parts 17.8 (speed lines) and 17.9 (the Logs screen, Logs tab) of this plan.

**What the Gateway now does.**
- **Speed lines (S-21.25).** Every `[local] stats_interval_seconds` seconds
  (default 10; 0 turns them off), each ready local model's model server is
  asked for its `/metrics` with its own key, within 3 seconds, and for its
  `/slots` while a request runs there. From two readings of the same model
  server (the first after a load writes nothing), one line goes to
  `gateway.log`: `model_speed model=<name> generated_tokens_per_second=…
  prompt_tokens_per_second=… running=… waiting=… decode_calls_per_second=…`.
  The parts that did not grow are left out, and nothing is written when
  nothing moved. After 3 failed readings in a row, one debug line says
  "model speed: reading /metrics keeps failing, still trying". The readings
  go straight to the model server: the request monitor never records them,
  and they never mark a model in use.
- **`stats_interval_seconds` (S-2.23).** It is read from the settings file,
  and an Apply changes it at once.
- **The Logs screen (S-20.36, at `#/logs`, decision 538).** "Logs" is in
  the rail (☰) between Remote and API. As in the approved sketch:
  - The list on the left, in two groups: "Model servers (newest first)"
    and "The Gateway (this run, then earlier runs)". Each log shows its
    size, its local time and "running" or "this run". The folder is under
    the list.
  - The chosen log on the right: its path, numbered lines, errors red,
    warnings amber, the command line blue, and each key as the amber
    `<redacted>` chip. It shows "This log is empty." for an empty log and
    the "Earlier lines are not shown" note when the start was left out.
  - Follow reads again every 2 seconds and adds only the new lines. The
    view stays at the end when it was there. A divider shows when the log
    started again, or when lines were skipped (decision 578).
  - Export logs shows "Preparing the ZIP…", then saves the Gateway's ZIP
    under the name the Gateway gives (decision 575). The Gateway's message
    (for example the 429) shows in the screen's own note.
  - Inside Workshop's panel the screen shows only the sketch's one line and
    asks for nothing: the log routes answer the sign-in cookie only.
- The fake model server now answers `/metrics` (counting its chats' tokens)
  and `/slots`.

**Files.**
- New: `llama/speed.rs` with `speed-tests.rs`; `settings/error.rs`
  (`SettingsError` moved out of `settings.rs`, which would pass 500 lines);
  `gateway-conformance/tests/models/speed.rs`; `web/src/services/logs.ts`
  with its test; `web/src/screens/logs/` (`register.ts`, `controller.ts`,
  `draw.ts`, `draw-logs.ts`, `logs.css`, two tests); `web/tests/logs.spec.ts`.
- Changed: `settings.rs`, `settings/apply/effects.rs`, `http/gate.rs`,
  `http-tests.rs`, `llama.rs`, `startup.rs` (two doc paragraphs rewrapped to
  stay under 500 lines), `startup/services.rs`, `gateway-fakes` (`llama/server.rs`,
  `llama/chat.rs`), `gateway-conformance/tests/models.rs`, `web/src/core/api.ts`
  (`fileInBrowser`) with its test, the rail checks in
  `web/tests/{frame,remote,api-docs}.spec.ts`, `web/dist`,
  `not-yet-built.txt`, `LATER.md`.

**Left:** the Requests tab and the "Open its log" links (17.7). The screen
leaves out the Requests tab until then, because the sketch has no "comes
next" state. The note under the title gets its words about chats with that
tab.

**Review fixes (17.6).**
- The speed lines' memory of each model server shows its port but never
  its key when printed for debugging.
- A `/metrics` line that cannot be read is skipped; the rest of the reading
  is still used.
- Follow turned on while the chosen log's first read is still out waits
  for that read, so it never reads without a cursor.
- The export browser test allows the browser's own line for the expected
  429, once, and nothing else.

## Done: 17.7 (milestone 17.7)

Part 17.10 of this plan: the Requests tab and the "Open its log" links (the
page only; no route or Rust code changed).

**What the Gateway's page now does.**
- **Two tabs on the Logs screen** (`#/logs`, as the approved sketch):
  "Logs" first and "Requests" with its count. The note under the title now
  also names "the recent chats sent to the Gateway" (decision 601).
- **The Requests tab** (S-21.21 to S-21.23 on the page).
  - The status line: Generating, Ready or Idle; the model loaded and its
    context (or "No model loaded"); the queue; "Recording: on", or "Recording
    is off" with where to change it; "Clear finished".
  - The table: Started (local time), Model with the first line of its
    prompt (the first "user:" line, decision 538), Route, From, Status, Time,
    Tokens in → out, Speed. It reads again every 2 seconds while the screen
    shows.
  - A row opens to show its error, prompt and reply ("still writing" while it
    runs, read again until it ends). It also shows the let-go and 12,000-
    character notes and its numbers. An online model's row says its provider
    gives no speeds.
  - "Clear finished" asks first, in the page, then clears and reads again.
  - Prompts, replies and errors are set as text only; markup in a prompt
    shows as written.
  - Inside Workshop's panel the tab shows only the one line and calls
    nothing.
- **Links from errors (decision 538).**
  - A failed load opens that model's newest model server log, with the
    lines its error quotes marked red and shown, Follow off. This applies to
    Local's failed model, the load's red notice (502 `model_load_failed` or
    the progress) and an error row in Requests whose local model is now
    "failed".
  - A failed load that quotes no output (it could not start) and an Apply
    that failed with a 500 open the current gateway.log, nothing marked.
  - A cancelled Apply (503), a refused setting (422), a hand edit (409) and
    other errors get no link.
  - Inside Workshop's panel the failed model's error and notice say "To see
    its whole log, open Settings in a browser from the tray." instead.
  - The chosen log is kept in the page's memory, not the address.

**Files.**
- New: `web/src/services/{requests,log-links}.ts` with tests;
  `web/src/screens/logs/{requests,draw-requests}.ts` with tests,
  `requests.css`; `web/tests/requests.spec.ts` (browser, not run here).
- Changed: `core/notices.ts` (an optional link or aside) with its test;
  `core/api.ts` (`pageMode`); `parts/notices/{draw.ts,notices.css}`;
  `parts/changes/{controller.ts,draw.ts,bar.css}` with the controller test;
  `screens/local/{draw.ts,draw-details.ts,details.css}`;
  `services/loads.ts` with its test;
  `screens/logs/{controller.ts,draw.ts,draw-logs.ts,logs.css,register.ts}`
  with their tests (the title moved from `draw-logs.ts` to `draw.ts`);
  `web/tests/logs.spec.ts` (the panel line is now looked for in the Logs
  tab); `web/dist`.

**Left:** nothing of this plan. S-21.14 and S-21.21 stay partly built as
not-yet-built.txt says (no lines removed by this part, as planned).

**Review fixes (17.7).**
- A Requests row links to its model's log only when its own error is that
  model's failed load (`model "<name>": …`), and the model is still failed.
- A link's kept log is dropped when the Logs screen does not take it
  within 5 seconds, so a later visit shows the default log.
