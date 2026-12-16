# What the spec update of 2026-11-21 means for the build

The spec folder moved from commit 0df2f7e to 4a7197d (21 commits: decisions
D-100 to D-125, items 74 to 76). This note compares those changes with what
the repo has built. Nothing was changed; this is a report only. Sizes: small
= under an hour, medium = about a session, large = several sessions.

**Do this first:** the ID check (`cargo test -p xtask`, a pre-push check)
now fails, because the spec checkout is newer than the commit recorded in
`not-yet-built.txt`. The list needs the five new IDs (S-2.33, S-21.28,
S-21.29, S-23.10, C-5.3) and the new commit. Small.

## 1. Changes that touch code already built

Need a change:

- **Start order: lock before the log (S-1.1, S-21.1; D-105).** Now: the
  lock is taken first and only the winner rotates (already right), but a
  launch that loses the lock still adds lines to the running Gateway's
  `gateway.log`, and a lock failure is written there too. Spec now: a second
  launch leaves that log alone, and a failure before logging starts goes to
  standard error only. Also fixes the LATER.md item "a launch that wins after
  waiting does not rotate". Area: `main.rs`, `startup.rs` (`claim`),
  `log.rs` (`Sink::open`). Small to medium (1 to 2 hours).
- **Cross-site blocking required now (S-3.18; D-108, D-124).** Now: the
  `Origin` check runs only for keyless requests (`http/trust.rs`,
  `keyless`). Spec now: every request with a website `Origin` that is not
  the Gateway's own address gets 403 `authentication_error`,
  `origin_not_allowed`, "Requests from <origin> are not allowed." (no
  mention of the allow-list yet). Area: `http/gate.rs`, `http/trust.rs`,
  plus outside tests. Check that Workshop's forwarder sends no `Origin`.
  Medium (half to one session).
- **Several tool calls per reply (S-5.13, S-7.21; D-116).** Now:
  `parallel_tool_calls` is left out of the body sent to llama.cpp
  (`chat/body.rs`, test in `chat/body-tests.rs`). Spec now: when `tools` are
  sent, pass the caller's `true`/`false`, else `true`. Small. (S-7.22 is for
  the Responses route, not built.)
- **Stream error types (S-8.8; D-112).** Now: `chat/stream.rs`
  `contract_error` turns a 401/403 from the model server into
  `invalid_request_error`. Spec now: 401 and 403 give
  `authentication_error` / `upstream_client_error`. Small.
- **Links in model descriptions (S-3.14, R-75; D-113).** Now: every
  relative link is shown as plain text, including plain `#anchor` links,
  and so is every loopback address (`web/src/core/card.ts`, `linkAllowed`).
  Spec now: anchors within the text stay links (only `#/...` screen
  addresses become plain text); links to the Gateway's own scheme, host and
  port become plain text. The extra loopback rule is stricter than the
  spec: keep it or drop it (your call). Small.
- **Note for small models (S-11.4, S-12.37, S-20.10; D-122).** Now:
  downloads load with 32,768 tokens or their own smaller limit, with 8-bit
  memory (already right). Not built: the plain note "Workshop's chat may not
  accept it" in the load report's `memory_warning`, and the Local page
  showing it under the row. Needs a `memory_warning` on library rows.
  Area: `library/`, `web/src/screens/local`. Medium-small (half a session).
  Also: a model whose header cannot be read now loads with the model
  server's own size; S-11.4 read literally says 32,768. A question for you.
- **Old-bug tests name the issue's address (R-93).** Now: comments say
  "Old bug runvil-workshop#17". R-93 asks for the issue's address; write
  the full link. Small.

Already satisfied (only tests named with the new IDs and list lines needed):

- **32,768 tokens and 8-bit memory for downloads (C-5.3, S-11.4; D-104):**
  built since MVP 2 (`library/target.rs`). Add a test named `c5_3_...`. Small.
- **`/health` answers `{"status":"ok"}` (S-4.15; D-107):** built
  (`http/routes.rs`). Change its list line to "partly built". Small.
- **Safe saving (S-2.33; D-108):** the first-run `gateway.toml` and
  `gateway.state.toml` are written to a temporary file then linked into
  place; `gateway.json` and download records use temporary file + rename.
  No other settings file is written yet. Needs an `s2_33_` test. Small.
- **Time limits (D-108, S-8.5, S-8.6; D-120):** built for chat (20-minute
  first word restarted by prompt progress, 2-minute stall), Hugging Face,
  GitHub and downloads. Each later outside call needs its own. Nothing now.
- **Log hiding (S-21.28, S-21.29; D-106, D-125):** the key is hidden by its
  value first, and quoted values after every listed name and option are
  hidden (`log/mask.rs`, the owner's decision of 2026-11-18). Needs tests
  named with the new IDs and a check of every name in S-21.29's list. Small.
- **`cuda-blackwell` (S-13.2, S-13.21; D-115):** built exactly so
  (OVERNIGHT-DECISIONS 97). Nothing.
- **Hugging Face 5xx is 502 (S-17.13; D-111):** built so. Nothing.
- **Local and Remote as separate pages (S-20.7; D-103):** the rail shows
  Local only; Remote comes later. Nothing.
- **Parts register themselves (R-25; D-109):** routes sign up through
  `linkme` (`http/registry.rs`); screens and page parts through their own
  `register.ts`, gathered by the build. Nothing.
- **Start fresh (R-4, R-6, R-16, R-17, R-20; D-101):** already followed;
  toolchain pinned at 1.100.0, crate names our own. Nothing.

Later, not now: newest llama.cpp from stage 3 (S-13.4; D-110) replaces the
pinned b12503 (feature 9, large, already planned). Speech error table
S-23.10 and S-23.4 details (D-121) wait for dictation. Staging an entry
with 32,768 and q8_0 (S-2.7, E-1.8) waits for the settings screens.
S-12.36/S-12.38's "does not fit at 32,768" messages wait for fitting
(feature 13).

**Rough total for section 1:** about 2 to 3 sessions (the ID-list update,
start order, cross-site check and the note for small models are the bulk),
not counting feature 9.

## 2. SPEC-QUESTIONS.md, answered or not

| # | Answered? | Answer | Code |
|---|---|---|---|
| 1 | No | S-17.17 unchanged | stays open |
| 2 | No | S-19.28 unchanged | stays open |
| 3 | Yes (D-111) | 502 `upstream_error` for Hugging Face 5xx | agrees |
| 4 | Partly | your D-108 words: a stall only "mid-answer"; prompt reading falls under the 20-minute limit (D-120). S-8.6 still says "once any body bytes have arrived" | agrees with your words; S-8.6's text still differs, so keep the row |
| 5 | No | S-8.5 unchanged | stays open |
| 6 | Yes (D-113) | links back to the Gateway shown as plain text | mostly agrees; plain `#anchor` links must become links again (small) |
| 7 | Yes (D-116) | ask for several calls unless the app says no | needs the small change in section 1 |
| 8 | Yes (D-115) | any build type other than the five is "not ours" | agrees |

## 3. Plan files that now disagree with the spec

- **Order of work (R-92) against ROADMAP-ORDER.md.** R-92 puts every
  COMPATIBILITY item not named by a later stage in stage 3. The roadmap puts
  contract-holding features 15 (C-11.2 rows), 17, 35 (C-8.2 apply/revert),
  36, 40 (Linux, macOS) and 41 (releases, C-13, C-16) in its last group
  (now "everything else"), after online and dictation. Its model-handling
  group (12, 13, 22, 23; now split into "models already on the computer",
  "what old settings need" and "local model extras") and its online
  group's 26, 37a, 38b (now "online models")
  are, in R-92's own terms, "everything else" or ENHANCEMENTS, which R-92 puts last (stage 6), yet
  they come before stages 4 and 5. R-92 lets your roadmap order work only
  within a stage, so moving items across stages needs your decision (and
  probably a spec note). 38a is already built ahead of stage 6.
- **Feature 27 (security extras, in the last group, now "everything
  else")** holds S-3.18, which is now
  required at once (D-108). Take it out of 27.
- **Questions now answered** but still listed as open in ROADMAP-ORDER's
  "Decisions to answer" and ROADMAP-MENU's "Owner decisions that block
  features": several tool calls (D-116; feature 17 note, menu line 256);
  PLAN.md question 4 and the whisper.cpp download (D-119, D-121); question 5
  (R-69: our schema must equal the one `runvil-cloud-providers` derives,
  no old file needed); question 11 (D-101, D-118; C-16.3 and R-28
  removed); question 8 (D-111).
- **PLAN.md:** the sprint-1 note "a launch that loses the lock appends to
  the log" now disagrees with S-1.1. Its stage table puts release packaging
  (C-13) and the page's contract parts (C-8) in stage 6; R-92 puts them in
  stage 3. Line 30 says newest llama.cpp is "stage 2" (old numbering; the
  table and R-92 say 3). "The ID check list may only shrink" now differs
  from R-36 (section 4).
- **PLAN-MVP2.md:** the spec gaps it flagged (S-20.7 tabs, S-11.4's 8,192)
  are now settled the way you decided (D-103, D-104). History only.
- **Still open, untouched by this update:** PLAN.md questions 1, 2, 6, 9,
  10 (all six points), and SPEC-QUESTIONS rows 1, 2, 5.

## 4. Changes to CLAUDE.md and the way we work

- **ID check (R-36; D-123):** until the last stage, the check should fail
  only for IDs of finished stages, kept as a per-stage list in the repo,
  and only report the rest. Ours fails for any ID missing from
  `not-yet-built.txt`. That is stricter but close; to match the letter, add
  a list of stage 1 and 2 IDs and make the check report the others. Small
  to medium (xtask). CLAUDE.md's "that list only shrinks" also needs a word:
  it grows when the spec adds IDs. Your call.
- **Removed ID C-16.3:** still on `not-yet-built.txt`, and the list must be
  empty before release, yet it can never be built. The check should skip
  IDs marked removed (small), or the spec side drops it. A question.
- **R-93 (GitHub issues):** CLAUDE.md already allows reading issues and not
  fixes. Add R-93's two extra rules: each test names the spec ID and the
  issue's address; where an issue and the documents differ, the documents
  win; where they are silent, ask.
- **R-94 (legal list):** records the Runvil icon and the build-only tools
  (npm, Chrome, Playwright's two pieces). Matches CLAUDE.md's "Tools, not
  libraries". Nothing to do.
- **R-4 (start fresh):** matches CLAUDE.md. R-4 is narrower about other
  runvil repos: only Workshop, the Harness client and its tests, the cloud
  sheet schema in `runvil-cloud-providers`, and the speech runtime by
  address. CLAUDE.md allows reading any public runvil repo; you may want to
  narrow it.
- **R-92's "required now":** cross-site blocking, safe saving and time
  limits apply to every new feature. Worth a line in CLAUDE.md.
- **R-7 and `.env`:** R-7 still names `dotenvy` for `.env`, and D-118 keeps
  the library list. Our own reader (`settings/dot_env.rs`, OVERNIGHT 88)
  does not follow it. It differs from `dotenvy` in three ways: no
  `${NAME}` inside `.env` values, no escapes in quotes, and `# note` after
  a value is kept as part of the value. Choose: switch to `dotenvy` (MIT,
  small, a few tests change), or OK our reader as an exception. Other small
  R-7 differences: `clap` without `derive`, `serde_json` without
  `float_roundtrip`, no `tower`. These were already there; D-118 brings them
  back into view.
