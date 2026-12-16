# Plan for feature 29a, part 29a-1: OpenAI-style online providers

Sprint 15, milestones 15.2 to 15.4 (15.1 is this plan; accepted by the
conductor, 2026-11-24, with the changes in decisions 435 to 437). Behind the scenes
only: no page changes (the Remote page is 34a). Ends with a release build
in which you add one OpenAI-style provider in Notepad and chat with its
model from Workshop (see "How you try it").

## In short (for the owner)

The Gateway learns to pass chats to OpenAI and every provider that speaks
the same style (OpenRouter, Groq, DeepSeek, Mistral, Ollama, LM Studio and
others). Their models appear in Workshop's model list. Keys are never sent
anywhere but their own provider, never logged, never shown. The Gateway
also reads the Runvil cloud model sheet, and gets the routes the Remote
page (34a) will use to connect and disconnect providers.

## Already built (no work)

`[[endpoint]]` and `[[model]]` are read and partly checked (empty and
repeated ids, `protocol`, `headers`, endpoint names, profiles can't name an
online model). Saved keys encrypted, staging, apply, revisions, dry runs,
the change log (features 26 and 37a). Keys in `headers` hidden as `***`.
`reqwest` with the system proxy and `schemars` are already in use: no new
libraries are expected.

## Scope by spec ID

- **Settings:** S-16.1 (rest), S-16.2 (rest of the checks), S-16.24, S-2.27
  and C-12.3 (online parts), E-1.23 (`cloud_models_url`).
- **Model list:** S-16.3, S-9.3, S-9.1 and C-5.1, C-5.2 (online parts).
- **Chats:** S-16.4 (the chat row for `openai`), S-16.5 (the kind check on
  chats), S-16.6 to S-16.13, S-16.21, S-3.7, S-3.6 (online part), S-8.1,
  S-8.2, S-8.5, S-8.6, S-8.10 (online parts), S-8.31, C-11.2 (online rows).
- **Problem 5's checks:** S-5.2 (`n`), S-5.10 (`logprobs`), S-5.8 (unknown
  content parts), on online chats; `model_not_local` (S-4.19's row) on the
  built load, unload, load-progress and model-details routes (parts of
  S-10.5, S-10.8, S-10.22, S-10.28, S-9.17).
- **The cloud sheet:** S-16.29 to S-16.31, C-14.1, C-14.2 (R-69), C-10.4
  (its routes).
- **Endpoint routes:** S-16.25 to S-16.28, S-16.32; S-2.9, S-2.12 to S-2.14
  (the endpoint parts); E-1.1, E-1.2, E-1.4, E-1.5 (the endpoint routes'
  parts).
- Required in every feature (R-7, D-108): the cross-site check on every new
  route (S-3.18), the sheet's copy written safely (S-2.33), and the time
  limits (S-8.3, S-8.5, S-8.6, S-16.6's 10 seconds to connect, S-16.29's).

**Not in 29a-1:** Anthropic and Gemini translation (S-16.14 to S-16.20,
S-16.22, S-16.23: 29a-2 and 29a-3); the other routes' rows of S-16.4 and
S-16.5 (old-style completions, Responses, embeddings, rerank: features 14
and 21, which build those routes); request ids and cancelling (S-8.17 to
S-8.22: feature 18); aliases naming an online model (feature 10); the stage
scope's `missing` key (E-3.5: feature 27); S-16.33 to S-16.35 and E-1.9,
E-1.10, E-1.14 (29a-2, decision 436); S-16.36 to S-16.54 (feature 30). Their lines stay in not-yet-built.txt.

## The milestones, in build order

### 15.2 (29a-1 part a): chats to an OpenAI-style provider, from the file
- The rest of S-16.1's and S-16.2's checks, S-16.24's address check for the
  file, the start-up log line for `tool_dialect`.
- Online models in `GET /v1/models` (S-16.3, S-9.3), also to keyless callers.
- `POST /v1/chat/completions` to an online model: the checks of S-16.9 in
  their order (with `n`, `logprobs` and unknown parts), the keyless refusal
  (S-3.7), the request as S-16.6 says, the reply relayed byte for byte
  (S-16.7), keep-alives and early streams, both time limits, stopping when
  the caller goes away, no waiting line (S-16.10), only the endpoint's own
  key (S-16.11), redirects followed by the Gateway with the key dropped once
  they leave the endpoint's place (S-16.12), no key header when none can be
  read (S-16.13), provider errors in the contract's shape (S-16.21) with
  `Retry-After` passed on (S-8.31).
- `model_not_local` on the built load routes.
- A fake OpenAI-style provider in `gateway-fakes` (plain and streamed
  replies, errors, redirects, late headers). Outside tests in the
  conformance crate.
- Ends with a release build you can already try (Notepad, see below).

### 15.3 (29a-1 part b): the cloud model sheet
- The sheet's types, read from `runvil-cloud-providers`' published schema
  (read anonymously, R-69), and the schema file made from them, with a test
  that its `$defs` equal a saved copy of theirs.
- Reading the copy, downloading in the background (never delaying start-up),
  at most one download, 4 MiB cap, `schema_version` 1, temporary file then
  rename (S-16.29); `GET /admin/cloud-models`, `POST
  /admin/cloud-models/refresh` (S-16.30, S-16.31); `[server]
  cloud_models_url` (E-1.23). Tests use saved copies and a fake only.

### 15.4 (29a-1 part c): connecting and disconnecting through routes
- `GET /admin/endpoints` (S-16.25, S-16.26, keys' `status` and `hint`);
  `POST` and `DELETE /admin/endpoints/{id}` (S-16.27, S-16.28), staged with
  revisions, dry runs and refusals pointing into the body; S-16.24's route
  rule (no home-network addresses from a route); a new address clears the
  key (D-78); models filled from the sheet (S-16.32).
- After apply, connections, online models and their saved keys take effect
  with no restart (S-2.9, S-2.13, S-2.14).
- Ends with the release build for you to try (final build of 29a-1).

## Decisions proposed (numbered after decision 429)

430. `n` is read on every chat before the model is chosen (S-5.2, as
     changed by decision 439); `logprobs` and unknown content parts run on
     online chats now, on local chats with feature 15.
431. S-8.17's four fields (`cancel_token`, `conversation_id`,
     `client_thread_id`, `client_run_id`) are removed from what a provider
     gets now (S-16.6); the request id itself waits for feature 18.
432. Redirects from a provider are followed at most as many times as for
     Hugging Face (S-17.4's rule, already built), and the provider's
     redirect target never gets the key or the endpoint's headers once it
     leaves the endpoint's place.
433. The saved copy of `runvil-cloud-providers`' schema is kept in the repo
     with the commit it came from; where their pin points is decided at
     release (R-69).
434. A hand edit of `gateway.toml` takes effect at the next start, as today
     for every hand edit; changes made through the routes take effect at
     apply.

## Decisions added by the conductor (2026-11-24)

435. No new code area: chats to providers under `chat`, connections and
     online models under `settings`, the cloud sheet in an existing area;
     an `online` area is on LATER.md as an owner question.
436. S-16.33 to S-16.35 and E-1.9, E-1.10, E-1.14 move to 29a-2.
437. Provisional: a hand-written `[[model]]` with no `thinking` lists
     `never`; with no `context`, it is listed without it
     (SPEC-QUESTIONS.md 38).

## How you try it (after 15.4; 15.2's build works the same way)

No command line. Workshop sends the Gateway's key, which online chats need
(S-3.7).
1. Swap in the new build with SWAP-IN-NEW-GATEWAY.cmd, as before.
2. Copy `%USERPROFILE%\.runvil\gateway.toml` somewhere safe, then open it
   in Notepad and add at the end (with your own key in place of `sk-...`):
   ```
   [[endpoint]]
   id = "openai"
   base_url = "https://api.openai.com/v1"
   api_key = "sk-..."

   [[model]]
   name = "openai/gpt-4o-mini"
   kind = "chat"
   context = 128000
   thinking = "never"
   endpoints = ["openai"]
   ```
   (`context` must be at least 32768 for Workshop's chat, C-5.3. Any
   OpenAI-style provider works the same way with its own `base_url`.)
3. Save, quit the Gateway from its tray icon, and start Workshop again
   (it starts the Gateway). Pick `openai/gpt-4o-mini` in Workshop and chat.
4. If the model is missing, `%USERPROFILE%\.runvil\logs\gateway.log` names
   the problem. To undo: put the copy back, or SWITCH-BACK-GATEWAY.cmd.
The key sits in the file as plain text until 34a's Remote page, which
saves it encrypted; you can then remove it from the file.

## Done: 29a-1 part a (milestone 15.2)

**What the Gateway now does.** `[[endpoint]]` and `[[model]]` entries in
`gateway.toml` are checked in full (S-16.1, S-16.2, the file's address
check of S-16.24) and used. Online models are listed in `GET /v1/models`
after the local ones, with `owned_by` naming their connection and the
capability fields they set, also to keyless callers, without asking the
provider. A chat naming one goes, after S-16.9's checks in order, to
`<base_url>/chat/completions` with `model` replaced by `upstream`, S-8.17's
four fields removed and every other field unchanged, carrying only the
endpoint's headers and its key (from the file, else saved); redirects off
the endpoint's place drop the key. The reply comes back as the provider
sent it, within the keep-alive and time limits; errors keep the provider's
status with its message and `Retry-After`. The load, unload,
load-progress and model-details routes answer 400 `model_not_local`.
Connection keys are hidden from the log.

**Files.** New: `settings/online.rs` and its tests, `chat/online.rs`,
`chat/online/checks.rs`, the fake provider (`gateway-fakes`
`provider.rs`, `bin/fake-provider.rs`), conformance `tests/online.rs`.
Changed: `settings.rs`, `settings/checked.rs`, `settings/store.rs`,
`startup.rs`, `startup/config_file.rs`, `chat.rs`, `chat/upstream.rs`
(the reply relay shared with online chats), `chat/stream.rs`,
`http/error.rs` (a provider's `Retry-After`), `download/hub.rs` (the place
check shared), `llama/models/list.rs` and `routes.rs`,
`llama/loads/routes.rs`, `library/routes.rs`, the docs and the page's
generated types, `not-yet-built.txt`.

**Left.** 15.3 (the cloud sheet) and 15.4 (the endpoint routes, changes at
apply). Anthropic and Gemini connections are refused until 29a-2 and
29a-3.

### Review fixes (15.2, decision 439)
1. Staged edits refuse an endpoint address on this computer or the home
   network unless it is the connection's address already in the file.
2. A provider's redirect to a forbidden address is refused (502), never
   followed.
3. A huge `n` is "must be at most 128".
4. A passed-on 401 has no `WWW-Authenticate` of the Gateway's.
5. `n` is checked before the unknown-model 404, for every chat.
6. `relay` moved in `startup.rs`. Also: the relay test's all-digit tag
   (KNOWN-PROBLEMS.md, 2026-11-24).

## Done: 29a-1 part b (milestone 15.3)

**What the Gateway now does.** Once serving, it reads
`<home>/.runvil/cloud-provider-models.json`, uses it when it parses with
`schema_version` 1, and downloads the sheet in the background (anonymous,
one at a time, at most 4 MiB, checked, written by a temporary file renamed)
when the copy is missing, unreadable, of another version or over 7 days
old. `GET /admin/cloud-models` answers it as published (503
`cloud_models_loading` before the first, 502 `cloud_models_unavailable`
after a failed one); `POST /admin/cloud-models/refresh` downloads again and
waits (502 `cloud_models_body_too_large`, `cloud_models_schema_version`,
`cloud_models_unavailable`); a failed download keeps the sheet in use. The
address is `RUNVIL_MODELS_SHEET_URL`, else `[server] cloud_models_url`
(applied at the next download), else the contract's. The sheet's types make
`docs/sheet.schema.json`, whose `$defs` equal the publisher's (checked by a
test against a saved copy). Also: site-local and IPv4-compatible IPv6
addresses count as nearby (15.2 re-check).

**Files.** New: `download/sheet.rs`, `download/sheet/types.rs`,
`download/sheet/routes.rs`, the publisher's schema copy and tests,
`docs/sheet.schema.json`, conformance `tests/cloud_sheet.rs` and
`tests/config/sheet_address.rs`. Changed: `settings.rs`,
`settings/server.rs`, `settings/online.rs`, `settings/stage.rs` and
`stage/refusals.rs` (the environment refusals moved there to stay under 500
lines), `settings/view/entries.rs`, `view/report.rs`, `apply/effects.rs`,
`http/gate.rs`, `http/registry/operation.rs`, `startup.rs`, the harness
(`env.rs`, `launch.rs`, `lib.rs`), the docs and the page's generated types,
`Cargo.toml` (`time`'s `parsing` feature), `not-yet-built.txt`.

**Left.** 15.4 (the endpoint routes, models filled from the sheet).

### Review fixes (15.3, decision 442)
1. The sheet's download follows a redirect only to an `https://` address
   that passes the provider-redirect checks (or on its own server).
2. One rule for when `RUNVIL_MODELS_SHEET_URL` counts as set.
3. The route tests' Gateway never reaches GitHub or writes in the crate.
4. Outside tests: a body over 4 MiB with no length; two refreshes at once.

## Done: 29a-1 part c (milestone 15.4)

**What the Gateway now does.** `GET /admin/endpoints` lists the built-in
providers and the connections in effect, each key only as `status` and
`hint`, with the revision. `POST /admin/endpoints/{id}` stages a
connection, a new key (saved encrypted) and new models named
`<id>/<upstream>`, filled from the cloud sheet, on top of any staged edit;
`DELETE /admin/endpoints/{id}` stages the removal of a connection, its
key, the models only it serves and their aliases. Both take the revision
and `?dry_run=true`, refuse as S-16.24 and S-16.27 say (addresses on this
computer or the home network only by hand), and point refusals into the
body. After the apply, connections, online models and their saved keys
take effect at once, with no restart.

**Files.** New: `settings/resources/endpoints.rs` and its tests,
`endpoints/keys.rs`, `models.rs`, `remove.rs`, `routes.rs`, `views.rs`
(and tests), four examples, conformance `tests/config/endpoints.rs`,
`http-routes-tests.rs` (split from `http-tests.rs`). Changed:
`settings/apply.rs`, `apply/effects.rs`, `apply/test_home.rs`,
`apply-tests.rs`, `stage/routes/write.rs` (`repointed_by`),
`store/next.rs` (`read_next`), `resources.rs`, `http.rs`, the docs and the
page's generated types, `not-yet-built.txt`.

**Left.** The `stage` scope's `missing` key (E-3.5, feature 27); the Remote
page (34a); Anthropic and Gemini (29a-2, 29a-3).

### Review fixes (15.4, decision 448)
1. Sheet values never conflict with a model's own keys.
2. A blank or unresolved key in the file falls through to the saved key.
3. A trailing `/` doesn't change the hand-written address.
4. `"***"` as `api_key` is no new key.
