# Plan for feature 37a: the admin API's core

Written 2026-11-23 (sprint 13, milestone 13.8) by a build helper.
ROADMAP-MENU.md feature 37; ROADMAP-ORDER.md "online models", split 37a:
E-1.1 to E-1.8, E-1.11, E-1.12, E-1.15, E-1.16, E-1.19, E-1.21, E-1.22 and
the log-level half of E-1.23. Spec read at `gateway-spec@4a7197d`:
ENHANCEMENTS.md section 1, SPEC.md S-2.6 to S-2.10, S-3.4 (the
this-computer-only list), S-20.22 (the page sends `?revision=`);
COMPATIBILITY.md C-7.1, C-7.3, C-8.2, C-8.4, C-8.5, C-11.1, C-12.5;
DECISIONS.md D-83 (questions 37, 39, 41, 42), D-93.

## In short (for the owner)

- **Today** (after feature 26) a settings change is staged, reviewed and
  applied as one whole file. Two editors (the page, a program, later an
  agent) can still overwrite each other without knowing.
- **Feature 37a adds**, behind the scenes: a **revision** (a short text
  that changes whenever the settings or the staged change change), so a
  change made from an old read is refused instead of overwriting someone
  else's; **dry runs** ("what would this change do?"); refusals that list
  **every problem with the field it is about**; **who staged each change**;
  a **change log**; **export and import** of the whole settings; and
  separate routes for each settings section, each local model, each alias
  and each profile. Also the **log level** as a setting.
- **Seven parts** (37a-a to 37a-g), one helper session each.
- **The page:** nothing changes on it. The page starts sending the revision
  with 34a (S-20.22).
- **Waiting for you:** nothing. The one question (the code for "the file
  was edited by hand since staging") was settled by the conductor: the
  spec's 409 `config_file_changed`.

## 1. What exists and what 37a adds

**Exists (feature 26):** `GET /admin/config` (S-2.6), `PUT /admin/config`
(S-2.7), `GET /admin/config-pending` and `-dirty` (S-2.8),
`POST /admin/config-apply` (S-2.9), `POST /admin/config-revert` (S-2.10);
the one edit lock (`settings/lock.rs`); the record of which `gateway.toml`
an edit was made from (`gateway.toml.next.base`, 13.5/13.6), which already
refuses an apply after a hand edit (as 422 `config_changed_since_staging`);
comments and layout kept at apply (E-1.22, done in 26e).
**Out of 37a:** online models, connections, secrets, the cloud sheet's
address (E-1.9, E-1.10, E-1.14, rest of E-1.23: with 29); speech models
(E-1.13: 32); scoped keys and the 403 of E-1.16/E-1.18 (E-1.17, E-1.18:
27); capabilities and the agent fields (E-1.20, E-3: 39); `needs_secret`
is always false until connections exist (29).

## 2. The parts, in build order

Every part: tests first, named with the ID; new routes this computer only
with the key or the cookie (S-3.4 lists `/admin/settings*`,
`/admin/local-models*`, `/admin/aliases*`, `/admin/profiles/{name}`,
`/admin/config-log`), the cross-site check (S-3.18), body limits and time
limits; each route gets a description and an example, and `cargo xtask
docs` refreshes `docs/openapi.json` and the page's types. Writes run under
the one edit lock; the revision is checked inside it. Outside tests go in
`gateway-conformance/tests/config/` (one module per part).

### 37a-a. Revisions and revision checks (first)
- **IDs:** E-1.1, E-1.2, E-1.16's revision half.
- **The revision (conductor's decision):** 32 hex characters: a digest of a
  value picked fresh at each start (E-1.1: it changes at every start) and
  the bytes of `gateway.toml`, `gateway.toml.next`, its record, the staged
  keys file and the saved-keys file (each "absent" when missing). So
  staging, a revert that deletes something, an apply and a hand edit all
  move it, seen at once on the next configuration route; loads, downloads
  and profile switches (which write `gateway.state.toml`) do not.
- **Reads:** `GET /admin/config`, `config-pending`, `config-dirty` answer
  `ETag: "<revision>"` and a top-level `revision`; `GET /admin/profiles`
  only the ETag (its body is C-7.1's).
- **Writes:** `PUT /admin/config` and `POST /admin/config-apply` need
  `If-Match: "<rev>"` (quotes optional) or `?revision=`; both sent must
  agree (else 400 `malformed_request`); `If-Match: *` counts as none. None:
  428 `config_revision_required`; not current: 412 `config_revision_stale`
  with `error.revision`. The revert needs none but is checked when one is
  sent. Each answers with the new `revision`. Nothing staged, applied or
  reverted on a refusal.
- **Files:** new `settings/revision.rs` (the digest, reading the revision
  from a request, the refusals); changed `stage/routes.rs`,
  `apply/routes.rs`, `view/routes.rs`, `settings/routes.rs`,
  `http/error.rs` (an extra envelope field), the examples.

### 37a-b. Structured errors (E-1.5)
- Problems carry the setting they are about (section and key, or entry
  kind, name or id and field); `error.errors` lists `{pointer, message,
  hint}` with the pointer into the body as sent (`/config/local/...`,
  entries by their index in the sent list). A problem no check can tie to
  a field gets pointer `""` (conductor's decision); `hint` is null unless a
  check knows one. `error.message` stays S-2.4's joined message. Applies
  to 400 and 422 of the config routes and every 4xx of section 1.
- Files: `settings/problem.rs`; the checks (`rules.rs`, `values.rs`,
  `schema.rs`, `keys.rs`, `stage/refusals.rs`) return it. Large but inside
  `settings/`.

### 37a-c. Dry runs and the change set (E-1.4, E-1.15, E-1.3)
- `?dry_run=true` on every staging write: every check, nothing written,
  the revision unchanged, nothing logged; answers `{dry_run, revision,
  changes, restart_required}` as the review would after the write (the
  review rows computed from text in memory). **Note from 37a-a:** the
  routes refuse a missing revision (428) before reading the body; that
  early check must skip `?dry_run=true`, which needs no revision (E-1.2,
  E-1.4) but is checked when it carries one.
- `GET /admin/config-pending` gains `revision`, `file_changed_since_staged`
  and per row `staged_by` (`{kind: page|gateway_key, name, via:
  admin_api}`), `restart_required`, `needs_secret`. Who staged each row is
  kept in a staged side file (new rows and changed rows take the caller;
  others keep theirs), deleted with the staged edit.
- **E-1.3 (settled by the conductor):** the apply after a hand edit answers
  the spec's 409 `config_file_changed` with its message, replacing 13.5's
  422 `config_changed_since_staging`.

### 37a-d. The change log, export and import (E-1.19, E-1.21)
- `<home>/.runvil/config-log.jsonl`, appended, newest 1,000 kept (written
  through the safe writer when trimmed; the safeguard lists it); entries for
  stage, revert, apply and `file_changed` (key actions come with 27).
  A log that cannot be written only warns. Hand edits are noticed at start
  and on any configuration route: each entry stores the digest of
  `gateway.toml` after it, and the newest entry's is compared (conductor's
  decision). `GET /admin/config-log?limit=` (1 to 1000, default 100).
- `PUT /admin/config?import=true`: `"***"` with no key here is staged
  without a value (`secrets_missing`); hand-edit-only settings that differ
  are kept from disk (`kept_from_disk`).

### 37a-e. Shared rules, settings sections, the log level (E-1.6, E-1.7, E-1.23 part)
- One engine for the resource routes: change on top of the staged edit or
  the file, stage as `PUT /admin/config` does, JSON Merge Patch for
  `PATCH`, `pending` and `running`, secret fields as `{status, hint}`,
  answers `{staged, revision, <item>}`.
- `/admin/settings/{section}` (`server`, `timeouts`, `local`, `downloads`,
  `hf`, `ui`, `stt`, `tools.web_search`); 404 `settings_section_not_found`.
- `[server] log_level` (`error` to `trace`, default `info`), shown with
  `source: "environment"`, `changeable: false` while `RUST_LOG` is set (422
  `set_by_environment`); takes effect at apply through a reloadable filter
  (`tracing-subscriber`'s own, no new library).

### 37a-f. Local model entries (E-1.8)
- `/admin/local-models` (list, `POST`, and `?name=` for one); a new entry
  for a model found on disk gets S-2.7's three defaults; `DELETE` also
  removes the name from profiles and aliases; 409 `local_model_exists`,
  404 `local_model_not_found`.

### 37a-g. Aliases and profiles (E-1.11, E-1.12)
- `/admin/aliases` and `/admin/aliases/{name}` (409 `alias_exists`, 404
  `alias_not_found`); `POST /admin/profiles`, `/admin/profiles/{name}` (409
  `profile_exists`, 404 `profile_not_found`). `GET /admin/profiles` and
  `POST /admin/switch-profile` stay exactly the contract's.

## 3. The page

Nothing in 37a. The "changes not applied" bar and the page sending
`?revision=` (S-20.21, S-20.22) are 34a's, sketch first. The page's
generated types grow with the new answers (split inside `web/` by the
generator if needed).

## 4. Compatibility check

Workshop only forwards `/admin/` calls (C-8.4); COMPATIBILITY.md lists no
Workshop code that stages or applies by itself, and the page does not call
the write routes yet, so requiring a revision breaks nothing. `?revision=`
travels in the path's query through Workshop's proxy (C-8.2's bridge carries
the path with its query). `POST /admin/switch-profile` needs no revision
(E-1.2) and is unchanged (C-7.3); `GET /admin/profiles` keeps C-7.1's body
and gains only a header. Error answers keep C-11.1's envelope with extra
fields. **No hard stop.**

## 5. Questions

- **Settled by the conductor (2026-11-23):** the apply after a hand edit
  follows E-1.3 (409 `config_file_changed`), in 37a-c. The revision rule,
  the empty pointer and the change log's digest are the conductor's
  decisions (above).
- **Code organization:** all inside existing areas (`settings/`, `log/`,
  `http/`); no new top-level area, no code moved between areas.

## 6. Safety

- Tests use temp homes only; `config-log.jsonl` lands there, and the
  safeguard (R-41.3) refuses it anywhere else.
- No secret in any revision, dry run, change-set row or log entry: secrets
  only as `"***"` or null; tests search for a marker key (as 26d).
- Settings files are written only through the safe writer (S-2.33).

## 7. The 500-line limit

Near the limit: `settings.rs` 493, `stage/routes.rs` 420, `stage.rs` 390.
New code goes in new files (`settings/revision.rs`, `settings/problem.rs`,
`settings/change_log.rs`, `settings/resources/`); route files split inside
their folders when needed.

## Done: 37a-a (milestone 13.8)

Feature 37a, part 37a-a. Built 2026-11-23 (sprint 13) by a build helper;
not yet reviewed.

- **What the Gateway now does.** The settings have a revision (E-1.1): 32
  hex characters, a digest of a value picked at each start and the bytes
  of `gateway.toml`, the staged file,
  its record, the staged keys and the saved keys. Staging, a revert that
  deletes something, an apply, a hand edit (seen by the next read) and a
  restart all move it; a profile switch does not. `GET /admin/config`,
  `config-pending` and `config-dirty` give it in `ETag` and a `revision`
  field; `GET /admin/profiles` only in `ETag` (C-7.1's body unchanged).
- **Writes (E-1.2):** `PUT /admin/config` and `POST /admin/config-apply`
  need the revision (`If-Match`, quotes optional, or `?revision=`): none
  (or `If-Match: *`) is 428 `config_revision_required`, a stale one 412
  `config_revision_stale` with `error.revision`, the two disagreeing 400
  `malformed_request`. The revert needs none but checks one sent (before
  cancelling an apply, and again under the lock). Checked under the edit
  lock; each write answers the new `revision`. A missing revision is
  refused before the body is read.
- **Tests:** 10 inside (`settings/revision-tests.rs`, seen failing first
  against a stub), 6 outside (`gateway-conformance/tests/config/revisions.rs`,
  written with the routes). Existing outside tests now send the revision
  and strip it from whole-answer comparisons (helpers in
  `config/revisions.rs`, which keeps `config/staging.rs` under 500 lines);
  the docs test that took every header for a secret now leaves out
  `If-Match`.
- **Checks:** clippy (all targets, and release), fmt, doc, `cargo test -p
  xtask`, the gateway crate's nextest in pieces (all pass), conformance
  `config`, `models`, `security`, `profiles` (all pass), the page's type
  check. No new library.
- **Files:** new `settings/revision.rs` and its tests; changed
  `settings.rs` (one line), `view.rs`, `view/routes.rs`, `routes.rs`,
  `stage/routes.rs`, `stage/review.rs`, `apply/routes.rs`,
  `http/error.rs` (`error.revision`), `docs-tests.rs`, six examples,
  `docs/openapi.json`,
  the page types, `not-yet-built.txt` (E-1.1, E-1.2, E-1.16 partly built),
  conformance `config.rs`, `config/staging.rs`, `config/apply.rs`,
  `models/applied.rs`.
- **Left:** 37a-b to 37a-g; the revision on the endpoint, token and
  resource routes as they are built.

### Review fixes (13.8)

1. **Reads give the revision before the content.** `GET /admin/config`,
   `config-pending` and `config-dirty` read the revision first, so a hand
   edit or an apply between the two reads leaves it stale and the next
   write is 412, never undoing the change. The reads moved into
   `view/routes.rs` `config_answer` and `stage/review.rs` `pending_now`,
   `dirty_now`, each with a test hook between the two reads (this also
   takes `stage/routes.rs` down to 473 lines). A review that clears stale
   leftover files may answer a revision that is already stale: the next
   write is then refused once (safe).
2. **Decision 391 stands:** the revision comes from the files' content and
   the start value only; the write counter added in 37a-a is gone.
   Staging the same edit again does not move it; a revert moves it by
   changing the files (back to the revision before the staging, which is
   then current again).
3. **`If-Match` lists:** any listed strong tag may match; a weak tag
   names a revision that never matches (412); `?revision=` must be among
   the listed tags (else 400). An empty `If-Match: ""` or `?revision=`
   counts as none (428 where one is needed).
4. The `?revision=` description's stray spaces are gone; docs and page
   types regenerated.
5. Outside: a hand edit between `GET /admin/config` and the `PUT` is 412,
   with nothing staged and the hand edit kept; the profile-switch check
   switches to a defined profile; staging the same edit twice keeps the
   revision.

Tests: 5 inside added (the three read-order tests seen failing first
with the old order; the list and empty-revision tests written with the
code), 1 outside added, 1 outside changed; the write-counter test removed.

## Done: 37a-b (milestone 13.9)

Feature 37a, part 37a-b. Built 2026-11-23 (sprint 13) by a build helper;
not yet reviewed.

- **What the Gateway now does.** A refused settings write lists every
  problem in `error.errors` (E-1.5): `{pointer, message, hint}`, beside the
  contract's `message`, `type` and `code` (C-11.1; nothing removed or
  renamed; Workshop reads only `error.message`). The pointer is a JSON
  Pointer into the body as sent (`/config/local/max_queue`, entries by
  their place in the list sent, `~` and `/` escaped); `""` for the
  request as a whole and for every problem of an apply (it sends no
  body). `error.message` stays S-2.4's joined message of the same
  problems. Every 4xx of `PUT /admin/config`, `config-apply` and
  `config-revert` carries the list: 400, 413, 415, 408, 428, 412, 422 (with
  one item per problem; a hand-edit refusal one per setting) and
  `config_changed_since_staging`. Hints only on `"***"` with no saved key,
  hand-edit-only settings, `set_by_environment` and `active_profile`;
  others null. The shared 401/403 and unknown-path 404/405 keep the
  plain envelope (the conductor's OK).
- **How.** New `settings/problem.rs`: `Place`, `Problem`, `Problems`
  (replaces `Vec<String>` in the checks), `Refused`. Every check names the
  place of its problem: `schema`, `rules`, `pins`, `model_edits`,
  `model_paths`, `server`, `timeouts`, `folders`, `scan_dirs`, `expand`,
  the staged keys, `star_keys`, the hand-edit and environment refusals.
  A problem said twice is kept once, with the place a copy has.
- **Split.** `stage/routes.rs`' shared answers moved to
  `stage/routes/answers.rs` (re-exported; imports unchanged).
- **Tests.** 9 inside (`problem-tests.rs`, `http/error-tests.rs`,
  `stage/errors-tests.rs`, one in `apply-tests.rs`, one docs test), 5
  outside (`gateway-conformance/tests/config/errors.rs`), written with
  the code (not seen failing first). Existing tests adjusted to the new
  types only.
- **Files.** Also `settings.rs` (499 lines), `http/error.rs`, `stage.rs`,
  `stage/secrets.rs`, `stage/refusals.rs`, `stage/routes.rs`, `apply.rs`,
  `apply/routes.rs`, `startup/config_file.rs`, `docs/openapi.json`, the
  page types (`ErrorProblem`), `not-yet-built.txt` (E-1.5 partly built;
  E-2.1 no longer waits on the list).
- **Left.** The list on routes not built yet (37a-c to 37a-g, 27, 29, 32)
  uses the same `Problems` and `ApiError::structured`.

### Review fixes (13.9)

1. Entries are named by their place as sent, never by name: the schema
   check notes where each kept entry was (`Kept`), and every later check
   maps its place back, so duplicates and entries after a dropped one
   point at the right entry; "used more than once" points at the repeat.
   Name lookup (and its trimmed match) is gone.
2. An endpoint with an empty id points at its own `id`; an S-2.20
   overlap at the `[local]` folder sent, else `hf.cache_dir`; `.env` line
   problems name no setting, so they stay `""`.
3. 401 and 403 on the settings routes list the request as a whole: a
   route signs up `lists_problems` (true on the six settings routes), and
   the gate adds the list to its key and cross-site refusals there.
   `security/cross_site.rs` now expects that list on those routes.
4. `not-yet-built.txt` names the built admin routes without the list.

Tests: 4 inside and 1 outside added (duplicates and a dropped entry, the
overlap and the 401/403 list seen failing first; stars as a key, the
`env` pointer and "no Gateway key or `.env` value in a refusal" passed at
once, the code already giving them), the pointer test rewritten.

## Done: 37a-c (milestone 13.10)

Feature 37a, part 37a-c. Built 2026-11-23 (sprint 13) by a build helper;
not yet reviewed.

- **What the Gateway now does.** `PUT /admin/config?dry_run=true` makes
  every check of the write and answers `{dry_run, revision, changes,
  restart_required}` as the review would after it, writing nothing (no
  key file either: new keys are stand-ins), with the revision unchanged
  and no log line (E-1.4). It needs no revision (the early 428 skips it)
  but checks one sent; its refusals are the write's own; `dry_run` other
  than `true`/`false` is 400. `GET /admin/config-pending` gains
  `file_changed_since_staged` and, per row, `staged_by` (`{kind:
  page|gateway_key, name: null, via: admin_api}`), `restart_required` and
  `needs_secret` (false until 29) (E-1.15). An apply after a hand edit is
  409 `config_file_changed` with E-1.3's message (decision 390).
- **Who staged what** is kept in the staged edit's record
  (`gateway.toml.next.base`): the first stager, then each path a later
  write changed, with its caller. Records as 13.6 wrote them still pair
  (decision 386); their rows say `staged_by: null`. Fixed on the way:
  staging the same edit again after two different stagings no longer
  drops the record's older pair (the revision moved; decision 392).
- **Split.** `stage.rs`' overlap and `"***"` checks moved to
  `stage/checks.rs` (under 500 lines). `settings.rs` untouched.
- **Tests.** 10 inside (`stage/dry_run-tests.rs`,
  `stage/review/by-tests.rs`, `apply/routes-tests.rs`, one in
  `apply-tests.rs` changed), 5 outside (`config/change_set.rs`) plus 2
  changed (`config/apply.rs` 409, `config/staging.rs` rows); all seen
  failing first.
- **Files.** New `stage/dry_run.rs`, `stage/review/by.rs`,
  `stage/checks.rs`; changed `stage.rs`, `stage/routes.rs`,
  `stage/review.rs`, `stage/review/rows.rs`, `stage/files.rs`,
  `stage/files/record.rs`, `store/next.rs`, `apply.rs`,
  `apply/routes.rs`, `apply/test_home.rs`, the review example,
  `docs/openapi.json`, the page types, `not-yet-built.txt` (E-1.3 gone;
  E-1.4, E-1.15, E-1.16 partly built).
- **Left.** Dry runs on the resource, endpoint and token routes as they
  are built; `needs_secret` (29); named keys and agents as `staged_by`
  (27, 39).

### Review fixes (13.10)

1. Who staged what compares paths piece by piece, an entry's label one
   piece (`local_model`, `llama-3.1-8b`, `context` is not inside
   `local_model`, `llama-3`); the record keeps each path as a list.
2. Staging over a record written before this build credits only the
   paths the new caller changed; the rest stay `staged_by: null`.
3. The stray spaces in `stage_config`'s description are gone (a docs test
   now refuses runs of spaces in any description); docs and page types
   regenerated.
4. `apply.rs`' module comment rewrapped.

Tests: 3 inside added (the dotted label, the older record, the spaces),
each seen failing first.

## Done: 37a-d (milestone 14.3)

Feature 37a, part 37a-d. Built 2026-11-23 (sprint 14) by a build helper;
not yet reviewed. Decision 412 (the six choices of the plan) followed.

- **What the Gateway now does.** Every staging write (imports included),
  revert and apply is an entry in `<home>/.runvil/config-log.jsonl` (E-1.19):
  `at`, `action`, `by` (`page` or `gateway_key`, via `admin_api`),
  `revision` after it and the change set's rows (a stage: the whole change
  set after it; a revert: what it dropped; an apply: what it applied). Keys
  only as `"***"`, references as written, never a value. Dry runs, refused
  writes and a revert or apply with nothing staged are not logged. The
  newest 1,000 are kept (trimmed through the safe writer); a damaged line is
  skipped; a log that cannot be written only warns. Each line keeps a
  digest of `gateway.toml` (never answered): a hand edit is logged once as
  `file_changed` (`by: {kind: file, name: null, via: null}`, no rows) at
  start and on the configuration routes (`GET /admin/config` and
  `config-dirty` only when no edit runs, so they never wait). With no entry
  yet nothing is compared. `GET /admin/config-log?limit=` (1 to 1000,
  default 100; else 400 with `error.errors`; an unreadable log 500
  `config_log_error`), newest first, this computer only with the key or the
  cookie. The test safeguard lists the file (R-41.3).
- **Import (E-1.21).** `PUT /admin/config?import=true` (`true`/`false`
  only) is a staging write: it needs the revision, can be a dry run, and a
  new `${NAME}` reference is refused (decision 406). A key or header sent as
  `"***"` with nothing here to keep is staged without a value and listed in
  `secrets_missing`; settings only a hand edit changes, and a model's `env`,
  that differ are kept from disk and listed in `kept_from_disk`. The answer
  (and an import's dry run) adds both lists; other writes' answers do not.
  The export is `GET /admin/config` as built: a key saved from the page
  shows as `"***"` (decision 358, SPEC-QUESTIONS.md row 23), not absent as
  E-1.21's text says.
- **Splits (inside their areas).** `startup/places.rs`' file helpers to
  `places/files.rs`; the revert's work to `stage/routes/revert.rs` (its
  route stays signed up in `stage/routes.rs`); `stage.rs`' key sealing to
  `stage/sealed.rs`.
- **Tests.** Inside: 8 in `change_log-tests.rs` (7 seen failing against a
  stub; "no entry yet" passed at once), 4 in `stage/import-tests.rs` (3 seen
  failing; the reference refusal passed at once, already built), 1 in
  `dry_run-tests.rs` (written with the code), 1 in `places-tests.rs` plus
  the place counts there and in `safeguard-tests.rs` (seen failing).
  Outside: 5 in `config/change_log.rs` (all seen failing), 4 in
  `config/import.rs` (2 seen failing; the export and reference ones passed
  at once). Changed: the route list in `http-tests.rs`;
  `config/hidden_values.rs` now lets the change log hold `"***"` and checks
  it for the markers.
- **Files.** New `settings/change_log.rs`, `change_log/routes.rs`, their
  tests, `examples/config_log.json`, `stage/import.rs`, `stage/sealed.rs`;
  changed `settings.rs`, `view.rs`, `view/routes.rs`, `lock.rs`
  (`try_hold`), `stage.rs`, `stage/routes.rs`, `stage/dry_run.rs`,
  `stage/secrets.rs`, `stage/hidden_values.rs`, `stage/refusals.rs`,
  `apply.rs`, `apply/routes.rs`, `startup/config_file.rs`,
  `startup/places.rs`, `docs/openapi.json`, the page types,
  `not-yet-built.txt` (E-1.21 gone; E-1.19 partly built; E-1.5, E-1.16
  updated).
- **Left.** Named keys' entries, `named_key` callers and the read scope
  (27); `via: mcp` (39).

### Review fixes (14.3)

1. A hand edit before the first entry is logged: with no log yet, the
   digest of `gateway.toml` at start is remembered (nothing written) and
   compared with.
2. On import, a key or header `"***"` dropped because its connection's
   address differs here is listed in `secrets_missing` too.
3. A log write that fails keeps the digest, so the next check does not
   retry; each failure is warned of once (per digest; the log unreadable
   once). A `gateway.toml` that cannot be read shows no change and is not
   recorded, so one hand edit is never logged twice.
4. The file is also held under 8 MiB (oldest entries go first); nothing
   reads more than that (`change_log/file.rs`, split from
   `change_log.rs`).
5. `GET /admin/config-log` no longer waits for the edit lock: it notices
   a hand edit only when no edit runs, as `GET /admin/config` and
   `config-dirty` do.
6. Settings kept from disk on import are left out of the reference check
   (their values, references included, come from the file on disk).
   Decision 412's export choice accepted (page-saved keys as `"***"`).

Tests: 8 inside (4 change log, the route's no-wait, 2 import, seen
failing first), 1 outside (a hand edit before any entry, written after the
fix, its inside twin seen failing).

## Done: 37a-e (milestone 14.4)

Feature 37a, part 37a-e. Built 2026-11-23 (sprint 14) by a build helper;
not yet reviewed. Decision 414 (the plan, the split into
`stage/routes/write.rs` and its four choices) followed.

- **What the Gateway now does.** `GET`, `PUT` and `PATCH
  /admin/settings/{section}` (E-1.7) for `server`, `timeouts`, `local`,
  `downloads`, `hf`, `ui`, `stt` and `tools.web_search`; any other name is
  404 `settings_section_not_found`, listing them. A read gives the revision
  (body and `ETag`) and each setting by its key, as `GET /admin/config`
  gives it (keys as `status` and `hint`), plus `staged` (the review's
  staged value; null = back to its default) when a staged edit changes
  it. A write (E-1.6) changes the staged edit, else the file, as
  `GET /admin/config` shows them (keys `"***"`, references as written),
  the hand-edit-only settings always as on disk: `PUT` replaces the
  section (a setting left out goes back to its default, a hand-edit-only
  one keeps its value), `PATCH` is a merge patch (RFC 7396, any JSON
  `Content-Type` or none). The result is staged through the same path as
  `PUT /admin/config` (now `stage/routes/write.rs`): revision (428, 412),
  `?dry_run=true`, every check, the hand-edit rule, keys, `${NAME}` only
  where already written, who staged it and the change log. A refusal's
  pointers point into the body sent (`/max_queue`); a problem elsewhere
  `""`. `?import=` is 400 there. The answer is the section as it now reads
  plus `staged` (the files). This computer only, with the key or the
  cookie; the cross-site check, body and time limits as every settings
  route.
- **The log level (E-1.23, first half).** `[server] log_level` (`error` to
  `trace`, default `info`) has its entry (applies `apply`) and decides how
  much `gateway.log` records from the start and again at each apply,
  through tracing-subscriber's own reloadable filter (its `std` feature; no
  new library). While `RUST_LOG` is set it decides instead: the entry shows
  `source: "environment"`, `changeable: false` and `value: null` (it may
  come from `.env`), and a staged change is 422 `set_by_environment` ("The
  log level is set by the environment variable RUST_LOG."); the value on
  disk sent back is accepted.
- **Tests.** Inside 15: `log-tests.rs` 2, `server-tests.rs` 1,
  `report-tests.rs` 1, `stage/environment-tests.rs` 3,
  `resources-tests.rs` 4, `resources/sections-tests.rs` 4; 12 seen failing
  first (the unknown-level problem and the pointer rewrite passed at once:
  the schema already checked it, `write.rs` was written first). Outside
  10, written with the code: `config/sections.rs` 7, `config/log_level.rs`
  3. Changed: the route list in `http-tests.rs`, the "later" list in
  `entries-tests.rs`, `security.rs`' routes that change something and
  `security/cross_site.rs`.
- **Files.** New `settings/resources.rs`, `resources/sections.rs`,
  `resources/routes.rs`, `stage/routes/write.rs` (split from
  `stage/routes.rs`), five examples, the tests above; changed `log.rs`,
  `main.rs`, `startup.rs`, `http/gate.rs`, `settings.rs`, `server.rs`,
  `view/entries.rs`, `view/report.rs`, `stage.rs`, `stage/refusals.rs`,
  `stage/review.rs`, `apply/effects.rs`, `docs/openapi.json`, the page
  types, `not-yet-built.txt` (E-1.7 gone; E-1.6, E-1.23 partly built;
  E-1.1, E-1.2, E-1.4, E-1.5 updated).
- **Left.** 37a-f and 37a-g use the same engine; access by a key's scope
  (E-1.18, 27); `cloud_models_url` (29).

### Review fixes (14.4)

1. `RUST_LOG` is read the same way at start (`main.rs`), in
   `GET /admin/config` (`view/report.rs`) and when staging
   (`stage/refusals.rs`): as the environment holds it, through one rule
   (`log::set_by_environment`): there at all, even empty or not valid text,
   it decides; the setting shows `environment` and a change is 422. The
   report's start now also takes the environment as it is (`var_os`).
2. An unreadable `RUST_LOG` is no longer quoted in `gateway.log` (it may
   come from `.env`, S-2.12): the warning says only that it is not
   understood, or could not be read (not text), and that logging is at
   `info`.
3. New test: a section write on top of a staged edit holding a new key and
   a header keeps both through their `"***"`.

Tests: 4 inside added or changed for 1 and 2 (the not-text cases in
`log-tests.rs`, `report-tests.rs` and `stage/environment-tests.rs`, the
unquoted warning; an empty `RUST_LOG` now decides), all seen failing first;
1 inside for 3 (`resources-tests.rs`), which passed at once (a test gap).

## Done: 37a-f (milestone 14.5)

Feature 37a, part 37a-f. Built 2026-11-23 (sprint 14) by a build helper;
not yet reviewed. Decision 417 followed.

- **What the Gateway now does.** `/admin/local-models` (E-1.8), this
  computer only with the key or the cookie, through the same engine as the
  settings sections (`settings/resources.rs`, `stage/routes/write.rs`):
  revision (428, 412), `?dry_run=true`, every check, the hand-edit rule,
  `${NAME}` only where already written, who staged it, the change log, and
  refusals pointing into the entry sent (`/context`; a removal's at `""`).
  - `GET` lists every entry in file order as it will be once applied
    (`env` values `"***"`), each with `pending` (`added`, `changed`,
    `removed` or null) against what runs; an entry the staged edit removes
    comes last as `removed`. `?name=` answers one entry with `running` (as
    in effect now, or null); a removed one can still be read; no such
    entry 404 `local_model_not_found`. Revision in the body and `ETag`.
  - `POST` (201; its dry run 200) adds an entry at the end; a name any
    model entry (`[[local_model]]`, `[[model]]`, `[[stt_model]]`) already
    has, exactly, is 409 `local_model_exists`; `?name=` on it is 400. A
    model found on disk with no entry, named exactly, gets `context =
    32768`, `cache_type_k`/`cache_type_v = "q8_0"` unless sent and its
    `source` (`org/repo:QUANT` or its file) when none is (not an Ollama
    tag). The disk lookup is the new `Library::on_disk` in
    `library/target.rs`.
  - `PUT` replaces one entry (a left-out `env` is kept), `PATCH` merges a
    patch into it; a body `name` other than `?name=` is 400 (pointer
    `/name`); a missing `?name=` 400; no such entry (a removed one too) 404.
  - `DELETE` answers `{staged, revision, removed: {local_model, profiles,
    aliases}}`: the name taken out of every profile's `models` and every
    alias whose `model`, spaces trimmed, is exactly it; a list of entries
    left empty goes from the file. Files are never deleted.
  - 409 and 404 are decided under the edit lock, on the settings then.
- **Tests.** Inside 7: `resources/local_models-tests.rs` 6 and one in
  `library/target-tests.rs`, all seen failing first against stubs.
  Outside 5 (`config/local_models.rs`), written with the routes. Changed:
  the route list in `http-tests.rs`; `security.rs`' routes that change
  something and `security/cross_site.rs`; conformance `docs.rs`' route
  check now reads a path that serves every method (this one) instead of
  expecting a 405.
- **Files.** New `settings/resources/local_models.rs`,
  `local_models/routes.rs` with `routes/answers.rs` and `routes/write.rs`
  (split inside the area to stay under 500 lines), nine examples; changed
  `resources.rs`, `stage/review.rs` (`rows_now`: rows from what runs to the
  settings as they will be), `library/target.rs`, `docs/openapi.json`, the
  page types, `not-yet-built.txt` (E-1.8 gone; E-1.1, E-1.2, E-1.4, E-1.5,
  E-1.6 updated). `settings.rs` untouched.
- **Left.** 37a-g (aliases, profiles); access by a key's scope (E-1.18,
  27, on E-1.6's line).

### Review fixes (14.5)

1. Conformance `docs.rs`: on a path serving every method, each documented
   write sent without the revision must answer 428
   `config_revision_required` (before its body is read), so a write that
   stops being routed fails the test.
2. `POST`'s lookup of a model found on disk no longer takes an older list
   or the settings' models when the disk scan fails or does not answer in
   time: that is a failure (`library/target.rs`, `on_disk_in`), answered
   500 with nothing staged.
3. That 500 is `config_read_error` (E-1.6), no longer
   `blocking_task_failed`.
4. A `local_model` that is not a list (a hand-written `[local_model]`
   table) is never replaced: `POST`, `PUT`, `PATCH` and `DELETE` refuse
   with 422 `config_write_rejected` (the code of every failed check,
   S-2.7), pointer `""` (the problem is in the file, not the body).
   Decisions 1 to 5 of the 14.5 report accepted by the conductor.

Tests: inside 3 (the outcome of a scan, the 500's code, the non-list
refusal), outside 1 (a hand-written table after start), all seen failing
first; the `docs.rs` change seen failing with `DELETE` routed to the read
(then put back). A first timing-based version of the scan test passed or
failed by timing, so it was replaced by the outcome test before use.

## Done: 37a-g (milestone 14.6)

Feature 37a, part 37a-g. Built 2026-11-23 (sprint 14) by a build helper;
not yet reviewed. The plan's four choices accepted by the conductor.

- **What the Gateway now does.** Aliases (E-1.11): `GET` and `POST
  /admin/aliases`, `GET`, `PUT`, `PATCH` and `DELETE /admin/aliases/{name}`.
  Profiles (E-1.12): `POST /admin/profiles`, `GET`, `PUT`, `PATCH` and
  `DELETE /admin/profiles/{name}`; `GET /admin/profiles` (C-7.1) and
  `POST /admin/switch-profile` (C-7.3) are unchanged. All new routes are this
  computer only with the key or the cookie (`POST /admin/profiles` too,
  choice 1), through the same engine as the local model entries: revision
  (428, 412), `?dry_run=true`, every check (S-9.12's, S-2.5's), who staged
  it, the change log, refusals pointing into the entry sent (`/model`,
  `/models/0`; a problem about another entry, and a removal's, at `""`).
  - Reads give each entry as it will be once applied with `pending`; an
    entry the staged edit removes is listed last (aliases) or read by name
    as `removed`; one entry adds `running`. Revision in body and `ETag`.
  - Alias names in the path match with spaces trimmed and letter case
    ignored (S-9.12); profile names exactly, decoded from the path (`%20`
    a space, `+` itself) (choice 2). 409 `alias_exists` (against aliases
    only; a model's name stays S-9.12's 422) and `profile_exists`, both at
    `/name`; 404 `alias_not_found`, `profile_not_found`, also for writes to a
    removed entry; decided under the edit lock.
  - No renaming: a body `name` other than the entry's is 400 at `/name`.
  - `DELETE` answers `{staged, revision, removed: {alias}}` or
    `{removed: {profile}}` (choice 3); a list left empty goes. Nothing else
    names an alias or a profile; removing the saved profile leaves
    `gateway.state.toml` alone, so the next start boots with no profile
    (C-12.2). A change to the running profile shows `restart_required`.
  - A hand-written `[alias]` or `[profile]` table is refused (422
    `config_write_rejected`, pointer `""`), never replaced (decision 418).
- **How.** New `settings/resources/named.rs`: the engine for lists of named
  entries (find, add, replace, patch, remove, the list and one entry), with
  `named/routes.rs` (the shared read and write flow); `aliases.rs` and
  `profiles.rs` give the answers, each with a `routes.rs` signing up the
  routes (split inside `resources/` to stay under 500 lines).
  `local_models.rs` is untouched; `named.rs` behaves the same in the
  shared cases. **Later tidy-up:** move the local model entries onto
  `named.rs`.
- **Tests.** Inside 8: `named-tests.rs` 7 (all seen failing first against
  a stub), `named/routes-tests.rs` 1 (the path name's decoding, written
  with the code). Outside 8, written with the routes: `config/aliases.rs`
  4, `config/profile_entries.rs` 4. Changed: the route list in
  `http-tests.rs`; `http-keyless-tests.rs` (S-3.4's list now knows that
  `POST /admin/profiles` is this computer only while its `GET` is not;
  seen failing first); `security.rs`' routes that change something and
  `security/cross_site.rs`.
- **Files.** New: the files above, nineteen examples; changed
  `resources.rs`, `docs/openapi.json`, the page types,
  `not-yet-built.txt` (E-1.11, E-1.12 gone; E-1.1, E-1.2, E-1.4, E-1.5,
  E-1.6 updated).
- **Left.** Access by a key's scope (E-1.18, 27, on E-1.6's line); moving
  local models onto `named.rs`.

### Review fixes (14.6)

1. A `PATCH` that sends the alias's own name in another spelling
   (`"WRITE"`, `" write "`) is accepted but no longer writes it: the name
   stays as written, as `PUT` keeps it (`named.rs` `patch`).
2. The 409 message reads "the name of an alias" / "of a profile".
3. Alias names ignore the case of plain letters only, in the routes
   (`named.rs`) and in S-9.12's checks (`rules.rs`), so they agree: the
   Kelvin sign (U+212A) is not "k" (a `POST` of it gets S-9.12's 422, not
   409; `DELETE /admin/aliases/%E2%84%AA` is 404).
4. Left as is (on the later list): a hand-written `[alias]` or `[profile]`
   table makes the reads show every running entry as `removed`; shared
   with local models.

Tests: inside 1 new (`checks-tests.rs`, the Kelvin sign in S-9.12's
checks) and 3 extended in `named-tests.rs` (the patch spellings, both 409
messages, the Kelvin sign on `POST` and `DELETE`); all seen failing first.
