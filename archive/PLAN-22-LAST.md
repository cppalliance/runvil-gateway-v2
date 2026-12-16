# Plan for feature 22, last part: the Model folders screen under Local

Sprint 16, milestones 16.44 to 16.48 (draft by the plan helper, 2026-11-26;
not yet accepted). Spec read at gateway-spec `0441649`. The screen follows the
approved sketch `sketches/model-folders-v2.html` (decision 512 item 4), with
the card, chips and folder window you approved earlier in
`sketches/models-on-computer.html` (decision 280). Ends with a build in which
you add a folder of your own models on the page, press Apply, and see its
models on Local (see "How you try it").

## In short (for the owner)

"Model folders" are extra folders where you already keep model files. The
Gateway lists their models on Local and can load them; it never moves,
changes or deletes anything in them.

Today the Gateway already finds the models in such folders, but only when
they are written into `gateway.toml` by hand (or given with `--scan-dir`),
and a change waits for a restart. This last part of feature 22 adds:

- **On the page:** a "📁 Model folders" button beside "＋ Add a model" on
  Local. It opens the Model folders screen ("← Back" returns to Local): your
  folders with their state (OK, Missing, No permission, Unreadable, Partly
  read) and how many models each holds; "include subfolders"; Remove; add
  a folder by typing its path, by clicking a suggested folder (LM Studio's
  or Ollama's), or with Browse… and the folder window.
- **Like every other change:** each change waits in the orange "changes not
  applied" bar; a folder you just added says "Not applied yet" until you
  press Apply. Review shows the change to `local.scan_dirs`.
- **Behind the scenes:** the Gateway reports each folder's state and models
  to the page; a change takes effect at Apply, with no restart (a removed
  folder's models leave the list, and a loaded one is unloaded once it is
  not answering anything); a newly added folder is checked properly
  (exists, is a folder, is readable, not a system folder) when it is staged.

Settings > System already holds only Caches, so nothing changes there.

One question needs you before the last milestone: how long a slow folder
(a sleeping drive) may take before the Gateway gives up on it (question 1).

## Already built (no work)

- **Finding the models (22e):** `[local] scan_dirs` folders (with
  `subfolders`) and `--scan-dir` folders are looked at after every other
  place: Hugging Face caches inside them, download records, GGUF files, LM
  Studio's and Ollama's layouts; at most 200 models per folder; only read;
  rows `added_by` `scan_folder` (S-19.15 start-up part, S-19.17, S-1.5).
  Code: `library/disk/scan.rs`, `settings/scan_dirs.rs`,
  `settings/folders.rs`.
- **A folder's status (S-19.18), worked out but not shown:**
  `library/disk/scan_status.rs` (`ok`, `missing`, `permission_denied`,
  `unreadable`, `partial`; at most 64 opens; the spec's Windows error
  numbers), tested inside only.
- **The checks:** S-19.16's steps from the text (1 to 4, 7, 8) at start-up
  and in staged edits; the steps on disk (5, 6, 9, 10) for `--scan-dir`
  folders (`checked_on_disk`); S-2.20's overlaps in staged edits
  (`settings/stage/checks.rs`).
- **The folder routes (22h):** `GET /admin/folders?path=&show_hidden=`
  (S-19.21 to S-19.23: current, parent, subfolders, suggestions, truncated,
  model files here; network, mapped and private folders refused with 403
  `folder_not_browsable`) and `GET /admin/folders/suggested` (S-19.20).
- **Settings plumbing (26, 37a):** `GET /admin/config` with an entry for
  `local.scan_dirs` (value and source, no `folders` yet); staging by
  `PUT /admin/config` with the revision (E-1.1, E-1.2) and 412 when stale;
  apply, revert, review; at apply, removed entries' models are unloaded
  once they answer nothing (`llama/loads/removed.rs`) and models no longer
  found leave the library (`library/disk.rs`).
- **On the page:** the orange changes bar with Review, Apply and Revert
  (`web/src/parts/changes/`, `services/changes.ts`); the refusal reader
  with the 412 words (`services/refusals.ts`); the "＋ Add a model" →
  Discover pattern with "← Back" (`screens/discover/register.ts`);
  Settings > System holding only Caches (`web/src/parts/system/`).

Not there yet: `local.scan_dirs` is on the "waits for the next start" list
(`settings/live.rs`, `NOT_YET_LIVE`), so a staged change answers
`restart_required`; the disk steps for a staged folder; the `folders`
report; anything of this screen on the page; the page has never staged
through `PUT /admin/config` before (this is the first screen to do it).

## Screens and the approved sketch

All of it is in the approved sketches, so no new sketch is needed:
- `sketches/model-folders-v2.html` (decision 512 item 4): the button
  beside "＋ Add a model"; the screen of its own titled "Model folders"
  with "← Back"; the orange bar replacing the old yellow line; "Not applied
  yet" (with "—" for the count) on a folder not yet applied; Settings >
  System with Caches only.
- `sketches/models-on-computer.html` (decision 280): the card's text
  ("Folders the Gateway looks in for model files you already have. Nothing
  in them is moved or changed."), the table (path, status pill, "n
  models", "include subfolders", Remove; "For this run only (--scan-dir)"
  with no Remove and the switch greyed), "Type a folder path" with Add,
  Browse…, "Suggested:" chips, and the folder window ("Choose a folder",
  the current path, "← Up", the subfolders, "Show hidden folders", "Use
  this folder", Cancel).

Not drawn in either sketch, so not built (later list): a "has models" mark
on subfolders, the model files found in a folder, a "list cut short" note,
"Show in Explorer" for a folder.

## Scope by spec ID

- **S-20.41** in full: the screen (statuses and counts from
  `settings["local.scan_dirs"].folders`; add by typing, by chip, by the
  folder window; include subfolders; remove; "for this run only"), every
  change staged (S-20.21), errors as S-20.6 with S-19.16's and S-19.22's
  messages.
- **S-19.18** the rest, and **S-2.6**'s `local.scan_dirs` `folders`: the
  report in `GET /admin/config`: `{path, subfolders, source, status,
  models}` per folder in effect.
- **S-19.15** the rest: changes by staged edit taking effect at apply; a
  new folder's models found, a removed folder's models unloaded once
  answering nothing and gone from the lists, its files never touched.
- **S-19.16** the rest: steps 5, 6, 9 and 10 for a folder a staged edit
  adds or changes (compared with `gateway.toml` on disk), 422
  `config_write_rejected` with `local.scan_dirs (<folder>): <message>`; a
  saved folder missing now is kept; a folder already in the list (letter
  case ignored on Windows) not added twice.
- **S-19.2**'s "applies" part for scan folders, and **S-2.9** for
  `local.scan_dirs` (no longer "next start").
- **S-20.21**'s "building on what is staged" for `PUT /admin/config` (the
  page's first use), with the revision and the 412 words.
- **S-19.41** (slow folders, status `slow`, last status kept), after
  question 1.
- **Required in every feature (R-7, D-108):** cross-site blocking is
  already on every route used (S-3.18; a test for the staging call from
  this screen's path is enough); settings are written only through the
  existing apply, which writes safely (S-2.33); time limits: the status
  walk and the scan are bounded (64 opens, 2,000 entries, 200 models, and
  S-19.41's limit), the page sets none of its own (S-20.4).

**Not in this part:** S-19.19 (remembered download folders: with feature
23, which writes them; decision 270); the Linux and macOS places of
S-19.11 and S-19.45 (feature 40); "Show in Explorer" for a folder.

## The milestones, in build order

Each is built test-first (tests named by spec ID, for example
`s19_18_folders_report_in_get_admin_config`), with inside tests and, where
visible from outside, conformance tests that start the built Gateway in a
temporary home with made-up model folders inside it only. Page code gets
Node unit tests first; browser specs are written by the helper and run by
the conductor (one Chrome, alarm on); they answer the routes themselves, so
no browser test ever looks at a real drive. No new code area.

### 16.44, feature 22 last part (a): the folders report
Behind the scenes.
- `GET /admin/config`'s `settings["local.scan_dirs"]` gains `folders`: one
  row per folder in effect, `[local] scan_dirs` first then `--scan-dir`,
  `{path (as written), subfolders, source ("file" or "command_line"),
  status, models}`; `status` worked out at each call with the existing
  walk; `models` the scan-folder models whose file is inside the folder
  (an Ollama tag by its blob), named as the library names them (location
  codes for a caller with the key, S-3.9, S-3.11).
- The route's description and example updated; `cargo xtask docs`.
- Tests: inside `s19_18_each_status_in_the_report`,
  `s19_18_models_matched_to_their_folder`,
  `s19_18_key_callers_get_location_codes`; outside
  `s19_18_s2_6_folders_report_in_get_admin_config` (a folder with models,
  a missing one, a `--scan-dir` one).
- not-yet-built.txt: S-19.18 and S-2.6 lose their `folders` parts.

### 16.45, feature 22 last part (b): changes take effect at apply
Behind the scenes.
- First a test that shows which S-19.16 steps a staged edit runs today.
- Staging: steps 5, 6, 9, 10 for each folder the edit adds or changes
  against `gateway.toml` on disk (a saved folder that is missing now is
  kept); the 422 with `local.scan_dirs (<folder>): <message>` among the
  problems; the same folder twice (case ignored on Windows) listed once.
- `local.scan_dirs` leaves `NOT_YET_LIVE`: its entry's `applies` is
  `apply`; at apply the library takes the new folders (with the
  `--scan-dir` ones kept), finds a new folder's models at once, and drops a
  removed folder's models, unloading a loaded one once it answers nothing
  (the existing removed-model path); no file in any folder is touched.
- Tests: inside `s19_16_staged_disk_steps_only_for_added_or_changed`,
  `s19_16_saved_missing_folder_is_kept_when_staging_others`,
  `s19_15_apply_adds_and_drops_scan_folder_models`,
  `s19_15_removed_folder_model_unloaded_once_idle`; outside
  `s19_15_stage_and_apply_a_scan_folder_without_restart`,
  `s19_16_staged_missing_folder_is_422` (the `Untouched` check on every
  folder).
- not-yet-built.txt: S-19.15, S-19.16 and S-19.2 lose their staged-edit
  and apply parts.

### 16.46, feature 22 last part (c): the Model folders screen
- A service for "stage the whole settings" (S-20.21): read
  `GET /admin/config-pending` (its `config` when something is staged, else
  `GET /admin/config`'s), change only `local.scan_dirs`, send the whole
  document to `PUT /admin/config?revision=…`; saved keys stay `"***"`; on
  412 read again and show S-20.21's words; other refusals as red notices
  with the Gateway's message (decision 526). After each staging the
  changes bar is asked again.
- The screen `web/src/screens/model-folders/` (address `#/model-folders`,
  title "Model folders", back to `#/local`, both modes; the rail lights
  Local); the "📁 Model folders" button on Local's top row before "＋ Add a
  model".
- The card: rows from the staged (or saved) list, each matched with the
  report's row in effect for its status and count, else "Not applied yet"
  and "—" (decision 524); "include subfolders"; Remove; `--scan-dir` rows
  "For this run only (--scan-dir)" with no Remove and the switch greyed;
  "Type a folder path" with Add; "Suggested:" chips from
  `GET /admin/folders/suggested`, leaving out folders already listed,
  "No suggestions." when none.
- Node tests first: `s20_41_rows_matched_with_folders_in_effect`,
  `s20_41_not_applied_yet_for_a_staged_folder`,
  `s20_41_scan_dir_rows_cannot_be_removed`,
  `s20_41_subfolders_written_as_path_and_subfolders`,
  `s20_21_staging_builds_on_what_is_staged`,
  `s20_21_stale_revision_reads_again_and_says_so`,
  `s20_41_chips_leave_out_listed_folders`.
- Browser spec for the conductor: `web/tests/model-folders.spec.ts` (both
  modes: the button and "← Back"; the list with each status; add by typing
  and by chip, then the orange bar, Review showing `local.scan_dirs`,
  Apply, the row's status; a 422 shown as its message with the typed path
  kept; Remove; a 412).

### 16.47, feature 22 last part (d): the folder window, and the build to try
- Browse… opens "Choose a folder" at the home folder (`GET /admin/folders`
  with an empty path): the current path, "← Up" (to `parent`), the
  subfolders (click to go in), "Show hidden folders" (asks again with
  `show_hidden=1`), "Use this folder" (stages it, as typing does), Cancel.
  At the top (no `parent`) "← Up" shows "This PC": the answer's
  `suggestions` as the places to start from (decision 527), where "Use this
  folder" is greyed. A refusal (403 `folder_not_browsable`, 404) shows its
  message in the window and stays where it was (decision 528).
- Node tests first: `s20_41_window_opens_at_home`,
  `s20_41_up_at_the_top_shows_the_places`,
  `s20_41_show_hidden_asks_again`, `s20_41_refusal_stays_in_place`.
- Browser spec: `web/tests/model-folders.spec.ts` gains the window
  (go in, up, This PC, show hidden, use this folder, a refusal).
- not-yet-built.txt: S-20.41 goes.
- The release build for you to try.

### 16.48, feature 22 last part (e): slow folders (after question 1)
- S-19.41: each scan folder's look (the library's scan and the status
  walk) gets the time limit you choose; past it the folder is given up,
  its status is `slow`, and the library still answers within its 10
  seconds; each folder's last status (and its models) is kept between
  looks.
- The screen shows `slow` as an amber "Slow" pill (decision 529).
- Tests: inside `s19_41_a_slow_folder_is_given_up_and_reported_slow` (a
  stand-in reader that blocks), `s19_41_last_status_kept_between_scans`;
  Node `s20_41_slow_pill`.
- not-yet-built.txt: S-19.41 goes.

## Decisions proposed (numbered after 38b's, decision 522)

523. **The screen's address is `#/model-folders`**, title "Model folders",
     "← Back" to `#/local`, in a browser and in Workshop's panel; the rail
     lights Local while it shows (as Discover does). S-20.7 names no
     address for it; SPEC-QUESTIONS.md row 46 already asks the spec side.
524. **"Not applied yet":** a row of the staged list whose folder (letter
     case ignored on Windows) is not among the report's folders in effect
     shows "Not applied yet" and "—"; a folder in effect whose
     "include subfolders" was changed keeps its status until Apply.
525. **How a folder is written when staged:** plain text without
     subfolders, `{ path, subfolders = true }` with them; other folders
     are sent back exactly as they were written.
526. **A refused change** shows the Gateway's message as a red notice (S-20.6)
     and, when the refusal lists its problems, each problem's message too
     (S-19.16's sentence is in a problem); a typed path stays in the box.
527. **"This PC" in the folder window** lists the folder answer's own
     `suggestions` (home folder, drives, Hugging Face cache, scan folders,
     other apps' folders); the window opens at the home folder, where the
     route starts.
528. **A refusal in the folder window** shows its message inside the window
     and stays on the folder shown before.
529. **`slow` reads "Slow"** in an amber pill, beside the sketch's OK,
     Missing, No permission, Unreadable and Partly read (S-20.41 lists only
     those five; S-19.41 adds `slow`).
530. **The screen asks for its lists** when it opens, after each change,
     after Apply or Revert, and every 5 seconds while it shows (S-20.5's
     rule for lists), so an unplugged drive turns "Missing" by itself.

## Questions for the owner

1. **How long may a slow model folder take before the Gateway gives up on
   it** (S-19.41 says "too long" with no number; decision 270 left it
   open)? A sleeping or disconnected drive can hang for a long time; past
   the limit the folder shows "Slow" and the rest of the list still
   appears. *Recommendation: 5 seconds per folder*, so the model list
   still answers within its 10 seconds. Only milestone 16.48 waits for
   this; 16.44 to 16.47 can be built first.

## Things to watch (nothing to build; the spec settles them)

- **First screen to stage the whole settings:** the "stage the whole
  settings" service will be reused by feature 35's screens; it must never
  send a key other than `"***"` unless typed.
- **The status walk runs at every `GET /admin/config`** (at most 64 opens
  per folder); with the 5-second refresh this is light, but a hanging
  drive would slow the page until 16.48's limit.
- **A drive letter with no device is never touched** (22h's rule, decision
  226): such a folder reports `missing` without being opened; keep it so
  when the status joins the report.
- **Workshop's panel:** the folder routes and `/admin/config` are under
  `/admin/`, so the screen works there; folder paths are shown as written
  (S-19.18 says `config` shows them anyway).
- **`--scan-dir` folders** cannot be tried from the page; they appear only
  when the Gateway is started with that option.
- **Remembered download folders** (S-19.19) are not shown here; they come
  with feature 23.

## Later list (proposed for LATER.md)

- In the folder window: a "has models" mark on subfolders, the model files
  found in the folder, a note when the list was cut short (the route
  already sends all three).
- "Show in Explorer" for a model folder.

## How you try it (after 16.47)

1. Quit the Gateway from its tray icon. Put the new build in place the
   same way as last time. Start Workshop (or the Gateway) again, then open
   Settings from the tray icon.
2. On **Local**, click **📁 Model folders** (just left of "＋ Add a
   model"). The Model folders screen opens. "← Back" at the top takes you
   back to Local.
3. Add a folder where you keep model files, in any of three ways:
   - If you have LM Studio or Ollama models, a **Suggested** chip shows
     their folder. Click it.
   - Or click **Browse…**. A "Choose a folder" window opens at your home
     folder. Click a folder to go into it, and "← Up" to go back up. At the
     very top, "← Up" shows "This PC", with your drives and the usual
     places. Tick "Show hidden folders" to see folders whose names start
     with a dot. When you are in the right folder, click **Use this
     folder**. Cancel closes the window without changing anything.
   - Or type the folder's path in the box and click **Add**.
4. The folder shows "Not applied yet", and the orange bar appears at the
   top. Click **Review** to see the change, then **Apply**. After "Settings
   applied", the folder shows "OK" and how many models it holds.
5. Click **← Back**. The folder's models are on Local and can be loaded.
6. To undo it, click **Remove** beside the folder and press Apply again.
   Its models leave the list. Nothing inside the folder is ever moved or
   deleted.

If the window can't open a folder (a private or system folder, for
example), it says why in red inside the window and stays where it was.

## Done: 22 last part (milestone 16.44)

**What the Gateway now does.** `GET /admin/config`'s entry for
`local.scan_dirs` has `folders`, one row per scan folder in effect
(`[local] scan_dirs` first, then `--scan-dir`): `{path, subfolders, source,
status, models}` (S-19.18, S-2.6).
- `path` is the folder as written, without surrounding spaces. `source` is
  `file` or `command_line`.
- `status` is looked at again on every call: `ok`, `missing`,
  `permission_denied`, `unreadable` or `partial`.
- `models` lists the scan-folder models whose file is inside the folder (an
  Ollama tag by its blob), named the way `GET /admin/library` names them.
  With the sign-in cookie they are paths; with the key they are location
  codes (S-3.9, S-3.11). Keyless callers never reach this route.
- `folders` is always there, and empty when there are no scan folders (then
  no walk and no library scan happen).
- **A hanging drive never holds the answer up.** Each folder's walk runs on
  its own thread, and all the walks together are waited for at most 10
  seconds (the existing overall limit).
  - A folder not looked at by then reads `slow`. That is S-19.41's status,
    so no row is ever `null`. The log warns how many folders were slow.
    The answer is still 200.
  - At most one walk per folder runs at a time. While a walk from an
    earlier call still runs, the folder reads `slow` at once and no second
    walk starts, so stuck walks never pile up.
- **The same folder listed twice** (written the same way, or on Windows in
  other letters) is walked once, and both rows share its status and models.
- **Without "include subfolders"**, a model in a folder below counts only
  if the folder's own look found it, or if it lies directly in the folder.
  The folder's own look includes its caches, download records, LM Studio's
  layout one and two folders down, and Ollama's layout (S-19.17). A model
  that another scan folder's look found does not count. Each model of a
  scan folder now remembers which folder's look found it.
- If the library's model list cannot be read, the folders still appear,
  with empty `models`, and the log says why.
- The route's description, its example, `docs/openapi.json` and the page's
  generated types are updated.

**Files.**
- New: `library/disk/scan_report.rs` (+ `-tests.rs`).
- Changed:
  - `library/disk/scan.rs`: `ScanDir` keeps `written` and `source`
    (`FolderSource`).
  - `library/disk/scan_status.rs`: statuses are written as the spec's words,
    plus `slow`.
  - `library.rs`: the walks running now.
  - `library/known.rs`: `scan_folder`, the folder whose look found a model.
  - `startup/services.rs`: fills in the written text and source.
  - `settings/view/entries.rs`: `folders` on the entry.
  - `settings/view/routes.rs`.
  - `settings/examples/get_config.json`.
  - Test spots that build `ScanDir`.
  - `gateway-conformance/tests/found/scan.rs`.
- not-yet-built.txt: the S-19.18 line is gone; S-2.6 lost its `folders`
  part.

**Tests.**
- Inside: `s19_18_each_status_in_the_report`,
  `s19_18_models_matched_to_their_folder`,
  `s19_18_key_callers_get_location_codes`,
  `s19_18_folders_not_checked_in_time_are_slow` (a held stand-in walk, a
  2-second limit the trivial walk always meets),
  `s19_18_one_walk_per_folder_at_a_time` (two calls while a walk is held:
  one walk of that folder), `s19_18_the_same_folder_twice_shares_one_walk`
  and `s19_18_s19_17_subfolders_off_lists_no_model_below`. A held walk is
  released by a drop guard, also when an assertion fails.
- Outside: `s19_18_s2_6_folders_report_in_get_admin_config` (a folder with
  a model, a missing one, a `--scan-dir` one; cookie and key).

**Left.**
- 16.45: changes take effect at apply.
- 16.46 and 16.47: the screen and the folder window.
- 16.48 (S-19.41, after question 1): the limit for each folder, keeping
  each folder's last status between looks, and the "Slow" pill. Until then
  `slow` is used only for the overall 10 seconds and for a folder whose
  earlier walk still runs. S-19.41 stays in not-yet-built.txt.

## Done: 22 last part (milestone 16.45)

**What the Gateway now does.** A change to the model folders (`[local]
scan_dirs`) takes effect at Apply, with no restart (S-19.15, S-2.9, S-2.23),
and a folder an edit adds is checked on disk when it is staged (S-19.16).
- **Staging.** S-19.16 steps 5, 6, 9 and 10 run for each folder the edit
  adds or changes compared with `gateway.toml` on disk. Folders are compared
  by where they lead, letter case ignored on Windows. A refusal is 422
  `config_write_rejected` with `local.scan_dirs (<folder>): <message>` among
  its problems, pointing at the folder in the document.
  - A saved folder that is missing now (an unplugged drive) is kept and not
    looked at again.
  - Changing only "include subfolders" is no change (decision accepted).
  - A folder written twice is looked at once, and its problem is said
    once. The file keeps both entries as sent (decision accepted).
  - Apply's recheck runs the same steps against the disk as it is then.
- **A slow drive never holds an edit up.** Each new folder is looked at on
  its own thread, all of them waited for at most 10 seconds in all (less
  when the request stops waiting sooner). A folder not answered by then is
  refused as "Path is not readable", and the log says it did not answer in
  time (decision accepted). While a look at a folder from an earlier edit
  still runs, it is refused at once and no second look starts.
- **At Apply.** `local.scan_dirs` is no longer on the restart-only list:
  its `applies` is `apply` in `GET /admin/config`, in the review and in the
  schema (`docs/config.schema.json`). Applying gives `reloaded` true and
  `restart_required` false.
  - The library takes the new folders, with the `--scan-dir` folders kept
    after them for the whole run (also one the file named too, so it stays
    when the file drops it). It looks at the disk at once: a new folder's
    models appear, a removed folder's models leave the lists.
  - A removed folder's model that is loaded is unloaded as soon as it
    answers nothing (S-19.2). Until then it stays listed and ready, and the
    library looks again each time the models' requests change, without
    anyone asking.
  - `GET /admin/config`'s value and `folders` show the new folders.
  - No file in any folder is touched.

**Files.**
- New: `settings/stage/scan_disk.rs` (+ `-tests.rs`),
  `library/disk/scan_live.rs` (+ `-tests.rs`),
  `gateway-conformance/tests/found/scan_apply.rs`.
- Changed:
  - `library/disk/scan.rs`: `checked_on_disk` split so the disk steps can
    run on a thread (`checked_against`); same behaviour.
  - `settings/scan_dirs.rs`: the accepted folders with their place in the
    list; step 3's words for a file folder.
  - `settings/protected.rs`: the system folders list readable.
  - `settings/stage.rs`: the disk steps in every check.
  - `settings/live.rs`: `local.scan_dirs` off `NOT_YET_LIVE`.
  - `settings/apply/effects.rs`, `settings/apply/routes.rs`: the library's
    folders replaced and looked at again.
  - `settings/view.rs`: the report worked out with the folders in use.
  - `library.rs`, `library/disk.rs`, `library/browse.rs`,
    `library/caches/clear.rs`, `library/remove.rs`: the folders in effect
    read at each look.
  - `startup/services.rs`, `startup.rs`.
  - `gateway-conformance/tests/models/applied.rs`: the restart test now
    stages `server.lan_port`.
  - `docs/config.schema.json` (`cargo xtask docs`), PLAN-38B.md's note.
- not-yet-built.txt: the S-19.15 and S-19.16 lines are gone (the page is
  S-20.41's); S-2.9, S-19.2, S-2.19 and S-2.23 are shorter.

**Tests.**
- Inside: `s19_16_staged_disk_steps_only_for_added_or_changed`,
  `s19_16_saved_missing_folder_is_kept_when_staging_others`,
  `s19_16_staged_disk_steps_are_bounded_on_a_slow_drive` (a held stand-in
  check), `s19_15_apply_adds_and_drops_scan_folder_models`,
  `s19_15_s1_5_a_scan_dir_folder_also_in_the_file_stays_when_the_file_drops_it`,
  `s19_15_removed_folder_model_unloaded_once_idle`,
  `s2_9_s19_15_scan_folders_take_effect_at_apply`.
- Outside: `s19_15_stage_and_apply_a_scan_folder_without_restart`,
  `s19_16_staged_missing_folder_is_422` (`Untouched` on every folder).

**Left.**
- 16.46 and 16.47: the screen and the folder window.
- 16.48 (S-19.41, after question 1): each folder's own time limit for the
  library's look and the status walk. Until then a hanging drive can still
  slow the library's own scan (not staging, which is bounded here).

## Done: 22 last part (milestone 16.46)

**What the Gateway's page now does.** Local has a "📁 Model folders" button
before "＋ Add a model". It opens the Model folders screen (`#/model-folders`,
"Model folders" in the title bar, "← Back" to Local, Local lit in the rail),
in a browser and in Workshop's panel (S-20.41, decision 523).
- **The card, as the approved sketch draws it.** Its title and note, then one
  row per folder: the path as written, the status in words (OK, Missing, No
  permission, Unreadable, Partly read), "<n> models", "include subfolders" and
  Remove.
  - The rows are the staged folders, or the saved ones when nothing is
    staged. Each is matched with the folder in effect (spaces ignored, and
    letter case for a Windows path).
  - A folder not in effect yet shows "Not applied yet" and "—" (decision 524).
  - A folder whose "include subfolders" changed keeps its status until Apply.
  - `--scan-dir` folders come last with "For this run only (--scan-dir)", no
    Remove, and the switch greyed.
  - "Type a folder path" with Add (Enter works too). It is no `<form>`:
    Workshop's frame is sandboxed without forms, so a form never submits
    there (`add-box.ts`).
  - "Suggested:" chips leave out folders already listed, and say "No
    suggestions." when none are left.
  - Every value is set as text.
- **Every change is staged** through the page's first "stage the whole
  settings" service (`services/stage-settings.ts`, S-20.21):
  - It reads `GET /admin/config-pending` and builds on its `config` when
    something is staged, else on `GET /admin/config`'s.
  - It sends the whole document to `PUT /admin/config`, always with the
    revision of the first read (`GET /admin/config-pending`). So an edit
    someone stages between the two reads is refused (412), never overwritten.
  - Only the `local.scan_dirs` value is rewritten. The rest goes back as the
    very text the Gateway sent, byte for byte: saved keys `"***"`, `${NAME}`
    references, hidden header values, `1.0`, and integers past 2^53 (unit
    tests for each).
  - A folder is written as plain text, or as `{ path, subfolders = true }`
    with "include subfolders" (decision 525). Removing the last folder sends
    `scan_dirs = []`.
  - After a staging, the changes bar and the folders are asked again.
- **When something goes wrong:**
  - A refusal shows its message and each problem's message as red notices,
    and the typed path stays in the box (decision 526).
  - A 412 reads the settings again and shows S-20.21's words.
  - A folder already listed stages nothing and clears the box; an empty box
    does nothing.
  - One change at a time.
- **When it is asked again.** The folders are asked when the screen opens,
  after each change, after Apply or Revert, and every 5 seconds while it
  shows (decision 530). The suggestions are asked once, when the screen opens.
- A status the page doesn't know (such as `slow`, until 16.48) shows the
  Gateway's word in a grey pill.

**Files.**
- New:
  - `web/src/services/stage-settings.ts`, `web/src/services/scan-folders.ts`
    (each with its `.test.ts`).
  - `web/src/screens/model-folders/`: `register.ts`, `edits.ts`, `view.ts`,
    `controller.ts`, `add-box.ts`, `draw.ts`, `model-folders.css`, and the
    `.test.ts` files for edits, view, controller and add-box.
  - `web/tests/model-folders.spec.ts`.
- Changed: `web/src/screens/local/draw.ts` and `local.css` (the button),
  `web/dist/` (rebuilt).
- not-yet-built.txt:
  - S-20.41 is now "partly built: Browse… and its folder window" (its browser
    spec names the ID).
  - S-20.21 keeps only the profile switch's restart notice.

**Tests.** 36 Node tests: `s20_41_*` and `s20_21_*` in the six new test files.
The browser spec `model-folders.spec.ts` has two tests (a browser, Workshop's
panel). It is written, not run.

**Left.**
- 16.47: Browse… and the folder window.
- 16.48: slow folders and the "Slow" pill.

## Done: 22 last part (milestone 16.47)

**What the Gateway's page now does.** On the Model folders screen,
**Browse…** sits after Add and opens the folder window, as the approved
sketches draw it (S-20.41, S-19.21 to S-19.23). That finishes S-20.41.
- **"Choose a folder"** covers the page. Below the title: the folder shown,
  a list of "← Up" and each subfolder ("No folders here" when there are
  none), "Show hidden folders", "Use this folder" and Cancel.
- **Where it opens.** At the home folder: `GET /admin/folders` with an empty
  path (decision 527).
- **Moving around.** Click a subfolder to go in. Its path is the folder's
  path plus the same kind of slash that path already uses. "← Up" goes to
  the folder above. At the top (the answer has no folder above), "← Up"
  shows "This PC": the answer's own suggestions, with nothing asked.
  "Use this folder" is greyed there.
- **"Show hidden folders"** asks the same folder again with `show_hidden=1`,
  and keeps doing so for the next folders.
- **A failure shows inside the window**, which stays on the folder it showed
  (decision 528): a refusal (403 `folder_not_browsable`, 404, 400, 500) as
  the Gateway's message. Every other failure is said in S-20.6's words: no
  answer, an answer the page can't read, a bare 403, a 401 (the conductor's
  change to decision 2). So nothing is hidden behind the window. The banner
  and the sign-out still happen as everywhere. When the box was just
  ticked and the ask failed, it goes back.
- **Only the newest answer counts.** "Use this folder" is greyed while a
  folder is being asked, so it never takes the folder being left.
- **"Use this folder"** stages the folder the way a chip does, then closes
  the window once the Gateway has answered, whatever the answer (decision 1,
  accepted). A refusal then shows as red notices on the card. Cancel closes
  the window and stages nothing. Leaving the screen closes it too.
- **No form, and every value set as text.** Workshop's frame is sandboxed
  without forms. A folder name with markup shows as plain text.
- **New in the page's core:** `readHere` in `core/api.ts` reads an answer as
  S-20.6 says, but gives a failure's words to the caller instead of showing
  a red notice. The existing reading uses the same code, so nothing else
  changed.
- No Rust change: the folder route is 22h's, with its access rule (this
  computer, with the key or the sign-in cookie) and the cross-site check
  already tested.

**Files.**
- New:
  - `web/src/services/folder-browser.ts`
  - `web/src/screens/model-folders/folder-window.ts` (the logic)
  - `web/src/screens/model-folders/folder-window-draw.ts` (the drawing)
  - their `.test.ts` files
- Changed:
  - `web/src/core/api.ts` (`readHere`) and `api.test.ts`
  - `web/src/screens/model-folders/draw.ts` (Browse…) and
    `model-folders.css` (the window)
  - `web/tests/model-folders.spec.ts`
  - `web/dist/` (rebuilt)
- not-yet-built.txt: the S-20.41 line is gone.

**Tests.** 19 new Node tests:
- the window's logic: `s20_41_window_opens_at_home`,
  `s20_41_up_at_the_top_shows_the_places`, `s20_41_show_hidden_asks_again`,
  `s20_41_refusal_stays_in_place`,
  `s20_41_s20_6_a_failure_shows_in_the_window_and_stays_in_place`, and seven
  more;
- the drawing: two jsdom tests;
- the service: four tests;
- `readHere`: one test.

The browser spec `model-folders.spec.ts` (both modes) now walks the window
too: home, "← Up" to This PC, a drive, a 403 and an unreadable answer shown
inside the window with no red notice, show hidden, Cancel, and Use this
folder giving "Not applied yet". It is written, not run.

**Left.**
- 16.48: slow folders and the "Slow" pill (after question 1).
- The release build for the owner to try.

**Added to 16.48 (decision 532):** Settings > API gets "Expand all" and "Collapse all" beside the filter box on both tabs; the Settings reference's section cards become collapsible like the route groups.

**Also added to 16.48 (decision 533):** API moves out of Settings to its own left-menu item between Logs and Settings (Local, Remote, Profiles, Logs, API, Settings); `/docs` keeps working; the tests that list Settings' sections (caches.spec.ts, llama-cpp.spec.ts, api-docs.spec.ts, docs-page.spec.ts) follow.

## Done: 16.48 (feature 22 last part e, with decisions 532 and 533)

**What the Gateway now does.**
- **Slow model folders (S-19.41, decision 531).** Each model folder's look
  gets 5 seconds. All folders are looked at together, each on a thread of
  its own, so the model list still answers well within its 10 seconds.
  - A folder not done in time is given up. It keeps the models its last
    finished look found (none before the first), so they stay listed and
    loaded, and it reads `slow` until a look of it ends. The look given up
    keeps running; when it ends, what it found counts from then on.
  - One look per folder at a time: while one still runs, the next listing
    waits for that one instead of starting another.
  - The folders' report in `GET /admin/config`: a folder whose last look
    was given up reads `slow` (with those kept models) and is not walked.
    Each status walk now also gets 5 seconds, inside the 10 seconds overall
    (16.44's one walk per folder kept).
  - The Model folders screen shows `slow` as an amber "Slow" pill
    (decision 529), its models still counted.
- **API is its own rail item (decision 533).** The rail is Local, Remote,
  API, Settings (Profiles and Logs come later), in a menu order each screen
  gives (Local 10, Remote 20, Profiles 30, Logs 40, API 50, Settings 60).
  API is at `#/api`, titled "API", with the `{}` mark of the Try it sketch.
  Settings lists System and Engines only. `/docs` shows the same view as
  before. Workshop's panel shows the one line as before. The old address
  `#/settings/api` is not kept: it opens Local, like any unknown address.
- **Expand all and Collapse all (decision 532)** beside the filter box on
  both tabs, in the page's plain button look, where the Try it sketch puts
  them. Collapse all also closes an opened route, as that sketch does.
  Both are greyed when there is nothing for them to do, and while
  filtering (everything is open then anyway).
- **The Settings reference's cards open and close** by their heads, like
  the route groups: the first open at the start, every one open while
  filtering. What was opened is kept when switching tabs.

**Files.**
- Rust: new `crates/gateway/src/library/disk/scan_looks.rs` (and its
  tests); `scan.rs` (one folder's look split out), `scan_report.rs`,
  `disk.rs`.
- Page: `web/src/parts/api/` moved to `web/src/screens/api/` (a screen now;
  the page's check allows a screen only there). Its drawing is split into
  `draw.ts` and `draw-view.ts` (new, with a jsdom test). `core/registry.ts`
  (menu order, screens on `/docs`), `core/frame.ts`, `core/docs.ts`, the
  rail screens' `register.ts`, `screens/model-folders/view.ts`, comments in
  `services/` and `core/api.ts`; `web/dist/` rebuilt.
- Browser specs (written, not run): `api-docs.spec.ts`, `docs-page.spec.ts`,
  `frame.spec.ts`, `remote.spec.ts`, `caches.spec.ts`, `llama-cpp.spec.ts`,
  `model-folders.spec.ts`.
- not-yet-built.txt: the S-19.41 line is gone.

**Tests.** Rust: `s19_41_a_slow_folder_is_given_up_and_reported_slow`,
`s19_41_last_status_kept_between_scans`,
`s19_41_the_status_walk_has_the_folder_limit` (stand-in looks and walks
held by the test). Node: `s20_41_slow_pill`; three new controller tests
(the cards, Expand/Collapse all on each tab); two jsdom tests in
`draw-view.test.ts`; the rail order in `registry.test.ts`; the API screen
on `/docs` in `docs-page.test.ts`. No outside test for S-19.41: a hanging
drive can't be made from outside the Gateway.

**Left.** Run the seven browser specs above.
