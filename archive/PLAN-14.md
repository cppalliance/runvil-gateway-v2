# Feature 14: more chat routes (sprint 19)

Planned by a planning helper on 2026-11-29, approved by the conductor. The
roadmap guessed 3 to 4 sessions; the plan is four build milestones and one
real-model check. Milestone numbers may shift if a fix needs one of its own.

**What exists today:** only `POST /v1/chat/completions` reaches a model
server (`chat/upstream.rs` `send` always posts there). Model choice is in
`chat/choose.rs`, the early stream and limits in `chat/stream.rs` (484
lines) and `chat/limits.rs`, online pass-on in `chat/online.rs`. `/health`
returns `{"status":"ok"}` (`http/routes.rs`). The hf relay tag is built
(`hf/relay.rs`). The request monitor already reads prompts for the other
routes (`log/monitor/prompt.rs`). S-4.16 and S-4.17 are built. The fake
llama server already answers `/props`, `/metrics` and `/slots`.

## The conductor's rulings (2026-11-29)

1. **Section 5 parts built here:** the checks S-5.4, S-5.5, S-5.6 and S-5.7
   (the S-16.9 line already gives `system` turns to feature 14; these checks
   stop broken requests before any load). Feature 15 keeps S-5.32's schemas,
   history tidying and control words.
2. **The Gateway's own fields:** on the new routes only the Gateway's own
   fields (S-4.3's list and S-8.17's) are removed. S-5.32's field filter
   waits (question A).
3. **Pictures:** pictures on `/v1/messages` and `/v1/responses` pass through
   as on chat today, until feature 19. Exception: S-14.12's swap on
   `/v1/messages/count_tokens` is built here (an `https` link becomes a 1×1
   PNG, other schemes are refused), so no link reaches the model server from
   a count.
4. **Loading:** `/props` and the model routes for a model that is not loaded
   answer as chat does today (503). Loading on request is S-10.2 (feature 11).
5. **`/props` `total_slots`:** when the model server leaves it out, the
   model's `parallel`, else 1, until S-8.11.
6. **Router routes:** `POST /models/load` reads only `model` and waits
   exactly as `/admin/load-model` does. Both router routes answer with the
   model's public name and give the load and unload routes' own errors.
7. **`/health` keys:** a wrong key on `/health` only hides `version`; it is
   not counted toward the wrong-key slow-down (decision 620).
8. **Early streams:** S-8.2's per-route error event is built for every new
   route (they reuse the early stream). `: queued`, `: admitted` and the
   request id stay with feature 18.
9. **New conformance test file:** `tests/serving.rs` with `tests/serving/`
   (`tests/models.rs` is at 499 lines). A test file, not a code area. Helpers
   run `serving` whole along with the other related files.

## 19.10 The model server's own routes and counting a chat's tokens

- **Builds:** S-4.10 `POST /tokenize` and `/detokenize` (`model_not_local`
  for online models); S-4.11 `GET /props` and `/props/` (field rewrite,
  `build_info` `runvil-gateway/<version>`); S-4.12 `GET /metrics` and
  `/slots` (loaded models only, 30 s limit, query passed on without
  `model`, key or cookie needed before the model is chosen); S-4.1's
  `model` query parameter; S-4.5 counting a chat's tokens (`/apply-template`
  then `/tokenize`, 30 s per step, the one retry, S-5.8 checked first);
  S-9.11's rows for these routes.
- **Files:** `chat/upstream.rs` (`send` takes the path); new
  `chat/llama_routes.rs`, `chat/llama_routes/props.rs`, `chat/count.rs`
  (splits inside `chat`); `chat/choose.rs`; the unknown-part check shared
  from `chat/online/checks.rs`; the fake's new
  `gateway-fakes/src/llama/routes.rs`; `cargo xtask docs`; Try it verdicts
  in `web/tests/try-it-guard.test.ts`.
- **Tests:** inside `s4_10_`, `s4_11_`, `s4_12_`, `s4_5_`, `s4_1_`,
  `s9_11_`; outside `tests/serving/info.rs`, `tests/serving/count.rs`,
  keyless cases in `tests/security`; `s4_16_` still holds (`POST /props` is
  404, not 405).
- **Lines:** closes S-4.5, S-4.10, S-4.11, S-4.12; rewrites S-4.1, S-5.8,
  S-3.2, S-3.6, S-9.10, S-9.11, S-9.12, S-1.17, S-6.13 (its counting part).

## 19.11 Router routes, the version and `/health`

- **Builds:** S-4.13 `GET /models` (local models only, with states),
  `POST /models/load` and `/models/unload` (key or cookie, scope `admin`),
  location codes taken back (S-3.11); S-4.14 `version` in `/admin/status`;
  S-4.15 the full `/health` (`models` in file order then the others not
  unloaded; `hf_relay` from the existing tag; `version` only to a caller let
  in; `Content-Length`; under 64 KiB, C-2.2).
- **Files:** new `llama/loads/router.rs`; `llama/models/routes.rs`;
  `http/routes.rs` split into `http/health.rs` (judges the caller without
  refusing); `progress/routes.rs`.
- **Tests:** inside `s4_13_`, `s4_14_`, `s4_15_`; outside
  `tests/serving/router.rs`, `tests/routes.rs` for `/health` with and
  without the key and the raw-probe framing.
- **Lines:** closes S-4.13, S-4.14, S-4.15; rewrites S-10.5, S-10.8,
  S-10.24, S-10.28, S-10.30 (their `/models/*` and `version` parts), S-3.11.

## 19.12 Old-style completions and Responses

- **Builds:** S-4.4 (checks before any load, default `max_tokens`, `cmpl-`
  ids, `usage` removed from streams); S-4.9 Responses passed on; S-5.5 and
  S-5.6 (Responses checks, reading whole numbers and booleans); online
  models on both routes (S-16.4 `route_unsupported`, S-16.5's kind check,
  S-16.6 pass-on to `openai` endpoints, S-3.7 refusing keyless callers);
  S-8.2's per-route events (`response.failed` on Responses); S-8.5 and S-8.6
  limits; S-21.14 the monitor records both routes.
- **Files:** new `chat/completions.rs`, `chat/completions/stream.rs` (a
  `Translation`), `chat/responses.rs`, `chat/responses/checks.rs`; number
  and boolean reading moved from `chat/online/checks.rs` to new
  `chat/read.rs`; `chat/stream.rs` split (early stream to
  `chat/stream/early.rs`); `chat/online.rs` takes the route's path; the
  fake's `/v1/completions` and `/v1/responses`, the fake provider's
  `/completions` and `/responses`; Try it words
  (`web/src/services/try-words.ts`, the chat route's wording); docs.
- **Tests:** inside `s4_4_`, `s4_9_`, `s5_5_`, `s5_6_`, `s16_4_`, `s16_5_`,
  `s16_6_`, `s8_2_`, `s21_14_`; outside `tests/serving/completions.rs`,
  `tests/serving/responses.rs`, `tests/online.rs`, `tests/requests.rs`.
- **Lines:** closes S-4.4, S-4.9, S-5.5; rewrites S-5.6 (S-5.3's use is
  feature 15), S-16.5, S-16.6, S-3.7, S-21.14, S-8.2, S-8.5, S-8.6.

## 19.13 Anthropic Messages and their errors

- **Builds:** S-4.6 and S-4.7 Messages and their token count (no request
  slot); S-4.8 every non-2xx answer in Anthropic's shape, keeping
  `Retry-After`, stream errors as `event: error` (S-8.7, S-8.8 Anthropic
  parts; S-8.2's `event: error`); S-5.7 `system` turns moved (local and
  online); S-5.4's checks; S-16.14 the route to `anthropic` endpoints;
  S-16.9 its `system` turns; S-16.4 and S-16.5 in Anthropic's shape;
  S-14.12's swap (ruling 3); S-6.13 `thinking` passed as sent; a table test
  across every serving route closing S-4.2, S-4.18 and S-4.19.
- **Files:** new `chat/messages.rs`, `chat/messages/system.rs`,
  `chat/messages/checks.rs`, `chat/messages/errors.rs`; `chat/online.rs`;
  the fake's `/v1/messages` and `/v1/messages/count_tokens`; the Anthropic
  fake provider's `/messages/count_tokens`.
- **Tests:** inside `s4_6_`, `s4_7_`, `s4_8_`, `s5_4_`, `s5_7_`,
  `s16_14_`, `s16_9_`, `s4_19_`, `s5_16_`; outside
  `tests/serving/messages.rs`, `tests/serving/errors.rs`,
  `tests/online_anthropic`.
- **Lines:** closes S-4.2, S-4.6, S-4.7, S-4.8, S-4.18, S-4.19, S-5.4,
  S-5.7, S-6.13, S-16.14; rewrites S-16.9, S-16.4, S-8.7, S-8.8, S-5.16
  (embeddings only), S-5.31, S-5.32, S-14.12, S-10.28.

## 19.14 Real-model check (alone; never with quick tests)

A real llama-server with a small model (under 3 GB, temporary folder). Each
route plain and streamed; `/props`, `/metrics`, `/slots` and the count read
for real; an error from the model server checked on `/v1/messages`. No real
online provider: providers are tested with the fakes only; a check with a
real Anthropic or OpenAI key is for the owner by hand.

## Questions

- **A (owner).** S-5.32 leaves out fields that neither Anthropic's Messages
  format, OpenAI's Responses format nor llama-server define. Writing those
  lists needs those public API pages, which CLAUDE.md does not allow.
  Recommendation: leave the filter to feature 15, and let the owner OK
  reading only the two reference pages, for field names only (as for Brave,
  decision 512).
- **B (spec side).** For errors the Gateway itself sends mid-stream on
  `/v1/responses`: S-8.7 says the contract's `data: {"error"}` event, while
  S-4.9 mentions `response.failed`. Until answered: S-8.7 as written;
  `response.failed` only for S-8.2's early stream.
- **C (owner, to note).** Under ruling 3, picture links in Claude Code and
  Codex requests reach llama-server as on chat today, until feature 19. Easy
  to change later.

No conflict with COMPATIBILITY.md was found (C-11.2's 502 for a model
server's 5xx is already replaced by the owner's answer 8; `/health` stays
within C-2.1 and C-2.2).

## Left partly built after feature 14

15: S-5.31, S-5.32 (schemas, history, control words, field filter), S-5.6,
S-5.8. 16: sampling on these routes. 17: tool repair. 18: S-8.2's queue
lines and request id, S-8.7's other rows. 19: pictures, S-14.12's checks
before a load. 11: S-4.1 and S-4.11 loading on request. 21: embeddings rows
of S-5.16 and S-16.4 to S-16.6. S-17.30: `hf_base_url`. S-4.3: sections 5
to 8 and 14.

No new screen is needed (sketches/MISSING-FROM-MOCK.md, feature 14); only
Try it verdicts and wording change, inside the approved Try it design.

## Done: the model server's own routes and counting tokens (milestone 19.10)

**What the Gateway now does.** `POST /tokenize` and `POST /detokenize` pass
llama-server's bodies to the chosen local model's server, its own fields
removed and `model` set to its server's name (S-4.10). `GET /props` (and
`/props/`) choose the model from `?model=` and change the answer: the
model's name in place of its file, no page fields, `endpoint_*` as served,
`n_ctx`, `total_slots` and `chat_template` filled in, `build_info`
`runvil-gateway/<version>` (S-4.11). `GET /metrics` and `GET /slots` (also
with `/`) need the key or the cookie, use only a loaded model (by name,
alias or public name), pass the query on without `model` and give the
model server's answer unchanged, within 30 seconds (S-4.12).
`POST /v1/chat/completions/count_tokens` counts a chat with
`/apply-template` then `/tokenize` on the loaded model, 30 seconds per
step, with the one retry; unknown content parts are refused first (S-4.5,
S-5.8). An online model on the model server's routes gets 400
`model_not_local`, or 401 for a keyless caller (S-3.7, the conductor's
change to decision 1). A model that is not loaded answers 503 as chat does
(ruling 4).

**Files.** `chat.rs` (one shared send for chat and these routes),
`chat/upstream.rs` (the path, and a GET), `chat/choose.rs` (the route's
name forms), `library/names.rs` (`Forms::Plain`), `chat/online/checks.rs`
(the S-3.7 and S-5.8 refusals shared), new `chat/llama_routes.rs`,
`chat/llama_routes/props.rs`, `chat/count.rs`, routes in `chat/routes.rs`;
the fake's new `llama/routes.rs` (`/apply-template`, `/tokenize`,
`/detokenize`), its `/props` fields and `count_error`; docs and the page's
generated types; Try it verdicts. Tests: inside `chat/serving-tests.rs`,
`chat/count-tests.rs`, `library/names-tests.rs`; outside new
`tests/serving.rs` (`serving/setup.rs`, `info.rs`, `count.rs`) and
`tests/security/serving_keys.rs`.

**What's left.** S-4.10 and S-4.11 loading on request (feature 11). Detokenize's Try
it: the page's key guard reads its `tokens` field as a key, so a typed
body is refused (written down in `web/tests/typed-keys-guard.test.ts`).

## Done: router routes, the version and /health (milestone 19.11)

**What the Gateway now does.** `GET /models` (and `GET /models/`, S-3.2)
lists every local model the Gateway knows, by its public name, with
`loaded`, `loading`, `failed` or `unloaded`, without reading the disk; a
program on this computer needs no key (S-4.13, S-3.2). Each public name is
listed once, for the model it reaches, as `/v1/models` does (an exact name
first, then the loaded file, else the first; the conductor's ruling). `POST /models/load` and `POST /models/unload` need the
key or the cookie (scope `admin`) and load and unload exactly as the
Gateway's own load and unload routes do, with their errors, taking a
location code back (S-3.11) and answering `{"success": true, "model":
"<public name>"}`. The load reads only `model`: it is a plain load route
call with no load settings, so its layers are fitted (S-4.13 "same rules",
S-11.7; the conductor's OK). It keeps the `X-Runvil-HF-Token` header
(S-10.30) and starts a dead model server again (S-1.17); the unload
cancels a load in progress (S-10.9). `GET /admin/status`
gives `version` (S-4.14). `GET /health` gives `status`, `models` (the
`[[local_model]]` entries in the file's order, then the other local models
not unloaded), `hf_relay` (null for `https://huggingface.co`, else
`/admin/hf/relay/<tag>`) and `version` only to a caller let in (key,
named key, sign-in cookie, or loopback trust); a wrong or missing key only
leaves `version` out and is not counted (ruling 7). Ruling 7 applies on the
main and home-network listeners only: through the public address `/health`
still needs the key and a wrong key is 401 and counted (the owner's 18.5
rule, decision 620; the conductor's ruling). The body keeps
`Content-Length` and stops adding `models` entries before it would pass
60 KiB, so it stays under the 64 KiB the discovery probe reads (C-2.2; the
conductor's ruling).

**Files.** New `llama/loads/router.rs` and `llama/loads/router/routes.rs`
(sign-ups must sit in a `routes.rs`), `llama/models/router.rs`,
`http/health.rs`; `http.rs` (an open route's caller judged, never refused),
`http/routes.rs`, `llama/models/routes.rs`, `llama/loads/routes.rs` (its
body and token helpers shared), `progress/routes.rs`, `hf.rs` and
`hf/relay.rs` (the relay's path); examples, docs and the page's generated
types; Try it verdicts (121 routes). Tests: inside `http/health-tests.rs`,
`progress/routes-tests.rs`, `llama/models/router-tests.rs`,
`llama/loads/router-tests.rs` and the route lists; outside new
`tests/serving/router.rs`, `tests/routes.rs`, `tests/admin.rs`,
`tests/security/serving_keys.rs`, `tests/access.rs`'s keyless list, and
`tests/docs.rs` (a llama-server path's write is called with a body it
refuses first).

**What's left.** `hf_base_url` (S-17.30); `GET /admin/status?model=` and
its location codes (S-10.24, S-3.11).

## Done: old-style completions and Responses (milestone 19.12)

**What the Gateway now does.** `POST /v1/completions` and `POST /v1/responses`
answer, keyless from this computer too (S-3.2), and both are recorded in the
request monitor (S-21.14). For a local model: old-style completions are
checked after the model is chosen and before anything is loaded (`prompt`,
then `echo`, `suffix`, `best_of`, then `max_tokens`, S-4.4); a missing or
`null` `max_tokens` becomes the context the model runs with, else 32,768;
`chatcmpl-` ids come back as `cmpl-`, and a stream loses its `usage` unless
`stream_options.include_usage` asked for it; only a 200 reply is changed, any
other passes as it came, with its length (the review's fix). Responses requests get S-5.5's
checks first (whole numbers and booleans read as S-5.6 says, now shared in
`chat/read.rs` with `n`) and are then passed to the model server's own
`/v1/responses`. Both use the chat route's relay: the Gateway's own fields
removed, `model` set, the time limits (S-8.5, S-8.6), the early stream
(S-8.2), S-8.7's error events, a not-loaded model's 503 (ruling 4) and the
restart of a dead model server. An early stream's error on `/v1/responses`
is `event: response.failed`; the Gateway's own errors once a Responses stream
has started stay S-8.7's `data: {"error": ...}` (question B). For an online
model: a keyless caller gets 401 first (S-3.7), then a connection that is
not `openai` gets `route_unsupported` (S-16.4), then a model that is not a
chat model `kind_mismatch` (S-16.5); otherwise the request goes to
`<base_url>/completions` or `<base_url>/responses` exactly as a chat goes
(S-16.6, S-16.8, S-16.11) and comes back as it came.

**The conductor's rulings (19.12).** (1) On `/v1/responses` a stream also
ends well at `response.completed`, `response.incomplete` or
`response.failed`: no missing-`[DONE]` error is added then. (2) The `cmpl-`
ids and the usage are changed by a per-event step inside the existing relay
(`chat/stream/shape.rs`), so S-8.7 and S-8.8 keep working. (3) S-5.5's
forced tool accepts its name at `name` or at `function.name`.

**Files.** New `chat/completions.rs` (with `completions/routes.rs`),
`chat/responses.rs` (with `responses/checks.rs`, `responses/routes.rs`),
`chat/read.rs`, `chat/stream/early.rs` (split out of `chat/stream.rs`) and
`chat/stream/shape.rs`; `chat.rs`, `chat/upstream.rs`, `chat/online.rs`,
`chat/online/checks.rs`, `chat/routes.rs`. The fake llama-server's
`/v1/completions` and `/v1/responses` (`llama/formats.rs`; its Responses
stream ends at `response.completed` with no `[DONE]`), the fake provider's
`/completions` and `/responses` (`provider/openai.rs`). Docs and the page's
generated types; Try it verdicts (123 routes) and the chat route's wording
for both routes. Tests: inside `chat/completions-tests.rs`,
`chat/read-tests.rs`, `chat/responses/checks-tests.rs`,
`chat/stream/shape-tests.rs`; outside new `tests/serving/completions.rs`,
`tests/serving/responses.rs`, `tests/online/routes.rs` (the online Setup
shared from `tests/online.rs`, which was at 490 lines), `tests/requests.rs`,
and `tests/access.rs`'s keyless list. The harness's `RawConnection::take` is
now public, to read a chunked or sized body whole.

**What's left.** `/v1/messages` (19.13). Sampling and thinking fill-in,
tool repair and pictures on these routes (features 16, 17, 19), S-5.32's
clean-up (feature 15), `: queued`, `: admitted` and the request id
(feature 18).

## Done: Anthropic Messages and their errors (milestone 19.13)

**What the Gateway now does.** `POST /v1/messages` and
`POST /v1/messages/count_tokens` answer, keyless from this computer too
(S-3.2), and the key may come as `x-api-key` (S-3.1); `/v1/messages` is
recorded in the request monitor (S-21.14), the count is not. First of all,
`system` turns inside `messages` are moved, as S-5.7 says, for local and
online models alike (reminder notes at a user turn's end or inside its last
tool result, notes after an assistant turn held for the next user turn,
the rest added to `system` in its place; Claude Code's repeated
output-style reminder dropped). For a local model, S-5.4's checks come
next, before anything is loaded (the count needs no `max_tokens`); the
count then swaps every `https` picture link (image blocks and
OpenAI-style `image_url` blocks, in every turn and every nested block
list; the review's fix) for a 1×1 PNG and refuses other schemes, so no link reaches the model server (S-14.12, ruling 3;
`/v1/messages` passes pictures through until feature 19). The body goes to
the model server's own route as S-4.2 says: the Gateway's own fields
removed, `model` set, key order kept (S-5.16), `thinking` as sent
(S-6.13). The count takes no request slot and is never streamed. Every
answer that is not 2xx on both routes, the Gateway's own or the model
server's, is in Anthropic's shape with its status and `Retry-After`
(S-4.8, S-4.18); in a stream, the model server's error events (S-8.8), the
Gateway's own (S-8.7) and an early stream's (S-8.2) are `event: error` with
that body. For an online model: a keyless caller gets 401 first (S-3.7),
then a connection that is not `anthropic` gets `route_unsupported`
(S-16.4), then a model that is not a chat model `kind_mismatch` (S-16.5);
otherwise the request goes to `<base_url>/messages` or
`<base_url>/messages/count_tokens` with `model` replaced, S-8.17's fields
removed, `x-api-key`, `anthropic-version` and the endpoint's headers only
(S-16.14, S-16.11); the reply comes back as it came, and the provider's own
error body, already Anthropic's, passes as it came (S-4.8).

**The conductor's ruling (19.13).** A Messages stream ends well at
`message_stop`, as ruling 1 of 19.12 does for Responses; a stream that ends
before it gets S-8.7's `upstream_transport` error, as `event: error`.

**Choices taken (easy to change).** The count to an online model keeps the
time limits (S-8.5, S-8.6) though S-16.14 gives it no S-16.10 handling
(CLAUDE.md's rule on time limits). A block or source `type` that is not a
string is named `(none)` in S-5.4's messages. A stream error's type is
`rate_limit_error` only for the type `rate_limit_error` (S-4.8's words).

**Files.** New `chat/messages.rs` with `messages/routes.rs`,
`messages/system.rs` (S-5.7), `messages/checks.rs` (S-5.4),
`messages/errors.rs` (S-4.8) and `messages/swap.rs` (S-14.12);
`chat.rs` (the Messages round; `Ask::Responses` folded into
`Ask::Post(path, body, shape)`), `chat/responses.rs`, `chat/llama_routes.rs`,
`chat/online.rs` (`Route::Native`, the provider's error body kept),
`chat/online/checks.rs` (the route check takes the protocol wanted),
`chat/stream.rs` and `chat/stream/shape.rs` (`Shape::Messages`),
`http/error.rs` (a kept provider body, the answer with another body; two
fields boxed so the error stays small). The fake llama-server's
`/v1/messages` and `/v1/messages/count_tokens` and its per-path `errors`;
the fake provider's `/messages/count_tokens`. Docs and the page's generated
types; Try it verdicts (125 routes) and the chat route's wording for
`/v1/messages`. Tests: inside `chat/messages-tests.rs` and the four module
test files, the route lists in `http-keyless-tests.rs` and
`http-routes-tests.rs`; outside new `tests/serving/messages.rs`,
`tests/serving/errors.rs` (the table across every serving route, S-4.2,
S-4.18, S-4.19), `tests/online_anthropic/native.rs`, and additions to
`tests/online/routes.rs`, `tests/requests.rs` and `tests/access.rs`.

**What's left.** S-5.32's clean-up on `/v1/messages` (feature 15), pictures
on `/v1/messages` and S-14.12's checks before a load (feature 19), sampling
and thinking fill-in and tool repair in Anthropic's shapes (features 16,
17), the request id (S-8.17, feature 18).

## Done: real-model check (milestone 19.14)

Feature 14. Run 2026-11-29 (sprint 19) by a build helper, alone (no quick
tests at the same time); not yet reviewed.

- **The files.** llama.cpp `b12503`, `llama-b12503-bin-win-vulkan-x64.zip`
  from the official ggml-org release (38,603,975 bytes; matched the
  published digest `sha256:6c83027548f9…d118`; `--version`: build 12503,
  commit 4577932fa), and `ggml-org/Qwen3-1.7B-GGUF`
  `Qwen3-1.7B-Q4_K_M.gguf` (1,282,439,264 bytes; matched Hugging Face's
  SHA-256 `d2387ca2…c7b5`), in one new folder under `%TEMP%` (162 GB free
  first), deleted afterwards and checked gone; no `rgw-*` folder and no
  model server or Gateway left.
- **New tests** (`gateway-conformance/tests/models/real_routes.rs`,
  registered in `real.rs`; 7 tests, shapes only): `/v1/completions` plain
  and streamed (`cmpl-` ids, no `chatcmpl-`, no usage unless asked,
  `[DONE]`); `/v1/responses` plain and streamed (`response.created` first,
  ends at `response.completed`, no error event); `/v1/messages` plain and
  streamed (`message_start` to `message_stop`, every event's name matching
  its `type`, no `[DONE]`); both counts positive; `/tokenize` then
  `/detokenize` round trip; `/props` (the model's name, no file path,
  `build_info` `runvil-gateway/...`), `/metrics` and `/slots` with the key
  (401 without); `GET /models`, `/models/unload`, `/models/load` with
  `/health`'s `models` and `version`; a prompt longer than the context
  refused by the real model server on `/v1/messages`, plain and streamed,
  as 400 in Anthropic's shape.
- **Results.** The whole real suite, one test at a time: 21 passed in
  172 s (the network test skips itself without its switch). No bug found
  in 19.10 to 19.13. Seen on this build: `/props` gives `total_slots` 4 and
  `n_ctx` 8192; the real `/v1/messages` gives ids `chatcmpl-...`, not
  `msg_...` (passed as it came; the Gateway does not change them);
  `/v1/responses` streams end at `response.completed` with no `[DONE]`;
  the too-long prompt is refused before any stream, also when streamed.
