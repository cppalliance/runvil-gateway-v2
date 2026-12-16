# Plan for feature 29a, part 29a-3: Gemini, in Google's own format, with the translation

Sprint 21, milestones 21.1 to 21.3 (draft by the plan helper, 2026-11-29;
not yet accepted). Two milestones behind the scenes, then one page
milestone. Ends with a release build in which you add Google Gemini on the
Remote page and chat with a Gemini model from Workshop in Google's own
format (see "How you try it"); a Notepad build comes earlier, at 21.2.

Your words for sprint 21 (decision 627): "Google's own format, including
streaming and tools, then adding it on the Remote page." Code kept small:
the Gemini parts reuse what Anthropic's translation already built (the
stream reader, the relay's translation step, the whole-reply reading, the
error event), and add only what is Gemini's own.

## The conductor's rulings (2026-11-29)

- **Question 1 is answered by your own words for sprint 21** (decision 627:
  "Google's own format, including streaming and tools, then adding it on
  the Remote page"): yes, the Remote page adds Gemini in Google's own
  format. The spec side is told (embeddings and Responses are refused on
  such a connection).
- **Questions 2 and 3:** builders follow the recommendations (messages with
  empty text left out; the stream error's name read from `status`) until
  you answer. **Answered (the owner, 2026-11-30, decision 630):** keep
  both as built; the spec side confirms (SPEC-QUESTIONS row 84).

## In short (for the owner)

Today Gemini works through Google's OpenAI-style address (decision 482).
This part teaches the Gateway Google's own Gemini format: each chat from
Workshop is translated into Google's shape, sent with your Google key, and
the answer is translated back, word by word as it streams, including tool
calls, Gemini's thinking text (when Google sends it) and the token counts.
Google's errors (quota, a bad request, "unavailable") reach Workshop with
Google's own words. Keys go only to Google, are never logged and never
shown.

Then the Remote page connects Google Gemini in its own format (question 1,
answered by decision 627).
Nothing new on the page: Google Gemini is already in the providers list;
only what Connect sends changes.

## Already built (no work)

- `protocol = "gemini"` is read and checked in gateway.toml (S-16.1); its
  models are listed in `GET /v1/models` (S-16.3). Chats to them answer 400
  `route_unsupported` today (`chat/online.rs`, decision 438); the other
  routes are refused for Gemini as S-16.4 says.
- S-16.9's checks, in order, for every protocol (`chat/online/checks.rs`).
- The shared relay with its translation step (`chat/stream.rs`,
  `chat/upstream.rs`: `Fetched::Translated` and `Fetched::Whole`):
  keep-alives, early streams, the first-word and stall limits, stopping when
  the caller goes away, S-8.7's events (16.10).
- The whole-reply reading for translation: at most 16 MiB within the time
  limits, `upstream_transport` and `upstream_protocol` (decisions 462, 473;
  `chat/online/translate.rs`, written for Anthropic).
- The provider stream reader (S-16.23) with split characters (S-8.9),
  written for any provider (`chat/online/events.rs`), and the error event in
  the contract's shape for a status (`error_event`, S-16.22).
- The provider's own error answers (any non-2xx): status kept, its
  `error.message` (Google's error body has one), `Retry-After` (S-16.21's
  last row, S-8.31).
- Redirects with the key and headers kept inside the endpoint's place
  (S-16.12, decisions 461, 476), the 10-second connect limit, proxies.
- The fake provider (`gateway-fakes` `provider.rs`) with rules and recorded
  requests (headers and the query included).
- The page: Google Gemini is listed and offered on Add a model, Remote, at
  its OpenAI-style address (`web/src/services/providers.ts`, `OFFER_GEMINI`,
  decision 477); the key box and Connect (S-20.19, S-20.20; 16.13 for
  Anthropic's own format, which Gemini follows).
- No new libraries (`serde_json`, `reqwest`, `tokio`, `futures-util` are in
  use).

## What's needed, by spec ID

- **The request (21.1, 21.2):** S-16.18, every row: `systemInstruction`,
  `model` and `user` roles, tool calls as `functionCall`, `tool` turns as
  `functionResponse` (the earlier call's name found by `tool_call_id`),
  `data:` pictures as `inline_data`, merging, `generationConfig` (left out
  when empty), `tools` as `functionDeclarations` with the cleaned schema,
  `toolConfig`'s three forms; the address `<base_url>/models/<upstream>:generateContent`,
  or `:streamGenerateContent?alt=sse` when `stream` is `true`; S-16.6's
  `gemini` key style (`x-goog-api-key`, today wrongly `Authorization`, never
  used since Gemini chats are refused); S-16.8 and S-16.9 for `gemini`
  chats (no longer refused); S-16.11 to S-16.13 for Gemini.
- **The reply (21.1, 21.2):** S-16.19 (plain), S-16.20 (stream: role,
  thought parts as `reasoning_content`, text, whole tool calls with
  `call_<i>` ids counted across the stream, the kept reason and usage, the
  ending once, the usage chunk when asked and seen, `[DONE]`), S-16.22
  (Gemini's half: an event with an `error` object), S-16.23 and S-8.9 for
  Gemini's streams, S-16.21's translated rows for Gemini, S-16.10, S-8.1,
  S-8.2, S-8.5 to S-8.7 for Gemini's streams.
- **The page (21.3):** S-16.25 and S-20.20 for Google Gemini, connected in
  its own format (question 1); decision 477's `OFFER_GEMINI` goes.
- **Required in every feature (R-7, D-108):** no new route, so no new
  cross-site test (S-3.18); the connect is staged and saved safely by the
  existing route (S-2.33); the time limits on calls to Google (10 s to
  connect, S-8.5, S-8.6, and the same limits while a plain reply is read
  whole, decision 462).
- **Not in 29a-3:** thinking settings sent to Google and its hidden
  thinking markers kept between turns (S-16.51, S-16.53: feature 30);
  Claude Code's and Codex's formats for Gemini (S-16.44: feature 30);
  embeddings through Google's own format (S-16.4 refuses them); request ids
  and cancelling (feature 18). Their lines stay in not-yet-built.txt.

## The milestones, in build order

Each is one helper session, test-first, ending with passing tests. Test
names start with the spec ID. Inside tests use no network; outside tests
(gateway-conformance) use the fake Gemini server and temporary folders
only.

### 21.1, feature 29a part 29a-3 (a): the translation, behind the scenes
Plain functions with inside tests, no network, no route change:
- The request: an OpenAI chat body gives Google's body (S-16.18, tests per
  row: system and developer joined with a blank line, assistant text and
  tool calls, arguments that are not JSON as `{}`, a `tool` turn's name
  from the earlier call or `""`, `data:` and other picture addresses, a
  string `image_url` dropped, empty part lists skipped, same-role merging,
  `temperature`/`top_p`/`maxOutputTokens` (`max_completion_tokens` first)/
  `stopSequences` always a list, `generationConfig` left out when none,
  tools with the cleaned schema (the five keys removed at every depth, in
  lists and as property names; `parameters` only when an object),
  `tool_choice`'s forms, `model`, `stream` and other fields left out).
- The plain reply: Google's reply gives the chat completion (S-16.19:
  `chatcmpl-gemini-<seconds>`, thought and text parts apart, `null` content
  with calls, `call_<i>`, the `finishReason` table, usage).
- The stream translation (S-16.20): every step in order, non-JSON data
  ignored, the ending once at the stream's end, the usage chunk only when
  asked and seen; an event with an `error` object as one contract-shaped
  event with no `[DONE]` (S-16.22's Google names; question 3).
- Reuse, not copies: the stream reader as it is; the usage and chunk
  helpers shared with Anthropic's (moved to a shared file inside
  `chat/online/` if needed); the error rule written once for both
  providers (Anthropic's `type` and Google's names).
- Files, inside the `chat` area: `chat/online/gemini.rs` (the request),
  `chat/online/gemini/reply.rs`, `chat/online/gemini/stream.rs`, and test
  files beside them.

### 21.2, feature 29a part 29a-3 (b): chats to Gemini, and a build to try
- `POST /v1/chat/completions` to a model on a `gemini` connection: after
  S-16.9's checks, the translated body goes to the address of S-16.18 with
  `x-goog-api-key` and the endpoint's `headers` only (S-16.6, S-16.11 to
  S-16.13); redirects as today, the query kept (decision G1 for the model's
  name in the address).
- `chat/online/translate.rs` serves both providers: which translation runs
  still follows the reply's `Content-Type` (decision 463); the Gemini
  branch in `chat/online.rs` is a few lines (the file is 438 lines; split
  inside the `chat` area if it passes 500).
- Errors as for Anthropic: Google's own error answers keep their status,
  `error.message` and `Retry-After` (tested with Google's error body); a
  body that breaks off is 502 `upstream_transport`, one not JSON is 502
  `upstream_protocol`.
- The fake: `fake-provider` gets a Gemini mode (`POST <any>/models/<m>:generateContent`
  and `:streamGenerateContent?alt=sse`): a plain reply or an event stream
  made from the test's choice of text, thought parts, function calls,
  finish reason and usage; cut into tiny pieces (inside a character, `\r\n`
  line ends), a pause between events, a break-off, an `error` object in the
  stream, a body that is not JSON. Only what S-16.18 to S-16.20 describe
  (the fakes' rules). New file `gateway-fakes/src/provider/gemini.rs`.
- Outside tests, new `tests/online_gemini.rs` with parts in
  `tests/online_gemini/`: what Google receives (address with and without
  `?alt=sse`, body, `x-goog-api-key`, no `Authorization`, no caller
  headers), plain and streamed replies through C-4.2's rules (every chunk
  with `choices[].index`, tool calls as a JSON object, the usage chunk,
  `[DONE]`), errors before and inside the stream (C-4.3, C-4.4),
  `Retry-After`, a late reply (504), a long steady stream never cut (S-8.5,
  S-8.6), the key never in the log (S-3.15).
- not-yet-built.txt: S-16.18, S-16.19, S-16.20, S-16.8 and S-16.9 go;
  S-16.6 keeps embeddings and rerank (feature 21); S-16.21, S-16.22,
  S-16.23 go if nothing else is left in them; S-8.9 keeps its local parts.
- Ends with a release build you can try with Notepad (below).

### 21.3, feature 29a part 29a-3 (c): Gemini on the Remote page, and the build to try
No new screen or control: Google Gemini is already in the mock's and the
approved Remote sketch's providers list (sketches/remote-page-v2.html), so
no sketch is needed. As question 1 settles (recommended: its own format):
- The Gateway's built-in list (`settings/resources/endpoints.rs`,
  `BUILT_IN`, S-16.25): `gemini` becomes protocol `gemini` at
  `https://generativelanguage.googleapis.com/v1beta`; `GET
  /admin/endpoints`' `supported` shows it.
- The page (`web/src/services/providers.ts`): Connect for Google Gemini
  sends only the typed key and the ticked models, no address, as Anthropic
  does, so the Gateway connects it at its own address in Google's format;
  `OFFER_GEMINI` and its special case go (less code). A Gemini connection
  already in the settings keeps its own address and format (decision 449).
- Unit tests (`npm run test:unit`, `npm run typecheck`); an outside test in
  `tests/online_gemini/connect.rs`: Gemini connected exactly as the page
  sends it, applied, listed, a streamed chat answered; one browser test
  (one Chrome, alarm on, run by the conductor in the push) with the real
  Gateway and the fake Gemini server added to the browser harness's sheet:
  connect, Apply, the model in `/v1/models`, a streamed chat answers.
  `web/dist/` rebuilt.
- Then the release build for you to try (final build of 29a-3).

## Decisions proposed (the conductor's; the conductor numbers them when accepted)

- **G1. The model's name in the address:** `upstream` goes after `models/`
  as written, with any character an address can't carry in its path
  (`?`, `#`, `%`, spaces and the like) percent-encoded, so a name can never
  change the query or the place the key goes; `/` is kept. The spec only
  writes `<base_url>/models/<upstream>`.
- **G2. `created` and the id's seconds** are fixed when the reply starts,
  as for Anthropic.
- **G3. In a Gemini stream any event counts as the first word** (decision
  464's rule); keep-alive comments only between chunks.
- **G4. A plain reply to translate** follows decisions 462 and 473 (16 MiB,
  504 for late or stalled bodies).
- **G5. Picture parts:** an `image_url` whose `url` is a `data:` address
  with no `;base64` is dropped, like any other address (S-16.18 names only
  `data:<type>;base64,<data>`).

## Questions for the owner (builders follow the recommendation until answered)

1. When you add Google Gemini on the Remote page, connect it in Google's own
   format at Google's own address, instead of the OpenAI-style address the
   spec's built-in list gives (S-16.25 and S-20.20 say Google's own format
   is chosen only by editing gateway.toml)? A Gemini connection in Google's
   format answers chats only: embeddings and the Responses and old-style
   completion routes are refused for it (S-16.4), where the OpenAI-style
   address passes them on. Recommend: yes, its own format, as you asked
   (decision 627), like Anthropic (decision 477); a connection made the old
   way keeps working as it is; the spec side is told (SPEC-QUESTIONS.md).
2. A message whose text is empty (`""`): leave it out of a Gemini chat, as
   decision 477 does for Anthropic? S-16.18 would send an empty text part,
   which Google may refuse. Recommend: yes, leave it out, the same as
   Anthropic; the spec side is told.
3. Inside a stream, Google's error names (`RESOURCE_EXHAUSTED`,
   `UNAUTHENTICATED`, ...) count when the error has no number (S-16.22),
   but the spec doesn't say which field of Google's error holds the name.
   Recommend: read it from the error's `status` field (Google's errors
   usually also carry the number, which is read first); the spec side is
   asked to confirm.

## Things to watch (nothing to build; the spec settles them)

- The Gateway asks Google for no thinking settings (S-16.18 has no row for
  them), so Gemini's thinking text shows only when Google sends it.
  Thinking settings per connection are feature 30 (S-16.51).
- Tool use over several turns with Google's newest thinking models may be
  refused by Google until Gemini's hidden thinking markers are sent back
  (S-16.53, feature 30). One-turn tool calls work.
- Only the first answer candidate is read (S-16.19): a question Google
  blocks before answering comes back as an empty answer with
  `finish_reason` `stop`.
- Tool-call ids are made up (`call_0`, `call_1`, ...) and picture links that
  are not `data:` addresses are dropped (KNOWN-ISSUES.md).
- With no `max_tokens` from the app, Google's own default length applies
  (S-16.18 sets none).
- Every test uses the fake Google server; a real-key check is by hand
  (QA.md Q-47).

## Later list (proposed for LATER.md)

- Gemini's thinking switch and effort (with feature 30, S-16.51).
- Embeddings through Google's own format, if wanted (S-16.4 refuses them
  today).

## How you try it

**After 21.3, on the page (no command line, no Notepad).** You need a
Google Gemini API key (from Google AI Studio).
1. Quit the Gateway from the Runvil tray icon (right-click, Quit), double-
   click `SWAP-IN-NEW-GATEWAY.cmd`, then start Workshop (it starts the
   Gateway).
2. Right-click the tray icon, choose Settings, then click Remote in the
   left menu. If a `gemini`
   connection is already listed (made the OpenAI way before), click Remove
   beside it and Apply first, so the new one uses Google's own format.
3. Click "＋ Add a model", then Google Gemini. Tick one chat model, click
   "＋ Add selected", paste your key, click Connect, then Apply in the
   orange bar.
4. In Workshop, pick the model (its name starts with `gemini/`) and chat;
   try a question that makes it use a tool, and a streamed answer.
To undo: on Remote, Remove beside `gemini`, then Apply; or
`SWITCH-BACK-GATEWAY.cmd`.

**Before the page step (after 21.2), with Notepad, as in 29a-2.**
1. Swap in the new build with `SWAP-IN-NEW-GATEWAY.cmd`, as before.
2. Copy `%USERPROFILE%\.runvil\gateway.toml` somewhere safe, open it in
   Notepad and add at the end (your key in place of `AIza...`, and in place
   of `MODEL` a Gemini chat model's name exactly as Remote's Add a model
   lists it under Google Gemini):
   ```
   [[endpoint]]
   id = "google"
   protocol = "gemini"
   base_url = "https://generativelanguage.googleapis.com/v1beta"
   api_key = "AIza..."

   [[model]]
   name = "google/MODEL"
   upstream = "MODEL"
   kind = "chat"
   context = 128000
   thinking = "never"
   endpoints = ["google"]
   ```
3. Save, quit the Gateway from its tray icon, start Workshop again, pick
   `google/MODEL` and chat.
4. If the model is missing, `%USERPROFILE%\.runvil\logs\gateway.log` names
   the problem. To undo: put the copy back, or `SWITCH-BACK-GATEWAY.cmd`.
   The key is plain text in the file until you connect Gemini on the page
   instead.

## Risks

- Question 1's trade: in Google's own format a Gemini connection serves
  chats only (S-16.4); an embedding model ticked for it is listed but
  refused.
- No real Google key is used in the tests; the fake follows the spec's
  description, which is the only source (Google's documentation is not on
  the reading list). A difference with the real API shows only in your try.
- `chat/online.rs` is near the 500-line limit; 21.2 may split it inside the
  `chat` area (no approval needed).

## Done: 29a-3 (a), the translation behind the scenes (milestone 21.1)

What the Gateway now has: Gemini's translation as plain functions, not yet
used by any route (chats to Gemini are still refused until 21.2):
- the request (S-16.18): every row of the table, the schema cleaned at every
  depth, and the address (`:generateContent`, or
  `:streamGenerateContent?alt=sse`), the model's name percent-encoded
  (decision G1); an empty text is left out (question 2);
- the plain reply (S-16.19) and the stream (S-16.20), with an `error` object
  in the stream as one contract-shaped event and no `[DONE]` (S-16.22; the
  name read from `status` when there is no number, question 3).

Shared with Anthropic's translation, not copied: the stream reader as it
is; the chat-field helpers, `usage`, the chunk and usage-chunk writers and
the stream-error rule moved into the new `chat/online/shapes.rs` (a split
inside the `chat` area). Anthropic's tests pass unchanged.

Files: new `chat/online/shapes.rs`, `chat/online/gemini.rs`,
`chat/online/gemini/reply.rs`, `chat/online/gemini/stream.rs` and their
test files (`gemini-tests.rs`, `gemini-fields-tests.rs`,
`gemini/reply-tests.rs`, `gemini/stream-tests.rs`); changed
`chat/online.rs` (module lines), `chat/online/anthropic.rs`,
`anthropic/reply.rs`, `anthropic/stream.rs`; not-yet-built.txt (S-16.18 to
S-16.20 "partly built").

Left for 21.2: sending it to Google (route, `x-goog-api-key`, the fake
Gemini server, outside tests), and removing the not-yet-built lines.

## Done: 29a-3 (b), chats to Gemini (milestone 21.2)

What the Gateway now does: a chat (`POST /v1/chat/completions`) to a model
on a `gemini` connection is no longer refused. After S-16.9's checks it is
translated (21.1) and sent to `<base_url>/models/<upstream>:generateContent`,
or `:streamGenerateContent?alt=sse` when streamed, with the key only as
`x-goog-api-key` (never `Authorization`) and only inside the endpoint's
place: a redirect that leaves it drops the key and the endpoint's headers.
Google's answer comes back translated, plain or word by word, within the
same time limits as Anthropic's; Google's error answers keep their status,
words and `Retry-After`; the key never reaches the log.

Code: `chat/online.rs` (the Gemini branch, the key style),
`chat/online/translate.rs` (one translation path for both providers, each
through a small `Provider` trait). The fake provider has a Gemini mode
(`gateway-fakes/src/provider/gemini.rs`); its pacing (pieces, pauses,
break-off) moved out of `anthropic.rs` into `provider/pacing.rs` so both
modes share it (a split inside the fakes). New outside tests:
`tests/online_gemini.rs` and `tests/online_gemini/` (16 tests).
not-yet-built.txt: S-16.8, S-16.9, S-16.18, S-16.19, S-16.21 to S-16.23
gone; S-16.6 keeps embeddings and rerank; S-16.20 keeps the request id
(feature 18, as S-16.17); S-8.9 keeps its local parts.

Left: 21.3 (Gemini on the Remote page); the Notepad build to try is the
conductor's.

## Done: 29a-3 (c), Gemini on the Remote page (milestone 21.3)

What the Gateway now does: Google Gemini's built-in connection is Google's
own format at `https://generativelanguage.googleapis.com/v1beta` (decision
627), so `GET /admin/endpoints` shows `supported.gemini` as `gemini`. On
the Remote page, "＋ Add a model", Google Gemini, Connect sends only the
typed key and the ticked models (as for Anthropic); the Gateway connects it
at its own address in Google's format. A Gemini connection already saved
the OpenAI way keeps its own address and format: adding models or a new
key changes neither (decision 449; tested). `OFFER_GEMINI` and its special
case are gone. No new screen or control. An outside program that posts a
`base_url` for `gemini` to the connect route now gets protocol `gemini` at
that address (S-16.27 step 2 with the new built-in list; SPEC-QUESTIONS
row 85).

Files: `settings/resources/endpoints.rs` (the built-in list) and its tests,
`settings/examples/list_endpoints.json`, `docs/openapi.json` (regenerated);
`web/src/services/providers.ts` and its unit tests,
`web/src/screens/providers/view.test.ts`, `web/dist` (rebuilt); the browser
harness's fake (`browser-gateway/fake_provider.rs`: Google Gemini in its
sheet, its address written by hand) and `web/tests/harness/gateway.ts`; a
new browser test in `web/tests/connect-end-to-end.spec.ts`, the mock's
`supported` in `web/tests/providers.spec.ts`; outside tests
`tests/config/endpoints.rs` and new `tests/online_gemini/connect.rs`.

Left: the release build to try (the conductor's), and the browser tests
(run by the conductor).
