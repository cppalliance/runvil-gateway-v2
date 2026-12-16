# Plan for feature 29a, part 29a-2: Anthropic, with the translation

Sprint 16, milestones 16.9 to 16.13 (draft by the plan helper, 2026-11-25;
not yet accepted). Mostly behind the scenes; one page milestone, which
waits for 34a's screens (16.5 to 16.8). Ends with a release build in which
you add Anthropic on the Remote page and chat with a Claude model from
Workshop (see "How you try it"); a Notepad build comes earlier, at 16.10.

## In short (for the owner)

The Gateway learns to talk to Anthropic (Claude). Workshop speaks OpenAI's
style; Anthropic speaks its own. So the Gateway translates each chat into
Anthropic's format, sends it with your Anthropic key, and translates the
answer back, word by word as it streams, including tool calls, Claude's
thinking text, and the token counts. Errors from Anthropic (rate limits,
"overloaded", a context too long) reach Workshop with Anthropic's own words.
Keys go only to Anthropic, are never logged and never shown.

Three more admin routes come with this part, behind the scenes (no screens
until feature 35): one for online model entries, one to read or change one
connection, and one place listing every saved key's state (never its value).

Once 34a's Remote page is built, Anthropic appears in its providers list
(today it is hidden, decision 451) and connects like the others.

## Already built (no work)

- `protocol = "anthropic"` is read and checked; `POST /admin/endpoints/anthropic`
  already stages Anthropic with protocol `anthropic` at
  `https://api.anthropic.com/v1` (S-16.25, S-16.27; 15.4). Its models are
  already listed in `GET /v1/models` (S-16.3). Chats to it answer 400
  `route_unsupported` today (decision 438).
- The online chat path (`chat/online.rs`, `chat/online/checks.rs`, 15.2):
  S-16.9's checks in order, the keyless refusal, the 10-second connect
  limit, redirects with the key dropped off the endpoint's place, the
  provider's error answer in the contract's shape with `Retry-After`
  (S-16.21's last row, S-8.31), no waiting line.
- The shared relay (`chat/upstream.rs`, `chat/stream.rs`, `chat/limits.rs`):
  keep-alives, early streams, the first-word and stall limits, stopping
  when the caller goes away, S-8.7's error events.
- The resource-route engine (`settings/resources/named.rs`, E-1.6) used by
  local models, aliases and profiles; staging, revisions, dry runs,
  structured errors, safe writes, encrypted keys, the change log.
- The fake provider (`gateway-fakes` `provider.rs`) with chosen answers
  (rules) and recorded requests, headers included.
- The page's rules (`web/src/services/providers.ts`): `HIDE_ANTHROPIC` and
  the connect step.
- No new libraries are expected (`serde_json`, `reqwest`, `tokio` and
  `futures-util` are already in use).

## Scope by spec ID

- **The request (16.9, 16.10):** S-16.15 (the whole table, `max_tokens`
  4096 by default, tools, `tool_choice`, pictures, merging); S-16.1's
  `anthropic-version: 2023-06-01` unless `headers` sets it; S-16.14's
  header rule only (`x-api-key`, `anthropic-version`, the endpoint's
  `headers`, no `Authorization`, nothing of the caller's), which S-16.15
  uses; S-16.6's `anthropic` key style; S-16.8 and S-16.9 for `anthropic`
  chats (no longer refused); S-16.11 to S-16.13 for Anthropic.
- **The reply (16.9, 16.10):** S-16.16 (plain), S-16.17 (stream: role,
  text, thinking as `reasoning_content`, tool calls and their arguments,
  `finish_reason`, the usage chunk when `stream_options.include_usage`,
  `[DONE]`), S-16.22 (Anthropic's half: its `error` event), S-16.23 (the
  stream reader, written once for Anthropic and Gemini), S-8.9 (characters
  split across chunks, in translated streams), S-16.21's translated rows
  (`upstream_transport`, `upstream_protocol`), S-16.10 and S-8.1, S-8.2,
  S-8.5 to S-8.7 for translated streams, S-8.31.
- **Admin routes (16.11, 16.12; decision 436):** E-1.9 (`/admin/models`),
  E-1.10 (`GET` and `PATCH /admin/endpoints/{id}`), E-1.14
  (`/admin/secrets`), with their parts of E-1.1, E-1.2, E-1.4 to E-1.6.
- **The page (16.13):** S-20.19 and S-20.20 for Anthropic (offered, and
  connected in its own format; question 1), decision 451's constant.
- **Required in every feature (R-7, D-108):** the cross-site check on the
  new admin routes (S-3.18, one test per route); every write staged and
  saved safely (S-2.33, through the existing staging); the time limits on
  calls to Anthropic (10 s to connect, S-8.5 and S-8.6, and the same limits
  while a plain reply is read whole for translation, decision 462).
- **Not in 29a-2:** `/v1/messages` and `/v1/messages/count_tokens` passed
  on natively (the route part of S-16.14, with S-4.6 to S-4.8 and S-5.7:
  feature 14, ROADMAP-ORDER.md's split); Gemini (S-16.18 to S-16.20 and
  Gemini's halves of S-16.6, S-16.22, S-16.23: 29a-3); S-16.33 to S-16.35
  (question 3); request ids and cancelling (feature 18); S-16.36 to
  S-16.54 (feature 30). Their lines stay in not-yet-built.txt.

## The milestones, in build order

Each is one helper session, test-first, ending with passing tests. Test
names start with the spec ID. Inside tests use no network; outside tests
(gateway-conformance) use the fake Anthropic server and temporary folders
only.

### 16.9, feature 29a part 29a-2 (a): the translation, behind the scenes
Plain functions with inside tests, no network, no route change:
- The request: an OpenAI chat body and the model's `upstream` give
  Anthropic's body (S-16.15, every row, with tests per row: system and
  developer joined, assistant text and `tool_use`, `tool` as
  `tool_result`, `data:` and other picture addresses, other known parts
  dropped, merging, the 4096 default, `stop`, tools even when empty,
  `tool_choice`'s four forms, other fields left out).
- The plain reply: Anthropic's message gives the chat completion (S-16.16).
- The stream reader (S-16.23): `\r\n` and `\r` as `\n`, blank-line events,
  `event:` names, several `data:` lines joined, comments ignored, a last
  block without its blank line, characters split across pieces arriving
  whole and bad bytes as U+FFFD (S-8.9). Written for any provider (Gemini
  reuses it in 29a-3).
- The stream translation (S-16.17): every row of the table, the tool
  index per block, the kept usage and `finish_reason`, the ending once
  (at `message_stop` or at the stream's end), the usage chunk only when
  asked; Anthropic's `error` event as one contract-shaped event with no
  `[DONE]` (S-16.22, the type list).
- Files, inside the `chat` area (decision 435): `chat/online/anthropic.rs`
  (the request), `chat/online/anthropic/reply.rs`,
  `chat/online/anthropic/stream.rs`, `chat/online/events.rs` (the reader).

### 16.10, feature 29a part 29a-2 (b): chats to Anthropic, and a build to try
- `POST /v1/chat/completions` to a model on an `anthropic` connection: after
  S-16.9's checks, the translated body goes to `<base_url>/messages` with
  `x-api-key`, `anthropic-version` and the endpoint's `headers` only
  (S-16.1, S-16.6, S-16.14's headers, S-16.11 to S-16.13); redirects as
  today (decision 461 for `anthropic-version`).
- The relay learns a translation step, so translated streams get the same
  keep-alives, early stream, first-word and stall limits, caller-gone stop
  and S-8.7 events as passed-on ones; a plain reply is read whole within
  the limits and translated (decision 462). `chat/stream.rs` (473 lines) is
  split inside the `chat` area to stay under 500 lines.
- S-16.21's translated rows: a body that breaks off is 502
  `upstream_transport`; one that is not JSON is 502 `upstream_protocol`
  (`could not read the reply from the provider for model <name>: ...`).
  Anthropic's own error answers keep their status, its `error.message`, and
  `Retry-After` (already built; tested for Anthropic's error body).
- The fake: `fake-provider` gets an Anthropic mode (`POST <any>/messages`):
  a plain message or an event stream made from the test's choice of text,
  thinking, tool calls, stop reason and usage; options to cut the stream
  into tiny pieces (inside a character, `\r\n` line ends), pause between
  events, end without `message_stop`, break off, send an `error` event, or
  answer a body that is not JSON. Only what Anthropic's API does (the
  fakes' rules).
- Outside tests, new file `tests/online_anthropic.rs`: what Anthropic
  receives (body, headers, no `Authorization`, no caller headers, no key
  without the Gateway's key), plain and streamed replies through C-4.2's
  rules (every chunk with `choices[].index`, tool-call pieces joining into
  a JSON object, the usage chunk, `[DONE]`), errors before and inside the
  stream (C-4.3, C-4.4), `Retry-After`, a late reply (504), a long steady
  thinking phase never cut (S-8.5, S-8.6; issue
  https://github.com/cppalliance/runvil/issues/70, R-93), the key never in
  the log (S-3.15).
- not-yet-built.txt: S-16.15, S-16.16, S-16.17 go; S-16.1, S-16.6, S-16.8,
  S-16.9, S-16.21, S-16.22, S-16.23 and S-8.9 keep only their Gemini or
  other-feature parts; S-16.14 says "partly built: the route (feature 14)".
- Ends with a release build you can try with Notepad (below).

### 16.11, feature 29a part 29a-2 (c): online model entries and one connection
- E-1.9 `/admin/models` on the shared engine: list, read one by `?name=`,
  `POST`, `PUT`, `PATCH`, `DELETE` (removing its aliases too), S-16.2's
  checks, 409 `model_entry_exists`, 404 `model_entry_not_found`, revisions,
  dry runs, structured errors, `pending` and `running` (E-1.6).
- E-1.10 `GET /admin/endpoints/{id}` (`endpoint` with the list's fields
  plus `headers`, hidden as `***`, and `pending`; `running`) and `PATCH`
  (merge patch of S-16.1's keys; a new `base_url` clears the key unless the
  same write carries a new one, D-78; S-16.24's address rule; decision
  467).
- Cross-site test per route; docs and the page's generated types
  (`cargo xtask docs`); outside tests in `tests/config/`. Files inside
  `settings/resources/` (a new `online_models.rs`; endpoints' child files).
  If the session runs long, the conductor may move E-1.10 into 16.12.

### 16.12, feature 29a part 29a-2 (d): every key in one place
- E-1.14 `GET /admin/secrets` (each secret's `status`, `hint`, `variable`,
  `used_by`, `changeable`, `pending`, as it will be after the staged edit),
  `PUT` and `DELETE /admin/secrets/{name}` for `endpoint.<id>.api_key`,
  `tools.web_search.api_key` and `hf.token` (`server.api_key` shown, 422
  when changed); staged on the same change as `/admin/hf/token` and the
  endpoint routes; saved encrypted at apply (S-2.13); 404
  `secret_not_found`; 400 for an empty value or one with a line break;
  `HF_TOKEN` deciding the token: 422 `set_by_environment` (decision 422);
  `{"variable": ...}` as question 2 settles.
- Tests that no answer, log line or change-log entry ever holds a value
  (S-2.12, S-3.15). Cross-site test per route; docs and generated types.

### 16.13, feature 29a part 29a-2 (e): Anthropic on the Remote page, and the build to try
Needs 34a's providers screen and Endpoints section built (16.5 to 16.8).
No new screen: Anthropic is in your mock's providers list.
- `HIDE_ANTHROPIC` goes; Anthropic is offered like the others (decision
  451 ends). Connecting it sends the key and the models, and the address
  question 1 settles (recommended: no `base_url`, so the Gateway uses its
  built-in Anthropic connection in Anthropic's own format); the "no
  OpenAI-compatible endpoint" refusal no longer applies to Anthropic.
- Unit tests (`npm run test:unit`, `npm run typecheck`); one browser test
  file (one Chrome, alarm on, run by the conductor in the push) with the
  real Gateway and the fake Anthropic server: connect, Apply, the model is
  in `/v1/models`, a streamed chat answers.
- If 34a's screens are not built yet, this milestone builds only the rules
  and their unit tests, and the browser test waits for 16.8.
- Then the release build for you to try (final build of 29a-2).

## Decisions proposed (numbered after decision 459)

460. **S-16.14's route stays with feature 14** (ROADMAP-ORDER.md's split):
     29a-2 builds only its header rule, which S-16.15 uses. Until feature
     14, `/v1/messages` is not served for any model.
461. **`anthropic-version` on redirects:** the default `2023-06-01` is sent
     on every hop (it names the format, it is no secret); a value from the
     endpoint's own `headers` goes only inside the endpoint's place, like
     its other headers (S-16.12).
462. **A plain reply to translate is read whole, at most 16 MiB** (the
     Harness client's own cap, C-4.5), within the first-word and stall
     limits; a larger one is 502 `upstream_protocol` ("... the reply is
     larger than 16 MiB"). Easy to change.
463. **Which translation runs follows the reply's `Content-Type`:** an
     event stream gets S-16.17, anything else S-16.16, as the passed-on
     relay already decides by `Content-Type`.
464. **In a translated stream any event from Anthropic counts as the first
     word** (as for passed-on online streams); keep-alive comments go only
     between chunks; an early stream's error is followed by `[DONE]`, as
     built (S-8.2).
465. **The tool index of an `input_json_delta`** is found through
     Anthropic's block `index` given at `content_block_start`; an unknown
     block gets 0 (S-16.17).
466. **Online model entries (E-1.9)** follow local model entries
     (decisions 417, 418): names matched exactly; a `name` in the body that
     differs from `?name=` is 400 (no renaming); the 409 checks every
     model kind's names; `DELETE` never touches the connection.
467. **One connection (E-1.10):** `id` can't change (400); only a new
     `base_url` clears the key (D-78); `protocol` and `headers` changes keep
     it; a header sent back as `"***"` keeps its value (decision 402); a
     header set to null is removed (RFC 7396).
468. **Secrets' names and `used_by` (E-1.14):** names exactly
     `server.api_key`, `endpoint.<id>.api_key`, `tools.web_search.api_key`,
     `hf.token`; `used_by` lists a connection's model names, and
     `["web_search"]`, `["hf"]`, `["server"]` for the others; `"***"` as a
     value keeps the key, as in every other route. Easy to change.

## Questions for the owner

**Answered by the owner, 2026-11-26 (decision 477):** 1 to 3 as
recommended; a user's empty message is left out of an Anthropic chat.

1. When you add Anthropic on the page, use its own format at its usual address (as the built-in list says), not the sheet's OpenAI-style address (as S-16.32 words it)? Recommend: its own format; the spec side is told.
2. The secrets route (E-1.14) can write a `${NAME}` variable reference, but your decision 398 allows references only by editing the file: refuse it there too? Recommend: refuse, as everywhere else.
3. S-16.33 to S-16.35 (provider abilities and suggested models, prices, the models.dev catalogue) say neither where the facts come from nor what the answers look like, and no screen shows them: build them now? Recommend: no; ask the spec side, and keep their lines in not-yet-built.txt.

## Things to watch (nothing to build; the spec settles them)

- Workshop's thinking switch (`chat_template_kwargs`) has no place in
  Anthropic's format and is left out (S-16.15), so a Claude model thinks
  only as it does by default; thinking text still shows. Per-connection
  thinking styles are feature 30 (S-16.51, S-16.53).
- With no `max_tokens` from the app, a reply stops at 4,096 tokens
  (S-16.15's number) with `finish_reason` `length`.
- Some of Anthropic's newest models refuse a `temperature`; the Gateway
  passes the app's fields on unchanged (S-16.8, K-73), so such a chat fails
  with Anthropic's own message. Workshop sends `temperature` only sometimes
  (C-4.1).

## Later list (proposed for LATER.md)

- Using a model's `max_output` instead of 4,096 when the app sends no
  length; turning Workshop's thinking switch into Anthropic's own setting
  (with feature 30).
- Anthropic's prompt caching and other Anthropic-only request fields
  through the OpenAI route.
- S-16.33 to S-16.35, if the spec side keeps them (question 3).

## How you try it

**After 16.13, on the page (needs 34a's Remote page; no command line, no
Notepad).** You need an Anthropic API key (console.anthropic.com).
1. Quit the Gateway from the Runvil tray icon (right-click, Quit), double-
   click `SWAP-IN-NEW-GATEWAY.cmd`, then start Workshop (it starts the
   Gateway).
2. Right-click the tray icon, choose Settings. Click Remote in the left
   rail, then "＋ Add a model", then Anthropic.
3. Tick one Claude model (its size says at least "32K ctx"), click "＋ Add
   selected", paste your key, click Connect, then Apply in the orange bar.
4. In Workshop, pick the model (its name starts with `anthropic/`) and
   chat. Thinking text, if any, shows apart from the answer.
To undo: Settings, Endpoints, Remove beside `anthropic`, then Apply; or
`SWITCH-BACK-GATEWAY.cmd`.

**Before the page exists (after 16.10), with Notepad, as in 29a-1.**
1. Swap in the new build with `SWAP-IN-NEW-GATEWAY.cmd`, as before.
2. Copy `%USERPROFILE%\.runvil\gateway.toml` somewhere safe, open it in
   Notepad and add at the end (your key in place of `sk-ant-...`):
   ```
   [[endpoint]]
   id = "anthropic"
   protocol = "anthropic"
   base_url = "https://api.anthropic.com/v1"
   api_key = "sk-ant-..."

   [[model]]
   name = "anthropic/claude-sonnet-5-5"
   upstream = "claude-sonnet-5-5"
   kind = "chat"
   context = 1000000
   thinking = "never"
   endpoints = ["anthropic"]
   ```
   (Any Claude model name from Anthropic's list works the same way.)
3. Save, quit the Gateway from its tray icon, start Workshop again, pick
   `anthropic/claude-sonnet-5-5` and chat.
4. If the model is missing, `%USERPROFILE%\.runvil\logs\gateway.log` names
   the problem; if Workshop shows Anthropic's message about `temperature`,
   try another Claude model (see "Things to watch"). To undo: put the copy
   back, or `SWITCH-BACK-GATEWAY.cmd`. The key is plain text in the file
   until you connect Anthropic on the page instead.

## Done: 29a-2 (a), the translation behind the scenes (milestone 16.9)

What the Gateway now has, behind the scenes (nothing uses it yet; chats
to Anthropic are still refused until 16.10):
- The request: an OpenAI-style chat becomes Anthropic's body, every row of
  S-16.15 (system turns joined, tool calls and results, pictures, merging,
  the 4096 default, stops, tools, the four tool choices, other fields left
  out).
- The plain reply: Anthropic's message becomes a chat completion (S-16.16).
- The stream reader, for any provider (S-16.23), with characters split
  across pieces arriving whole and bad bytes as U+FFFD (S-8.9).
- The stream translation (S-16.17), and Anthropic's `error` event as one
  error event in the contract's shape with no `[DONE]` (S-16.22).

Files (all inside the `chat` area, decision 435): `chat/online.rs` (two
module lines), new `chat/online/events.rs`, `chat/online/anthropic.rs`,
`chat/online/anthropic/reply.rs`, `chat/online/anthropic/stream.rs`, and
their test files beside them. not-yet-built.txt: S-8.9, S-16.15, S-16.16,
S-16.17, S-16.22 and S-16.23 are now "partly built" (what is left: using
them in the relay, 16.10; Gemini's halves, 29a-3; S-8.9's local uses).

Decisions taken (proposed, easy to change):
469. An assistant message whose content is a list goes through the part
     rows like any other (text and picture parts become blocks).
470. In a provider's stream, a line with no colon (a bare `data`) is
     ignored; only `data:` lines carry data. An empty `event:` name counts
     as no name (review fix).
471. `content` is `null` when the joined text is empty and there are tool
     calls (S-16.16).
472. Tool-call `arguments` that are not a JSON string become `{}`; a
     missing tool-call `id` or `name` is sent as `null`.

Open point (a question for the owner): a user turn whose content is `""`
becomes an empty text block, since S-16.15 drops empty strings only for
the assistant; Anthropic may refuse such a block.

Left for 16.10: sending the body to `<base_url>/messages` with the headers,
reading replies through these functions within the time limits, the
`upstream_transport` and `upstream_protocol` errors, the fake's Anthropic
mode and the outside tests.

## Done: 29a-2 (b), chats reach Anthropic end to end (milestone 16.10)

What the Gateway now does:
- A chat to a model on an `anthropic` connection is no longer refused.
  After S-16.9's checks, the translated body goes to `<base_url>/messages`
  with the key as `x-api-key`, `anthropic-version: 2023-06-01` (or the
  endpoint's own), the endpoint's `headers`, and nothing of the caller's;
  no `Authorization`. On a redirect that leaves the endpoint's place, the
  key and the endpoint's headers stay behind; the default version goes on
  every hop (decision 461).
- The answer comes back in OpenAI's shape: a plain reply read whole
  (at most 16 MiB) and translated; a stream translated chunk by chunk
  through the same relay as passed-on streams, so it gets the same
  keep-alives, early stream, first-word and stall limits, caller-gone
  stop and error events. A long steady thinking phase is never cut
  (bug report runvil#70). Thinking text arrives as `reasoning_content`.
- Errors: Anthropic's own error answers keep their status, its words and
  `Retry-After`; a reply that breaks off is 502 `upstream_transport`; one
  that is not JSON is 502 `upstream_protocol`; an `error` event in the
  stream ends it with one error event, no `[DONE]`.
- Keys are never logged (tested with the log at `debug`).

Files: `chat/online.rs` (the address, key style and version),
new `chat/online/translate.rs` (+ tests), `chat/upstream.rs` (`Fetched`
is now passed on, translated stream, or whole translated reply),
`chat/stream.rs` (the translation step; split: its error-event helpers
moved to new `chat/stream/errors.rs`), new `chat/stream-translate-tests.rs`;
the fake: `gateway-fakes/src/provider.rs` and new `provider/anthropic.rs`;
outside tests: new `tests/online_anthropic.rs` with its parts in
`tests/online_anthropic/` (split to stay under 500 lines).
not-yet-built.txt: S-16.1, S-16.15 and S-16.16 go; S-16.17 keeps only the
request id (feature 18, like S-16.7's line); S-8.7, S-8.9, S-16.6, S-16.8,
S-16.9, S-16.14, S-16.21, S-16.22 and S-16.23 keep only their Gemini or
other-feature parts.

Decisions taken (proposed, easy to change):
473. A plain reply whose first bytes are late is 504 `first_token_timeout`
     (S-8.5's rule for late headers); one that stalls while it is read
     whole is 504 `stream_stall_timeout` ("the reply stalled for N s").
     The spec is silent here: S-8.6 says a plain reply is cut off, but a
     translated one has sent nothing yet, and S-16.21 names no status for
     it.
474. When the endpoint's `headers` set `anthropic-version`, a redirect
     outside its place sends the default `2023-06-01` instead (decision
     461's reading).
475. A key that no header can carry is not sent; the provider then refuses
     (S-16.13's path).
476. When a connection's own `headers` name the key's header (`x-api-key`
     for Anthropic, `Authorization` for OpenAI-style) or `Content-Type`,
     the Gateway's value replaces it, so each goes once; without a usable
     key, such a header is sent as written. An `anthropic-version` in
     `headers` replaces the default (S-16.1). The spec (S-16.6, S-16.13,
     S-16.14) is silent on a header named twice. Review fix.

Review fixes (after the first review): outside tests for decision 473
(late and stalled plain bodies), for redirects (a same-place 307 and 308
send the key and body again; a 301 and 302 become a `GET` without a body;
a metadata address, `localhost` by another name and another port are
refused with `upstream_connect`), and for decision 476. A redirect to
another host or from `https` to `http` can't be faked from outside (the
fake serves plain `http` on this computer), so inside tests in
`chat/online-tests.rs` cover the headers sent there. The headers of a
request are now built in one place (`outgoing_headers` in
`chat/online.rs`). The fake got `first_pause_ms`.

Known, not changed: a `"stream": true` chat whose provider answers with a
plain (not event-stream) reply after the early stream has opened (S-8.2)
gets that reply's JSON inside the event stream, as on the OpenAI-style
path. Anthropic answers a streamed request with an event stream, so this
needs a provider that ignores `stream`.

What's left: the admin routes (16.11, 16.12) and the page (16.13).

### How you try it (Notepad build, after 16.10)
As "Before the page exists" above: swap in the new build with
`SWAP-IN-NEW-GATEWAY.cmd`; copy `%USERPROFILE%\.runvil\gateway.toml`
somewhere safe; in Notepad add the `[[endpoint]]` (`protocol =
"anthropic"`, your `sk-ant-...` key) and the `[[model]]` shown there;
save, quit the Gateway from its tray icon, start Workshop, pick
`anthropic/claude-sonnet-5-5` and chat. Thinking text, if any, shows
apart from the answer. To undo: put the copy back, or
`SWITCH-BACK-GATEWAY.cmd`.

## Done: 29a-2 part (milestone 16.11)

What the Gateway now does (behind the scenes; no screens until feature 35):
- **Online model entries (E-1.9), `/admin/models`.** Lists every
  `[[model]]` entry as it will be once applied, with `pending` (added,
  changed, removed); `?name=` reads one, with `running`. `POST` adds an
  entry (201), `PUT` replaces one, `PATCH` changes some keys, `DELETE`
  removes one together with every alias pointing at it (the connection is
  kept). All stage only, need the revision, take `?dry_run=true` and run
  S-16.2's checks. A name any model entry already has is 409
  `model_entry_exists`; no such entry is 404 `model_entry_not_found`;
  entries are never renamed (400).
- **One connection (E-1.10), `GET` and `PATCH /admin/endpoints/{id}`.**
  The read shows the list's fields plus `headers` (each value `***`),
  `pending` and `running`; the key only as `status` and `hint`. The patch
  is a JSON merge patch: headers merge, `null` removes, `***` keeps. The
  `id` cannot change (400); a new address is checked as S-16.24 says for a
  route (400) and clears the saved key and the hidden header values unless
  the same patch carries new key text (D-78); `protocol` and `headers`
  changes keep the key. No such connection is 404 `endpoint_not_found`.
- Both refuse another website (S-3.18) and keep keys and header values out
  of answers, errors and the log. A change applied takes effect with no
  restart (tested with the fake Anthropic provider).

Files: `settings/resources/named.rs` and `named/routes.rs` (the shared
engine learns names by `?name=`, a wider 409 check and what a removal also
removes), new `online_models.rs` (+ tests) and `online_models/routes.rs`;
`endpoints.rs` (the address check shared), new `endpoints/change.rs`
(+ tests), `endpoints/one.rs` and `endpoints/one/routes.rs` (routes are
signed up only in a routes.rs); `endpoints/routes.rs` and
`local_models/routes.rs` (helpers made shared), `aliases.rs`,
`profiles.rs`; 12 new example files; `docs/openapi.json` and
`web/src/types`; route table test; outside tests: new
`tests/config/online_models.rs` and `tests/config/one_endpoint.rs`, and the
new routes added to `security.rs` and `security/cross_site.rs`.
not-yet-built.txt: E-1.9 and E-1.10 go; E-1.1, E-1.2, E-1.4, E-1.5 and
E-1.6 no longer name them.

Decisions taken (proposed, easy to change):
- A `PATCH` that changes `base_url` without new key text is staged with
  the key `missing` (E-1.10's and S-2.7's words, D-78), not refused as
  S-16.27's connect refuses it.
- A new `base_url` in a `PATCH` is written with the spaces around it
  removed.

Review fixes: a trailing `/` added to or removed from an address is the
same address everywhere a staged edit compares addresses (the key, the
hidden header values, a kept `${NAME}` reference, and S-16.24's "already
in the file" rule), as `POST /admin/endpoints/{id}` already compared them
(S-16.1); any other change (scheme, host, port, path) still clears the key
and the hidden header values (`settings/stage/secrets.rs`,
`hidden_values.rs`, `references.rs`, `settings/online.rs`). Added tests:
only the scheme, port or path changed; `"***"` sent with a moved address;
a dry run with new key text and the review after a move show no key or
header value.

What's left: E-1.14 (16.12) and the page (16.13).

## Done: 29a-2 part (milestone 16.12)

What the Gateway now does (behind the scenes; no screens until feature 35):
- **Every key in one place (E-1.14), `/admin/secrets`.** `GET` lists
  `server.api_key`, each connection's `endpoint.<id>.api_key`,
  `tools.web_search.api_key` and `hf.token`, each with `status` and
  `hint` as they will be once the staged edit is applied (never the
  value), `variable` (the name a lone `${NAME}` in the file gives),
  `used_by`, `changeable` and `pending`, with the revision (also in
  `ETag`).
- `PUT /admin/secrets/{name}` with `{"value": ...}` stages a new key,
  saved encrypted at the apply exactly as typed, `$$` included (decision
  486), spaces included; a line break anywhere is refused (E-1.14);
  `"***"` keeps the key and never copies another's; only the token is
  trimmed and limited, as S-17.8 says. `{"variable": ...}` writes `${NAME}` only where the
  settings already hold that same reference, otherwise it is refused like
  every new reference (decision 477). `DELETE` clears the key from the
  file and the store. Both need the revision, take `?dry_run=true`, join
  the same staged change as `/admin/hf/token` and the endpoint routes,
  and are logged in the change log without any value.
- Refusals: 404 `secret_not_found` (an unknown name or connection); 422
  `config_write_rejected` for `server.api_key`; 400 for an empty value
  (spaces only included), one with a line break anywhere, both fields or
  neither; 422 `set_by_environment` for new token text while `HF_TOKEN`
  decides it (S-2.7: `"***"` keeps the saved token and a `DELETE` still
  stages; a reference goes to the reference check); 422
  `config_write_rejected` for `"***"` with no key of its own; 404 for a
  connection the staged edit removes; 422 for the web search's key
  while gateway.toml has no `[tools.web_search]`. Each refusal points at
  `/value` or `/variable` (E-1.5). Another website is refused (S-3.18).
- A key set here, applied, reaches the provider exactly as typed (tested
  with the fake Anthropic provider); no answer, file, log line or
  change-log entry holds it.

Files: new `settings/resources/secrets.rs` (+ tests), `secrets/answers.rs`,
`secrets/list.rs` (split to stay under 500 lines), `secrets/routes.rs`;
`settings/resources.rs` (one module line); `endpoints/keys.rs` now uses
the secrets' key reading instead of its own copy; 4 new example files;
`docs/openapi.json` and `web/src/types`; the route table test; outside
tests: new `tests/config/secrets.rs` and `tests/config/secret_refusals.rs`
(split to stay under 500 lines), and the routes added to
`security.rs` and `security/cross_site.rs`. not-yet-built.txt: E-1.14
goes; E-1.1, E-1.2, E-1.4, E-1.5 and E-1.6 no longer name E-1.14, nor
the Hugging Face token route, built in sprint 14.

Decisions taken (accepted by the conductor):
- `PUT` and `DELETE` both answer with the secret's entry (`DELETE`'s shows
  `missing`).
- A value is kept exactly as typed, spaces included (decision 486); a
  line break anywhere, the end included, is refused (E-1.14); only
  `hf.token` is trimmed, as S-17.8 says (review fix, replacing the
  earlier trimming). A value of spaces only counts as empty (400).
- Secret names take any connection id S-16.1 allows (text that is not
  empty, dots and spaces included): `endpoint.<id>.api_key` with `<id>`
  everything between the first `endpoint.` and the last `.api_key`
  (review fix).
- `variable` is filled only for a lone `${NAME}`.
- `used_by` lists the models whose first connection it is, of every kind.
- A connection the staged edit removes is still listed, `pending:
  "removed"`, not changeable.
- `server.api_key` shows the key in effect; its `pending` is always null.
- `pending` is `added` or `removed` when a review row is about the key
  and it gains or loses a value, `changed` when it keeps one, else null.

Proposed decision (easy to change): setting the web search's key while
gateway.toml has no `[tools.web_search]` section is refused with 422
`config_write_rejected` (pointing at `/value` or `/variable`): S-2.6
shows a saved web search key only with its section, so a key staged
without one would be dropped silently by the next write. Clearing it is
still staged.

What's left: the page (16.13).

## Done: 29a-2 part (milestone 16.13)

Feature 29a, part 29a-2 (e). Built 2026-11-26 (sprint 16) by a build
helper; not yet reviewed; browser tests written, not yet run (the
conductor runs them).

What the Gateway and the page now do:
- **Anthropic is offered on Add a model, Remote** (decision 451 ends;
  `HIDE_ANTHROPIC` and the greyed state are gone). Its mark stays two
  letters (decision 478). "＋ Add selected" opens the same key box; Connect
  stages `POST /admin/endpoints/anthropic` with only the typed key and the
  ticked models, no address, so the Gateway connects it at its own address
  (or the connection's own, when gateway.toml already has one) in
  Anthropic's format (decision 477, question 1). The "no OpenAI-compatible
  endpoint" refusal no longer applies to Anthropic. No new control.
- Which providers are offered: every provider whose built-in format is
  OpenAI's (as before: one with no OpenAI-style address stays listed and
  is refused when added) or Anthropic's; a provider whose built-in format
  is another of its own is offered the OpenAI way when the sheet gives an
  OpenAI-style address (decision 482: Gemini keeps working through its
  OpenAI-style connection), else left out, as 16.7 did.
- **A user's empty message is left out of an Anthropic chat** (decision
  477, SPEC-QUESTIONS.md row 44), as an assistant's already was.

Files: `crates/gateway/src/chat/online/anthropic.rs` (+ tests);
`web/src/services/providers.ts` (`formatOf`, `offerOf`, `connectStep`)
and its test; `web/src/screens/providers/` controller, view, draw-list,
providers.css, with the controller and view tests; `web/dist/` rebuilt;
outside tests: `tests/online_anthropic/sending.rs` (the empty message) and
new `tests/online_anthropic/connect.rs` (Anthropic connected exactly as
the page sends it, applied, listed, a streamed chat answered); the
browser tests' harness: `browser-gateway.rs` split (its fake provider
moved to new `browser-gateway/fake_provider.rs`, to stay under 500
lines), whose sheet now also has Anthropic (no OpenAI-style address),
written by hand into gateway.toml like Fake AI, answered as Anthropic;
`web/tests/harness/gateway.ts` (`FAKE_ANTHROPIC_REPLY`); browser tests:
`providers.spec.ts` (Anthropic listed), `connect.spec.ts` (2 new, both
modes: connected with no address), `connect-end-to-end.spec.ts` (1 new:
connect Anthropic on the page, Apply, `/v1/models`, a streamed chat,
what the fake Anthropic got). PLAN-34a.md's "How you try it" lists
Anthropic. not-yet-built.txt: unchanged (S-20.19 and S-20.20 wait for
the browser run).

What's left: the browser run (the conductor), the review, and the release
build for the owner to try ("How you try it", after 16.13, above).
