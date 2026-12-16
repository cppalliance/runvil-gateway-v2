# What the spec update of 2026-11-26 means for the build (milestone 16.16)

The spec folder moved from commit 4a7197d to 0441649 (30 commits: decisions
D-126 to D-153, the owner's items 77 to 81). This note compares those
changes with what the repo has built. Nothing was changed; this is a report
only. Sizes: small = under an hour, medium = about half a session to a
session, large = several sessions.

Most of this update writes down what the build already does (the answers
to SPEC-QUESTIONS.md). Ten things need a change; most are small.

## 1. Changes that touch code already built

### Need a change

1. **The tray when serving stops (new S-1.28, S-1.1's errors; D-133, D-135).**
   Now: the tray shows `Error - serving stopped` with Settings greyed and
   stays until Quit (your answer B, OVERNIGHT-DECISIONS 116, 126). Model
   servers and downloads stop, but `gateway.json` and the instance lock
   are kept until Quit, so Workshop can't start a fresh Gateway. If the
   address can't be bound at start-up (step 5), there is no tray at all:
   the Gateway exits at once. Spec now:
   - a second greyed line under the status line gives the reason in plain
     words (e.g. `Port 52011 is in use`), with no path or key in it;
   - while it waits it removes `gateway.json` and lets go of the instance
     lock, so a fresh Gateway can start;
   - as soon as another Gateway takes the lock, the stopped one leaves the
     tray and exits by itself;
   - a bind failure at step 5 also shows the tray this way;
   - without a tray it still exits at once.
   Area: `startup.rs` (`serving`), `startup/tray.rs`, `startup/tray/icon.rs`,
   the lock handling in `startup`. Medium to large (one to two sessions).
   One question for you first (section 4, question 2).
2. **Trust off loopback: only names of this computer count (S-3.2, S-3.5,
   S-3.18; D-137).** Now: when the Gateway listens on an address other
   computers reach (`bind` set that way, or the home-network listener),
   there is no `Host` check. So a page whose own name points at this
   computer can make its `Origin` match its `Host`. It then passes the
   cross-site check, and through the main listener it can also chat and
   read the model list without a key (`http/trust.rs`: `own_origin`,
   `keyless`). Spec now: a `Host` counts as this computer only when it is
   `127.0.0.1`, `[::1]`, `localhost` or one of this computer's own network
   addresses, with the listener's port. Any other `Host` never makes an
   `Origin` the Gateway's own and never lets a request in without a key.
   It is still not refused just for that (C-1.5). Simplest build: treat
   the address the request arrived on as "this computer's own address"
   (no list of all network addresses is built yet, S-2.28). Area:
   `http/trust.rs`, `http/host.rs`, `http.rs`. Medium (half a session).
3. **Empty `Origin` message (S-3.18; D-136).** Now: `null` and empty
   origins are refused already, but an empty one reads `Requests from  are
   not allowed.` Spec now: `Requests from "" are not allowed.` Area:
   `http/trust.rs` (`origin`) and its test. Small.
4. **Blank lines and data-less events are not the "first word" (S-8.5;
   D-129).** Now: in a stream, an "event" made only of extra blank lines,
   or one with lines like `event:` or `id:` but no `data:`, counts as the
   first word. That stops the 20-minute clock early and starts the 2-minute
   stall clock. So a server that sends bare blank lines as keep-alives
   while reading a long prompt could have the reply cut after 2 minutes.
   Spec now: only an event carrying `data:` that is not a progress event is
   the first word. Comments and blank lines neither count nor restart the
   clock. Area: `chat/limits.rs` (`Clock::event`). Also refresh its header
   comment: S-8.6 now agrees with the code (D-128). Small.
5. **The model list's `parallel_tool_calls`, and using an entry's `false`
   (S-9.2, S-5.13; D-141).** Now: the list shows `false` for an entry that
   doesn't set it (`llama/models/fields.rs`), and the body sent to llama.cpp
   ignores the entry (`chat/body.rs`: the caller's value, else `true`).
   Spec now: the list shows the entry's value, else `true` for a `chat`
   model and `false` for `embedding` and `classifier` models. When the
   caller says nothing, an entry that says `false` is what gets sent.
   (S-7.21's "keep only one call" is not built yet; it will read the same
   value.) Area: `llama/models/fields.rs`, `chat/body.rs` and how the relay
   reaches the entry, plus their tests and the outside model-list test.
   Small to medium.
6. **`~` in `chat_template_file` (S-11.19; D-143).** Now: passed to
   llama-server exactly as written (`llama/options.rs`), so `~/t.jinja`
   points at a folder literally named `~`. Spec now: a leading `~` or `~/`
   means the home folder, the same reading the path check already uses.
   Small.
7. **Checksum pins with spaces around them (S-18.37, S-23.3; D-144).**
   Now: a `sha256` must be exactly 64 hex digits. Spaces around it are
   refused at start-up (`settings/pins.rs` line 73, `settings/values.rs`
   line 335). Spec now: spaces around it are ignored (letter case already
   was), so old files keep loading. The check at download/load time must
   compare the trimmed value too. Small.
8. **Staged `${...}` references in keys: wording and one gap (S-2.7;
   D-147).** Now: built (OVERNIGHT 398, 406). But:
   - the message reads `<setting>: a ${NAME} reference can only be written
     by editing gateway.toml by hand`. The spec's words are `<setting>: a
     ${...} reference can only be added by editing gateway.toml`;
   - in a key field, text with a reference inside other text (`sk-${X}`)
     is taken as a new literal key and saved encrypted. The spec refuses
     any text holding a `${...}` reference in a key field.
   Area: `settings/stage/references.rs` and its tests. Small. (The wider
   rule you chose, refusing references in *every* setting, is question 3.)
9. **The ID check skips removed IDs (R-36; D-132).** Now: `cargo test -p
   xtask` needs C-16.3 to have a test or a line in `not-yet-built.txt`.
   Spec now: an ID whose heading ends "(removed)" is skipped: no test, not
   counted as not built (its line leaves the list), and a test naming it
   fails the check. Area: `crates/xtask/src/ids.rs` and its tests; then
   the conductor drops C-16.3's line. Small.
10. **S-13.18 on the "later" list (D-138).** Not built (as you chose). As
    a later-list ID it now gets the "not built" test (R-29, R-36): a
    computer with no fitting ready-made build gets S-13.7's error and keeps
    its old install. Add a test named `s13_18_...`. Small.

### Already match (only tests named with the new wording, or a list line, may be needed)

- **Hugging Face refusal order (S-17.17; D-126):** `hf/routes.rs` reads it
  in the spec's order; gated is 403. Nothing.
- **Removal `version` with spaces is refused (S-19.28; D-127):** as built,
  with tests. Nothing.
- **Stall limit from the first word (S-8.6; D-128):** as built (only the
  comment in `chat/limits.rs` is stale; item 4 above).
- **Comment lines are not the first word (S-8.5; D-129):** as built (apart
  from item 4's blank lines).
- **Null origin refused (S-3.18; D-136):** as built (apart from item 3's
  wording).
- **Starter model in the first-run file (S-2.1, S-23.3; D-134):** as built
  (`settings/first_run.rs`; with speech declined, `default` keeps the local
  model). The switch `DECLINED_SPEECH_KEEPS_LOCAL_MODEL` and its "spec's
  literal reading" comment can go (tidy-up).
- **Saved keys show as `***` and survive a round trip (S-2.6, S-2.7;
  D-145):** as built (`settings/view/config.rs`, `add_saved`).
- **Header and `env` values hidden (S-2.6, S-16.38; D-146):** as built (an
  empty value as `""`, a lone `${NAME}` as written).
- **Folder paths from `.env` shown (S-2.12; D-148):** as built.
- **The item after a file option is always its value (S-11.15, S-11.16;
  D-149):** as built (`llama/extra_args.rs`).
- **Interrupted apply also compares saved keys (S-2.9; D-150):** as built
  (`settings/apply/recover.rs`), including "a keys file left while staging
  leaves everything as it is".
- **A model's `source` is a load setting (S-11.1; D-151):** as built
  (`reload_required`).
- **Earlier Hugging Face cache locations not listed; no "older location"
  (S-19.40; D-139, D-140):** as built. S-19.40's line in
  `not-yet-built.txt` no longer has open "asked" points; the conductor can
  check whether it is now fully built.
- **File > Exit sends `/shutdown` (C-3.7, C-3.9; D-142):** the Gateway
  already stops on `/shutdown`. No code change (but see question 1).
- **The roadmap decides the order (R-92, R-36; D-130, D-152):** this is how
  the repo already works. Our ID check is stricter than R-36 (it fails for
  any ID with neither a test nor a list line); that is allowed.
- **R-95 (porting the old transcription code, D-153):** already in
  CLAUDE.md, with `OLD-GATEWAY-READS.md`. Nothing for built code.

**Rough total for section 1:** about 2.5 to 3.5 sessions. The tray (item
1) and the off-loopback trust (item 2) are the bulk.

## 2. Changes to IDs not built yet that change the plans (note only)

- **S-1.28 (new):** the tray's reason line and the lock release (item 1
  above). Feature 6 is "done" in ROADMAP-MENU.md, so this needs a new fix
  milestone; it is not a new feature.
- **S-7.21, S-7.22 (feature 17):** "keep one call" now also applies when
  the *entry* says `false` and the caller says nothing; the Responses route
  adds the entry's value. ROADMAP-MENU.md line 256 and its feature 17
  note should say "the caller's value, else the entry's, else several".
- **S-16.38 (feature 34b/35 header editing):** a saved header shows as its
  name with `***` and can be replaced or removed. Note for the Remote
  page's later part; the mock and sketch should show it that way.
- **S-13.18:** now on the spec's own "later" list. PLAN-9.md's hard stop is
  settled: not built until you approve a way to check the source.
- **S-23.3 / dictation (feature 32):** may port the old transcription code
  (R-95), exactly the listed paths; ROADMAP-MENU.md line 410 already says
  so. Pins with spaces (item 7) apply to speech models too.
- **D-152:** online providers one type at a time. ROADMAP-ORDER.md
  already says so (decision 400). Nothing.
- **ROADMAP-ORDER.md "Decisions to answer":** the R-92 question ("the
  spec's own question about the order of stages ... still stands") is
  answered by D-130 and can be marked settled.
- **PLAN.md line 42** ("out of date") is unrelated to this update and was
  fixed in sprint 9; no new change.

## 3. SPEC-QUESTIONS.md rows the spec now answers

| # | Answer | Code |
|---|---|---|
| 1 | D-126: fixed order, gated first, 403 | agrees |
| 2 | D-127: refused, 400 | agrees |
| 4 | D-128: S-8.6 now starts at the first word | agrees (fix the comment) |
| 5 | D-129: a comment is not the first word; blank lines neither | item 4 (blank lines) |
| 9 | D-130/D-131: the roadmap decides the order | agrees |
| 10 | D-132: C-16.3 marked removed; the ID check skips it | item 9 |
| 11 | D-133: accepted, as a second greyed line | item 1 |
| 12 | D-134: only the speech models drop (your answer A) | agrees |
| 13 | D-135: stays until Quit, but lets go of the lock and `gateway.json`, and exits when another Gateway starts | item 1; question 2 |
| 14 | D-136: refused, message names `null` or `""` | item 3 |
| 15 | D-137: only names of this computer earn trust off loopback | item 2 |
| 16 | D-138: S-13.18 on the "later" list | item 10 |
| 17 | D-139: earlier locations count only for cache sizes | agrees |
| 18 | D-140: no such folder; line removed | agrees |
| 19 | D-141: default `true` for chat; an entry's `false` is used | item 5 |
| 20 | D-142: **no**: File > Exit sends `/shutdown` and stops the Gateway | no code change; question 1 |
| 21 | D-143: `~` is the home folder | item 6 |
| 22 | D-144: no; pins with spaces accepted | item 7 |
| 23 | D-145: yes, `***` and kept | agrees |
| 24 | D-146: yes, all header and `env` values hidden | agrees |
| 25 | D-148: yes, folder paths may be shown | agrees |
| 26 | D-149: yes | agrees |
| 27 | D-147: yes for keys and header values only | item 8; question 3 |
| 28 | D-150: yes | agrees |
| 30 | D-151: yes, `source` is a load setting | agrees |

Still open: rows 29 and 31 to 39, 41 to 47 (row 40 is already done).

## 4. Where the spec now differs from your own decisions (questions for you)

**Answered by the owner, 2026-11-26 (decision 485):** 1. accept; CLAUDE.md reworded. 2. let go of the lock, as the spec says (replaces the earlier "B"). 3. keep the stricter rule; SPEC-QUESTIONS.md row 48 for the spec side.

1. **Workshop's File > Exit stops the Gateway (D-142, C-3.7).** CLAUDE.md
   says "exiting Workshop leaves the Gateway running". The spec side read
   Workshop's code: File > Exit and "Quit Runvil and Gateway" send
   `/shutdown` on purpose. Only closing Workshop's window some other way
   leaves the Gateway running. The Gateway can't (and shouldn't) ignore
   `/shutdown`. *Recommendation:* accept. Change nothing in the Gateway,
   and reword CLAUDE.md's principle to "closing Workshop's window leaves
   the Gateway running; Workshop's File > Exit and Quit Runvil and Gateway
   ask it to stop". If you want File > Exit to leave the Gateway running,
   that is a Workshop change, not ours.
2. **After a serving error: let go of the lock (D-135) or keep it (your
   plain B)?** You chose B: stay in the tray until Quit. The spec keeps
   that but adds: while waiting, remove `gateway.json` and let go of the
   lock, so Workshop or you can start a fresh Gateway, and the stopped one
   then leaves by itself. The spec says you may prefer plain B (keep the
   lock; nothing can start until you choose Quit). *Recommendation:*
   accept D-135. Workshop recovers by itself and only one icon ever
   shows.
3. **`${NAME}` references in staged edits: every setting, or only keys and
   headers (D-147 against your decision 406)?** You chose to refuse a new
   reference in *every* setting (a folder path or address too). The spec
   only refuses them in key fields and header values. It also compares
   with the file on disk, where yours compares with the staged edit, else
   the file (decision 379). *Recommendation:* keep your stricter rule (it
   is safer; a reference in an address could also carry a key out). Ask
   the spec side to write it into S-2.7 (row 27 stays open for that part).

## 5. Proposed order of fix milestones (each one helper, test-first)

1. **16.18 Small fixes, part 1:** the ID check skips removed IDs (item 9),
   the empty-`Origin` message (item 3), the S-13.18 later-list test (item
   10). xtask and `http/trust.rs`.
2. **16.19 Streams:** blank-line and data-less events are not the first
   word, plus the refreshed comment (item 4). `chat/limits.rs`.
3. **16.20 Model entries:** `parallel_tool_calls` default and use (item 5),
   `~` in `chat_template_file` (item 6), pins with spaces (item 7).
4. **16.21 Staged references:** the spec's message and refusing `${...}`
   inside other text in key fields (item 8), after your answer to question
   3.
5. **16.22 Trust off loopback (item 2):** `Host` must name this computer
   for trust and for the own-origin rule, inside and outside tests.
6. **16.23 and 16.24 The tray after a serving error (item 1, S-1.28),** after
   your answer to question 2: (a) the reason line and showing the tray on
   a bind failure; (b) letting go of the lock and `gateway.json`, and
   leaving when another Gateway starts. Checked by hand as well (the tray
   is an inside-tested exception).

Waiting for you: nothing (all three answered, decision 485).

## Done: 16.18 Small fixes, part 1 (milestone 16.18)

What the Gateway (and its checks) now do:
- **The ID check skips removed IDs (item 9, R-36, D-132).** An ID whose
  spec heading ends with "(removed)" (only C-16.3 today) needs no test and
  no line in `not-yet-built.txt`. A test or a list line naming it fails the
  check with a plain message. It still counts when checking for an ID
  defined twice. C-16.3's line is gone and the list's header says so.
- **Empty `Origin` (item 3, S-3.18, D-136).** An empty `Origin` header (or
  one of only spaces) is refused as before, and the message now reads
  `Requests from "" are not allowed.`
- **S-13.18 "not built" test (item 10, D-138).** An outside test runs the
  install command: with no fitting ready-made build it fails with S-13.7's
  error and downloads nothing; with a build that fails its try it fails
  with S-13.13's error; both times the old install and its record stay.
  No code change (this was already how it works). S-13.18's line left
  `not-yet-built.txt` (accepted by the conductor).

Files: `crates/xtask/src/ids.rs`, `ids-tests.rs`, `coverage.rs`,
`coverage-tests.rs`; `crates/gateway/src/http/trust.rs`,
`http-origin-tests.rs`; `crates/gateway-conformance/tests/security/cross_site.rs`;
`crates/gateway-conformance/tests/llama/command.rs` and the new
`llama/command_not_built.rs` (split off so `command.rs` stays under 500
lines); `not-yet-built.txt`.

What's left: milestones 16.19 to 16.24 (section 5).

## Done: 16.19 Streams (milestone 16.19)

What the Gateway now does:
- **Blank lines and events without `data:` are not the first word (item 4,
  S-8.5, D-129).** In a relayed stream, blank lines, comments and events
  made only of `event:`, `id:` or `retry:` lines neither count as the first
  word nor restart the 20-minute clock. So the 2-minute stall clock starts
  only at the first real word (S-8.6, D-128), and a model server or
  provider sending bare blank lines as keep-alives while it reads a long
  prompt is no longer cut after 2 minutes. These events are still passed on
  as they came. An event with an empty `data:` line does count (decision
  accepted by the conductor).
- Applies to every stream the Gateway relays: local llama.cpp chats and
  OpenAI-style online providers (one shared relay), and Anthropic's
  translated stream (where an event with a name but no `data:` no longer
  counts). Gemini's translation is not built yet. Plain replies are
  unchanged (the first body byte).
- `chat/limits.rs`'s header comment now says S-8.6 agrees with the code.

Files: `crates/gateway/src/chat/limits.rs`, `limits-tests.rs`, `sse.rs`
(the unused comment check removed), `stream.rs` (comments only),
`stream-limits-tests.rs`, `online/translate.rs`, `online/translate-tests.rs`;
`crates/gateway-fakes/src/provider/anthropic.rs` (new `lead_in` option for
the fake provider's stream); `crates/gateway-conformance/tests/models/limits.rs`,
`tests/online_anthropic/limits.rs`.

What's left: milestones 16.20 to 16.24 (section 5).

## Done: 16.20 Model entries (milestone 16.20)

What the Gateway now does:
- **`parallel_tool_calls` (item 5, S-9.2, S-5.13, D-141).** The model list
  shows the entry's own value, else `true` for a chat model and `false` for
  an embedding or classifier model. In a chat with tools where the caller
  says nothing, the entry's own value is sent to llama.cpp, else `true`;
  the caller's own `true` or `false` still wins. An embedding entry without
  the key still sends `true` (S-5.13 word for word; accepted). A change
  takes effect at apply, like the other list fields.
- **`~` in `chat_template_file` (item 6, S-11.19, D-143).** A leading `~`,
  `~/` or `~\` is the home folder in the path given to llama-server;
  nothing else in the path changes. Before every load, the path as the
  model server gets it is checked (network, private folder, missing drive,
  links on the way); start-up checks the text only, since it does not know
  the home folder (accepted). The test safeguard sees the same path.
- **Pins with spaces around them (item 7, S-18.37, S-23.3, D-144).** Any
  surrounding whitespace around a `sha256` is ignored, for local models,
  their projector and helper-model tables, and speech models. The pin is
  read trimmed, so the download and load checks compare the trimmed value.

Files: `crates/gateway/src/chat.rs`, `chat-tests.rs`, `chat/body.rs`,
`chat/body-tests.rs`, `llama/models.rs`, `llama/models-tests.rs`,
`llama/models/fields.rs`, `fields-tests.rs`, `llama/models/list.rs`,
`llama/options.rs`, `options-tests.rs`, `llama/server-tests.rs`,
`llama/load.rs`, `load-tests.rs`, `llama/loads.rs`,
`library/target-tests.rs`, `settings.rs`, `settings/model.rs`,
`settings/model_paths.rs`, `model_paths-tests.rs`, `settings/pins.rs`,
`pins-tests.rs`, `settings/values.rs`, `settings/checks-tests.rs`,
`startup/config_file.rs`, `startup/services.rs`;
`crates/gateway-conformance/tests/models.rs`, `models/chat.rs`,
`models/old_list.rs`, `models/old_template.rs`, `download/link.rs`.

What's left: milestones 16.21 to 16.24 (section 5).

## Done: 16.21 Staged references (milestone 16.21)

What the Gateway now does:
- **The spec's words (item 8, S-2.7, D-147).** A refused reference now
  reads `<setting>: a ${...} reference can only be added by editing
  gateway.toml`, in `PUT /admin/config` (and its dry run), the section,
  endpoint and Hugging Face token routes, and imports. The hint is
  unchanged.
- **A reference inside other text in a key field is refused (item 8).**
  `sk-${X}` in `hf.token`, `tools.web_search.api_key` or a connection's
  `api_key` is no longer saved encrypted as a key: it is refused like any
  other new reference, and nothing is staged. `$${` is a `$` (S-2.3), so
  `sk-$${X}` is still a key. Text the settings already hold (written by
  hand, e.g. `pre-${X}`) sent back unchanged stays in the file as written
  (accepted by the conductor). The stricter rule stays: references are
  refused in every setting, not only keys and headers (decision 485;
  SPEC-QUESTIONS.md row 48).
- The page shows the Gateway's refusal message as it comes; no page
  change. The API descriptions of the token route, `stage_config` and the
  two section routes state the new rule (`docs/openapi.json`).
- After the review: key text holding a new or moved reference is also
  left out of the document to be staged, so nothing relies on the
  reference check alone (the import path included).

Files: `crates/gateway/src/settings/stage/references.rs`,
`references-tests.rs`, `secrets.rs`, `secrets-tests.rs`, `import-tests.rs`;
`crates/gateway/src/hf/token/routes.rs`, `settings/stage/routes.rs`,
`settings/resources/routes.rs`; `docs/openapi.json`;
`crates/gateway-conformance/tests/config/references.rs`.

What's left: milestones 16.22 to 16.24 (section 5).

## Done: 16.22 Trust off loopback (milestone 16.22)

What the Gateway now does:
- **Only names of this computer earn trust (item 2, S-3.2, S-3.5, S-3.18,
  D-137).** Where the `Host` check does not apply (the main listener bound
  to an address other computers reach, and the home-network listener), a
  `Host` counts as this computer only when it is `127.0.0.1`, `[::1]`,
  `localhost` (any letter case) or the address the request arrived at,
  with the listener's port written out (the main port, or the
  home-network port). Any other `Host` (a website's own name pointed at
  this computer, another address, a trailing dot, no port, a wrong port,
  `127.1` and similar forms) is still served, but:
  - never makes an `Origin` the Gateway's own: 403 `origin_not_allowed`
    on every route, with or without the key or the cookie;
  - never lets a request in without a key: 401 `An API key is required:
    browser requests from other sites need a key.`, also without `Origin`.
  Two `Host` headers, or an absolute request target, must all name this
  computer.
- **Loopback unchanged.** There, the `Host` check still refuses every
  other name with a bare 403 first. Workshop (`Host: 127.0.0.1:<port>`,
  the key, no `Origin`) and keyless programs work as before.
- Accepted decisions: only the address a request arrived at counts as
  "this computer's own network address" (no list of every address is
  kept yet); the port must always be written out.
- **Tested inside only off loopback:** an outside test would listen where
  other computers can reach it (OVERNIGHT-DECISIONS.md 146). The inside
  tests go through the real route table (every route kind, every `Host`
  form) and over real connections on `127.0.0.1`. The outside test checks
  that loopback is unchanged.

Files: `crates/gateway/src/http.rs`, `http/host.rs`, new `http/host-tests.rs`
(the host tests moved out of `host.rs`), `http/trust.rs`,
`startup/connections.rs` (each request now carries the address it arrived
at), new `http-own-names-tests.rs`, `http-keyless-tests.rs`,
`startup/home_network-tests.rs`; `crates/gateway-conformance/tests/security.rs`,
new `tests/security/own_names.rs`. `not-yet-built.txt` unchanged.

What's left: milestones 16.23 and 16.24 (section 5).

## Done: 16.23 The tray after a serving error, part a (milestone 16.23)

What the Gateway now does (item 1, S-1.28, S-1.1's errors, D-133):
- **The reason line.** When serving stops on an error with the tray
  shown, the status line still reads exactly `Error - serving stopped`,
  and a second greyed line right below it gives the reason in one short
  plain line: `Port 52011 is in use`, `The address <ip> is not on this
  computer`, `Port <n> cannot be used: access denied`, `Cannot listen on
  <address>` or `The listener stopped unexpectedly`. It never names a
  file path or a key. The full reason, with its causes, is in the log
  (`...; serving stopped, the tray shows it until Quit (<reason>)`).
  Settings stays greyed.
- **A bind failure at start-up shows the tray.** If the address cannot
  be bound (S-1.1 step 5), a launch that shows the tray (no arguments,
  `--browser`, `--login`) now shows it with those two lines and stays
  until Quit (or Ctrl+C or the console closing), then exits with a
  non-zero status. No `gateway.json` is written. With `--no-tray` or
  `--print-url` it still exits at once, non-zero.
- **Test builds** still show no icon, but keep a stand-in tray with no
  icon that stays as the real one does (accepted), so the outside tests
  see the stopped Gateway stay.
- Still as before (16.24 changes it): while it stays, the instance lock
  is kept until Quit.

Check by hand (the tray is an inside-tested exception): in a console
whose `USERPROFILE` is an empty temporary folder (so the real settings
are not touched), write `<that folder>\.runvil\gateway.toml` holding
`config-version = 0`, then `[server]` and `bind = "127.0.0.1:<port>"`
with a port another program already uses, and start the release build
there with no arguments.
The tray icon appears; its menu reads `Error - serving stopped`, then
`Port <n> is in use` greyed, with Settings greyed. Quit ends it.

Files: `crates/gateway/src/startup.rs`, `startup/tray.rs`,
`tray-tests.rs`, `startup/tray/icon.rs`, new `startup/stopped.rs` and
`stopped-tests.rs` (split inside the startup area; the hold moved there
from `tray.rs`, with its two tests); `crates/gateway/README.md`;
`crates/gateway-conformance/tests/startup.rs` (its bind-failure test now
runs with `--no-tray`), new `tests/serving_stopped.rs`;
`not-yet-built.txt` (S-1.28 partly built).

What's left: milestone 16.24 (letting go of the lock and `gateway.json`,
leaving when another Gateway starts), after the owner's answer on a
llama.cpp install still running.

## Done: 16.24 The tray after a serving error, part b (milestone 16.24)

What the Gateway now does (item 1, S-1.28, D-135, decision 485):
- **It lets go while it stays in the tray.** After serving stops on an
  error with the tray shown (a bind failure at start-up, or the listener
  stopping later), the Gateway stops its model servers and downloads,
  removes its `gateway.json` (another Gateway's is left alone) and lets go
  of the instance lock. The log says `let go of gateway.json and the
  instance lock, so a fresh Gateway can start`. Workshop's relaunch, or the
  owner starting the Gateway again, now brings up a fresh Gateway, which
  serves if the cause is gone.
- **It leaves when another Gateway starts.** Every tenth of a second it
  checks whether the lock is free, letting go again at once. As soon as
  another process holds it, it logs `another Gateway took the instance
  lock: this stopped one leaves the tray and exits`, removes its icon and
  exits with a non-zero status (accepted). So at most one Gateway icon
  shows. A launch that hits the brief check finds the lock held for a
  moment, waits like any second launch, and takes it.
- **A llama.cpp install still running (proposed decision, separate and
  easy to drop).** Before letting go of the lock, it waits for a llama.cpp
  install, update or switch still running to end, for at most 10 minutes
  (half the spec's longest request wait, the 20-minute first word, S-8.5).
  After that it lets go anyway. So a fresh Gateway's start-up repair never
  works on the llama.cpp folder while this one is still writing into it.
  `gateway.json` goes before this wait. Quit or Ctrl+C end the wait at once.
- Quit (or Ctrl+C or the console closing) still exits with a non-zero
  status. Without a tray it still logs and exits at once, non-zero. The
  stay itself has no time limit (D-135); every wait inside it has one.

Check by hand (the tray is an inside-tested exception), after 16.23's
check: while the stopped Gateway shows its tray, free the port (close the
other program), fix nothing else, and start the Gateway again. The new
one serves with its own icon, and the stopped one's icon goes within a
second.

Files: `crates/gateway/src/startup.rs` (the lock is handed to serving),
`startup/stopped.rs`, `stopped-tests.rs`, `startup/tray.rs` (comment);
`crates/gateway/README.md`; `crates/gateway-conformance/tests/serving_stopped.rs`;
`not-yet-built.txt` (S-1.28's line is gone: fully built).

What's left: nothing in this note's section 5. The owner's answer on the
llama.cpp wait (keep it, change its limit, or drop it).

**Review notes (16.24), left as they are:** a fresh Gateway that wins the lock rotates the log while the stopped one may still hold it open for up to about 100 ms; on Windows the rename can then fail, and the fresh Gateway notes "cannot rotate" and appends to the old log (cosmetic; it still starts). During the llama.cpp wait (at most 10 minutes) gateway.json is gone but the lock is held, so a launch in that window waits 30 s and fails, by design.
