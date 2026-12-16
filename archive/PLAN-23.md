# Sprint 23 plan (page structure and state ownership)

## Done: 23.1 (server state ownership)

- STATE-OWNERSHIP.md: the rule, Table A (every `Gate` field, owner, when its
  setting takes effect), Table B (every file the Gateway writes, its one
  writer and lock), and the answer on apply versus switching profiles
  (they never write the same file; no fix needed).
- Check `crates/xtask/src/ownership.rs` (tests in `ownership-tests.rs`): fails
  when a `Gate` field or a writing source file is missing from, or stale in,
  the tables. Runs in `cargo test -p xtask` and `cargo xtask tidy`.
- No Gateway code changed.
- Review fixes: Table B retitled to files written through `safe_write` (other
  areas' files named as outside it); the template file row says no lock and
  names the known race (23.2); the switch row says writes or deletes; the
  check now also counts `use` imports (names, `{}` lists, `as` renames) and
  calls split across lines, and Gate fields of any visibility.

## Done: 23.2 (server state ownership: template-file race)

- Bug: an old server's slow stop deleted the model's chat template file after
  a new load of the same model had (not) rewritten it, so the new llama-server
  got a missing --chat-template-file. Unload, evict and cancel all had it.
- Fix (llama/server/template_file.rs): an owner registry under one lock; each
  start numbers itself and owns the file as it writes; remove and drop delete
  only while still the owner. Closes the race in both orders.
- Tests (inside, s11_19_...): late old delete keeps the new file (seen failing
  first); early delete then new start rewrites it. No outside test: it would
  need the stop and the next load to overlap within 5 s (timing luck).
- STATE-OWNERSHIP.md template_file row updated.
- Left: nothing.
- Review fix: a start whose write failed no longer erases the file's live
  owner (the owner is recorded only after the write succeeds); test
  s11_19_a_failed_write_leaves_the_files_owner_in_place (Windows; seen failing first).

## Done: 23.3 (page structure: every import form checked)
`cargo xtask web-check` now refuses any import that is not a relative path, a package listed in web/package.json (or a subpath of one) or a `node:` module (`src/...`, `@/...`, `/...`, unlisted packages), in every form (`import type`, `export ... from`, side-effect, dynamic `import()`, multi-line), so the layer rules see every import. No existing violations; no page code changed. Files: crates/xtask/src/web.rs, web-tests.rs. Left: nothing.

## Done: 23.4 (sprint 23, page structure: loose module-level state)
- Discover's set of failed publisher pictures moved to `web/src/services/discover-pictures.ts` (`markPictureFailed`, `failedPictures`, `resetPictures`; unit test added); the list draws through it.
- Kept in core, as the one owner of each subject changed only through its own exported functions: api.ts's `state`, `mode`, `transport`, `announcer`, and notices.ts's `shown` (core must not import services; api, index and poll use notices).
- `cargo xtask web-check` now refuses a module-level `let`/`var` in web/src outside services/ and test files. It reads the TypeScript tokens (every declarator and destructured name, tabs, `declare`, same-line, top-level blocks; not comments or strings). The five kept ones are on an allow-list in `crates/xtask/src/web_loose.rs` with one shared reason, each allowed once, in its own file.
- Left: mutable consts in core (registry's lists, poll's route table, api's GET cache, notices' watchers) are not `let`s and stay.

## Done: 23.5 (sprint 23, page structure: reply types from the Rust side, first half)
- New `loose<T>()` in services/fields.ts: reads a reply's fields by the names of the generated types (web/src/types), so `tsc` checks every name; each value stays `unknown` and is still validated by its reader.
- Switched to the generated types (readers and their validation kept): library, downloads, changes, folder-browser (BrowseFoldersAnswer matches), scan-folders, loads, endpoints, online, profiles. Their local `at` copies are gone; entries inside the untyped `config` object still use `at`.
- Left for 23.6: secrets, security, stage-settings, review, providers, model-folders/edits, profiles/edits, discover/versions, and the check. Sheet and Hugging Face search/model replies stay hand-read (the owner's answer).

## Done: 23.6 (sprint 23, page structure: reply types from the Rust side, second half and the check)
- Switched to the generated types with `loose<T>()` (validation kept): secrets, security, stage-settings, review, discover/versions. providers, model-folders/edits and profiles/edits read only entries inside the untyped `config`, so they have no reply to type; providers' `ConnectBody` now builds on the generated `EndpointConnect`. 23.5's tidy-ups done (redundant `Loose` annotations dropped, `PendingProfile` named).
- Duplicate helpers replaced by fields.ts's where exactly equivalent: api-docs, settings-ref, try-it, try-request (`objectOf`); logs, requests (`own` now calls `at`); Discover's `at` re-exports it; model-folders/edits uses `at`. Left, different behaviour: core/api.ts, core/pill.ts (core cannot import services), parts/llama-cpp/controller.ts (accepts lists).
- `cargo xtask web-check` (crates/xtask/src/web_replies.rs) refuses, in non-test files of services/, screens/ and parts/: a cast to an object shape (`as {`, `as Readonly<{`, `as Array<{`); a local `interface` or `type` of any shape (object, wrapped, union of objects) with a snake_case field, bare or quoted; `loose`/`Loose` of a Record or a type with an index signature. No exemptions: with the sheet and Hugging Face readers' list emptied nothing was flagged, so it was deleted. Discover's `at` re-export is gone (controller and fit import fields.ts). No false hits on the real page (two true copies found and fixed: providers' ConnectBody, llama-cpp's request flags).

## Done: 23.7
Shared clean-up helper web/src/core/cleanup.ts (add, watch, run: once, last added first, a throwing one does not stop the rest, late adds run at once) with unit tests; six screen controllers (local, model-folders, remote, providers, profiles, discover) and parts changes, secrets, security use it. Left as they are: downloads bar (never stopped, lives with the page), llama-cpp polling (started and stopped mid-life), system caches (nothing to stop).

## Done: 23.8
Cleanup logs a failing clean-up (console.error); logs and discover screens use it (logs: target watch stops first, as before); cargo xtask web-check refuses bare timers (also window./globalThis./self.), window/self/globalThis/document/document.body listeners and .watch( (also ?.watch() in screens and parts outside seven kept lines, each matching once, an unmatched one is an error (web_cleanup.rs).
