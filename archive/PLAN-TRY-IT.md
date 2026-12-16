# Plan for "Try it" on the API page (ROADMAP-ORDER.md item 7b)

Sprint 17, milestones 17.1 to 17.3 (draft by the plan helper, 2026-11-27;
not yet accepted). Spec read at gateway-spec `0441649`. Built from the
approved sketch `sketches/api-try-it.html` and the owner's decision 537
(its seven rules), with decisions 533 and 539 (API is its own menu item;
its code is in `web/src/screens/api/`).

## In short (for the owner)

Each route on the API page (and on `/docs`) gets a **Try it** button under
its description. It opens boxes for what the route takes, filled in from the
route's example; **Send** sends the request to this Gateway with the page's
own sign-in and shows the real answer: its status in plain words, the time
taken, the content type, size and ETag, the body, and **Copy**. No key is
ever typed or shown.

- **17.1:** reading requests (GET) only; changing routes show Try it greyed.
- **17.2:** changing requests that change settings or do something, each
  after "Are you sure?" (red for those that delete or stop something).
- **17.3:** POSTs that change no settings (chat, web search, token check, …)
  with the lighter "may charge" warning; chats sent whole.

Three, not two: the second version's body box, key guard and two dialogs
are too much for one builder. Two questions wait for you (at the end).

## Already there (no work)

- The API screen (`#/api`, 16.41 to 16.48) in `web/src/screens/api/`
  (`controller.ts` 272 lines, `draw-view.ts` 319), its reader
  `web/src/services/api-docs.ts` (307). `/docs` draws the same screen
  (`alsoOnDocs`), so Try it appears there with no extra work (rule 7);
  inside Workshop's panel the screen shows only its one line, so never a
  Try it there.
- The page signs in with the cookie (S-3.3), accepted on every route when
  `Sec-Fetch-Site` is `same-origin`, which the browser sends by itself. The
  Gateway already shows keys as `"***"` (S-2.12). The changes bar has
  `refresh()` (`services/changes.ts`).

## Which routes get Try it: the rule (built in 17.1, tested)

One function, `tryItFor(route)` in a new `web/src/services/try-it.ts`, reads
each route of the description and gives **none, with a reason**, or **offered,
with a kind**. It is checked in this order and fails closed (anything it
cannot read gives none):

1. **A fixed list in the code, with no Try it:** `POST /shutdown` ("this
   stops the Gateway, and this page with it"); the key routes `GET /auth`,
   `PUT /admin/secrets/{name}`, `PUT /admin/hf/token`,
   `POST /admin/endpoints/{id}` ("what this route takes is a key, and keys
   are never typed on this page").
2. **A key in what the route requires:** a required parameter or required
   body field marked `writeOnly` gives none (the key reason). This catches a
   new key route even if no one adds it to the list.
3. **An endless answer:** an answer typed `text/event-stream` on a route
   with no request body gives none ("this answer is a stream that never
   ends"). Today: `GET /admin/progress`. A route with a body and a stream
   answer (the chat) is offered, but sent whole (17.3).
4. **A file answer** (question 2): a success answer typed `*/*` or
   `application/octet-stream` gives none ("this answer is a file, not
   something to read here"). Today: `GET /admin/hf/relay/{tag}/{path}` and
   `GET /config/{rest}`.
5. **Otherwise offered.** GET and HEAD are *reading*. Any other method is
   *changing*: *red* when marked `x-destructive`; *light* when `x-applies`
   is `none`; *ask* when it is `staged` or `at_once`; none when the mark is
   missing or unknown ("can't tell what it changes").

Header boxes are never made for a header marked `writeOnly` (today
`X-Runvil-HF-Token`); the row says "Left out: it carries a key, and keys are
never typed here." The page never sends `Authorization`, `x-api-key` or a
typed `Cookie`.

**The guard test:** a Node test reads the committed `docs/openapi.json` and
compares every route's verdict with a list written out in the test (96
routes). A route added or removed, or one whose verdict changes, makes the
test fail until someone writes its verdict down, so a new route that takes
a key or never ends cannot get a button silently.

## Milestones

Each is built test-first; test names start with the spec ID they check. Page
code gets Node unit tests first; browser specs are written by the builder
and run by the conductor (one Chrome, alarm on). Files are split inside
`web/src/screens/api/` and `web/src/services/` to stay under 500 lines; no
new code area.

### 17.1 (feature 38b area, item 7b): Try it for reading requests, on the API page and `/docs`

What the owner sees, in the sketch's words: the page note gains "Open a
route and press Try it to send it to this Gateway and see the real answer."
An opened route shows the orange **Try it** with "Sends a real request to
this Gateway; it changes nothing." (changing routes: greyed, with the
first-version line; no-Try-it routes: the dashed box with the reason). Try
it opens: the title, the sign-in pill ("Sent with this page's sign-in · no
key typed or shown", "No sign-in needed", or "Not signed in"), **Close**,
boxes under "In the address", "After ? in the address" and "Headers" with
"required" marks and help lines (or "This route takes nothing: just
Send."), **Send** with the address kept up to date while typing,
"Sending…", then the answer: status and plain words, ms, **Copy**
("Copied"), Content-Type, size and ETag only (rule 4), the body or "No
body.". A 401 adds the sketch's "You're not signed in to this page any
more…" box and signs the page out (S-20.3); a 404 shows the Gateway's
message in the amber box, another refusal its message in the red box.

Files: new `web/src/services/try-it.ts` (the rule) and
`try-request.ts` (boxes to address; answer to what is shown), each with a
test; `services/api-docs.ts` (each route row gains its verdict and the
parameter facts the boxes need); `core/api.ts` and its test: a browser-only
sender `tryRoute` (T1: own address, `credentials: "same-origin"`, `cache:
"no-store"`, no key header, no sharing of GET answers, an AbortSignal;
gives status, body, type, ETag, time; sends nothing in Workshop's panel);
new `screens/api/try-controller.ts` and `draw-try.ts`, with
`controller.ts`, `draw-view.ts`, `api.css`. Rust, docs area: T2's path
parameter words and examples, and `writeOnly` on `api_key` in
`POST /admin/endpoints/{id}`'s body (E-2.1 asks it; missing today):
`crates/gateway/src/docs/`, `settings/resources/endpoints/views.rs`; then
`cargo xtask docs` (`docs/openapi.json`, `web/src/types/`) and `web/dist`.
Browser: new `web/tests/api-try-it.spec.ts`, `docs-page.spec.ts`.

Tests first. Node: `e2_4_try_it_every_route_of_the_committed_description_has_its_verdict`
(the guard test), `e2_4_try_it_none_for_shutdown_keys_endless_and_file_answers`,
`e2_4_try_it_a_route_it_cannot_read_gets_no_button` (a required `writeOnly`
parameter, a stream answer, a POST without `x-applies`),
`e2_4_try_it_key_headers_get_no_box`, `e2_4_try_it_address_from_the_boxes`
(T3), `e2_4_try_it_answer_shows_only_type_size_and_etag`,
`e2_4_try_it_answer_words_by_status`,
`e2_4_s20_5_try_it_sends_only_in_a_browser_and_never_a_key`,
`s20_3_a_try_it_401_signs_the_page_out`,
`e2_4_try_it_changing_routes_are_greyed_in_the_first_version`,
`e2_4_try_it_one_request_at_a_time_and_close_stops_it`,
`e2_4_try_it_inside_workshops_panel_there_is_none`. Rust:
`e2_2_every_path_parameter_has_a_description_and_an_example`,
`e2_1_every_secret_field_of_a_request_body_is_write_only`. Browser
(conductor runs): `GET /v1/models` gives 200 with type and size; an unknown
`GET /v1/models/{id}` gives 404 and its words; `GET /admin/config` shows
`"***"`, never the key; no request carries `Authorization` or `x-api-key`;
`POST /shutdown` and `GET /admin/progress` show their no-Try-it box; a PUT
shows Try it greyed; `/docs` has Try it, and without the cookie gives the
401 words.

Spec IDs: E-2.4 (the view, extended), E-2.1 and E-2.2 (the description
fixes), S-20.3, S-2.12, S-3.3. Required in every feature: S-3.18, no new
route, Try it's requests come from the Gateway's own address (the existing
cross-site test covers every route); S-2.33, nothing written; time limits,
each route keeps its own (S-8.5 and each section's), and Close or leaving
the screen stops the wait. not-yet-built.txt: nothing goes (Try it has no
spec ID of its own; the S-20.5 line stays, question 1).

### 17.2 (feature 38b area, item 7b): changing requests, with "Are you sure?"

What the owner sees, in the sketch's words: on *ask* and *red* routes Try
it works, with "Sends a real request that changes something; you are asked
first." New boxes: **Request body (JSON)** filled in from the example, with
"A key may only be sent back as "***"…", "Back to the example" and "This is
not valid JSON yet: …"; `revision` filled in with **Read again** (T8);
`If-Match` empty; `dry_run` as the tick box "Change nothing (dry run)…".
**Send…** opens **Are you sure?**: what will change in plain words, "The
exact request" (with "Cookie: (this page's sign-in, not shown)"),
**Cancel** focused (Enter, Esc or a click outside cancel) and **Yes, send
it**; *red* routes get the red edge and red button ("Yes, apply now" for
apply). A dry run sends at once ("Send (dry run: changes nothing)"). A key
typed into the body is not sent, with the sketch's "Not sent: … looks like
a key…" line (T9). Answer boxes added: 422 with what to fix, 412 with Read
again, 428 with Fill it in, "Staged: it waits in the orange bar…" (T10 for
`/docs`), "Dry run: nothing was changed…". After a staged change the
changes bar is asked at once (`refresh()`).

Files: `services/try-it.ts` (kinds), `services/try-request.ts` (body,
example keys as `"***"`, the key guard, revision, dry run), new
`services/try-words.ts` (what will change, by route), new
`screens/api/draw-sure.ts` (the dialog, after the folder window's dialog
pattern), `try-controller.ts`, `draw-try.ts`, `api.css`;
`web/tests/api-try-it.spec.ts`.

Tests first. Node: `e2_4_try_it_changing_routes_ask_first_and_red_for_destructive`,
`e2_4_s2_12_try_it_never_sends_a_typed_key`,
`e2_4_try_it_example_keys_start_as_stars`,
`e2_4_try_it_dry_run_skips_are_you_sure`, `e2_4_try_it_cancel_is_the_default`,
`e2_4_try_it_revision_filled_and_read_again`,
`e2_4_try_it_answer_words_for_412_422_428_staged_and_dry_run`,
`e2_4_try_it_a_staged_change_reaches_the_changes_bar`; the guard test's
list updated. Browser (conductor runs; temporary folders only): PATCH
  `/admin/settings/server` with `log_level` → Are you sure → Yes → staged,
  and the bar shows one change; Cancel sends nothing; a bad value gives 422
  with its list; a change made elsewhere first gives 412; `POST
  /admin/config-apply` shows the red dialog; a typed key is not sent. No
  test presses Yes on a route that downloads or installs.

Spec IDs: E-2.4, S-2.12, S-20.3, S-2.6 to S-2.10 and E-1.2 (seen from the
page; nothing new in them). Required in every feature: settings are written
only through the existing routes, which already save safely (S-2.33);
S-3.18 and time limits as in 17.1. Not in not-yet-built.txt: nothing goes.

### 17.3 (feature 38b area, item 7b): POSTs that change no settings, and chats sent whole

What the owner sees: on *light* routes (today `POST /v1/chat/completions`,
`POST /v1/tools/web_search`, `POST /admin/hf/token/validate`,
`POST /admin/library/remove-preview`, `POST /admin/reveal`) Try it works,
and Send… opens the lighter "Are you sure?" (no red) saying it changes no
settings and what it still does: a chat runs the model ("for an online
model, the provider may charge for it"), web search asks Brave ("Brave may
charge for it"), the token check asks Hugging Face, the preview only shows
what would be removed, Show in Explorer opens a window. A chat with
`"stream": true` is not sent: "Chats are sent whole here: set stream to
false." (rule 5).

Files: `services/try-it.ts`, `services/try-words.ts`,
`services/try-request.ts`, `draw-sure.ts`; `web/tests/api-try-it.spec.ts`.

Tests first: Node `e2_4_try_it_posts_that_change_no_settings_get_the_lighter_warning`,
`e2_4_try_it_chats_are_sent_whole`; the guard test's list updated.
Browser: the lighter dialog for web search and for a chat, then Cancel
(nothing reaches Brave or a provider); `"stream": true` is not sent.

Spec IDs: E-2.4, S-3.8 (Hugging Face routes sent with the cookie use the
Gateway's saved token, as for every page call). Required in every feature:
no settings written; S-3.18 and time limits as in 17.1. Not in
not-yet-built.txt: nothing goes.

## The sketch, checked

Every part the sketch draws is placed in 17.1 to 17.3 (the rail item,
Expand/Collapse all and the panel's line came with 16.48); only its own
"Jump to"/"Pretend" controls are not built. Nothing else is added except
T2 and the E-2.1 fix; "could come later" items are on the later list.

## Decisions (proposed T1 to T12; accepted by the conductor, 2026-11-27, as decisions 540 to 551: T1 = 540 … T12 = 551)

- **T1.** Try it has its own browser-only sender that may call any route
  the description lists and the rule allows; the page's other calls keep
  their `/admin/`-only check.
- **T2.** The ten path parameters with no words or example in the API
  description get both (e.g. `section`: "One of: server, timeouts, …",
  example `server`), so boxes start filled as the sketch draws.
- **T3.** In an address box `/` is sent as it is (so `org/repo:Q4_K_M`
  works) and the rest is encoded, `.` and `..` included, so a box can never
  step to another route; Send stays greyed while an address box is empty.
- **T4.** HEAD counts as reading (only `HEAD /admin/hf/relay/...` today).
- **T5.** Answers are plain text, JSON pretty-printed without the sketch's
  colours, like the page's examples (S-3.14); size is the bytes received.
- **T6.** Plain words for the sketch's statuses; others show the status and
  its standard name.
- **T7.** Try it's refusals show in its answer, not as red notices
  (S-20.6); a 401 also shows S-20.3's alert and signs the page out.
- **T8.** The revision box is filled from `GET /admin/config-dirty` when
  Try it opens, and again on "Read again".
- **T9.** A key in a body is a field marked `writeOnly`, a field named
  `key`, `token`, `secret` or `password` or ending in `_key`, `_token`,
  `_secret` or `_password`, and any value under `headers` or `env` (hidden
  like keys, decision 402). It may only be `"***"`, `null` or an existing
  `${NAME}` reference; example bodies start with `"***"` there.
- **T10.** On `/docs` (no orange bar) a staged answer says "Staged: it
  waits for Apply on the Settings page."
- **T11.** Red is the `x-destructive` mark: apply, unload, clearing caches,
  removing model files (rule 2), plus throwing away waiting changes,
  cancelling a download and the three llama.cpp engine changes.
- **T12.** One request at a time: Send stays greyed while one is on its
  way; Close or leaving the screen stops it. No Cancel button (not drawn).

## Questions for the owner (answered by the conductor, 2026-11-27)

Conductor: question 1 is settled by the owner's decision 537 (the approved sketch shows Try it on `/v1/models` and `/v1/chat/completions`): build as approved, browser only, never in Workshop's panel; SPEC-QUESTIONS row 57 asks the spec to match. Question 2 accepted as decision 552: no Try it for file answers (on the later list).

Accepted from the 17.1 build and review (conductor, 2026-11-27): **553** an address part that is `.` or `..` (any spelling) is never sent and Send stays greyed; **554** a route this page cannot read gets no Try it, with the line "this page can't tell what this route takes"; **555** the size shows as "Bytes received", and "No answer" shows only inside Try it; **556** each route area keeps its own path words (a `path` field), since R-25 refuses a route list in the docs area; **557** the Hugging Face relay's HEAD gets no Try it either (it reaches Hugging Face); **558** Try it stops waiting after 30 s and never follows a redirect; **559** "No sign-in needed" shows only on routes open to everyone (`/health`); other routes say they use the page's sign-in.

Accepted from the 17.2 build and review (conductor, 2026-11-27): **560** the "Not sent" line says "…or change keys elsewhere on this page"; **561** the key check lives in `core/typed-keys.ts` and the sender checks again with the description's writeOnly names; **562** the body is sent re-written exactly as the dialog shows it; **563** other routes' "what will change" is their description's first sentence; **564** every change that goes through (not a dry run) asks the orange bar again; **565** Enter on Yes sends (Cancel has the focus first); **566** the revision box is not refilled after a change ("Read again" does it); **567** Yes sends exactly the request the dialog showed, and the dialog keeps the focus; **568** key names are compared lowercased, letters and digits only, by endings, beginnings and a few words anywhere (typed-keys.ts), with ordinary names such as `max_tokens` and `keys` kept ordinary and checked against every field in the API description; checking values shaped like keys is on the later list.

Accepted from the 17.3 build (conductor, 2026-11-27): **569** a chat's `stream: true` is refused, and a missing `stream` is filled in as false and shown; **570** a chat through Try it waits up to 300 s (every other route 30 s); **571** the words for the token check, the removal preview and Show in Explorer are the builder's, and any other light route says "This changes no settings." with its first sentence.

1. **The spec says the page never calls `/v1/` routes** (S-20.5, because
   Workshop's proxy forwards only `/admin/`), nor `GET /admin/progress`,
   nor any route outside its list; Try it calls whichever route you pick.
   Recommendation: build it as approved (in a browser only, only when you
   press Send, never inside Workshop's panel), and add a SPEC-QUESTIONS row
   asking the spec to allow Try it (with T7's S-20.6 difference).
2. **Answers that are files:** `GET /admin/hf/relay/{tag}/{path}` (a file
   from Hugging Face, possibly many GB) and `GET /config/{rest}` (the page's
   own files). Recommendation: no Try it, like endless answers.

No hard stop: no new library, no new code area, no install, settings or
Windows change; the screen is in the approved sketch.

## Later list (proposed for LATER.md)

- From the sketch: "Copy as a command"; a history of requests sent; filling
  boxes from an earlier answer; showing all headers.
- Colours in answers (T5); a Cancel button while sending (T12).
- Streaming chats in Try it; Try it for file answers (question 2).
- Adding or changing provider headers and `env` values through Try it (T9).

## Done: 17.1 (milestone 17.1)

What the Gateway now does: on the API page and on `/docs`, in a browser,
an opened route shows **Try it** under its description. Reading routes
(GET, HEAD) get the orange button ("Sends a real request to this Gateway;
it changes nothing."); changing routes show it greyed with "In the first
version, Try it is for reading requests (GET) only."; stopping the Gateway,
key routes, the endless progress stream and file answers show the dashed
box with the reason. Try it opens with the sign-in pill, Close, boxes filled
from the route's examples (a key header gets no box), Send with the address
kept up to date, "Sending…", then the answer: status in plain words, time,
Copy, Content-Type, size and ETag, the 401/404/refusal box, the body or
"No body.". A 401 also signs the page out (S-20.3). Nothing is sent inside
Workshop's panel, no key header is ever sent, one request at a time, and
Close or leaving the route or screen stops it. The page note gains the
Try it sentence.

The API description: every path piece now has words and an example
(T2), kept by each area in its own `routes.rs` (a new `path` field of a
route's description, `piece(...)`; the repo's check R-25 refuses a list of
route paths elsewhere), and `api_key` in `POST /admin/endpoints/{id}`'s body
is marked `writeOnly` (E-2.1).

Files: web `src/services/try-it.ts`, `try-request.ts` (+ tests),
`src/screens/api/try-controller.ts`, `draw-try.ts`, `try.css` (+ tests),
`controller.ts`, `draw-view.ts`, `draw.ts`, `services/api-docs.ts`,
`core/api.ts` (`tryRoute`) and their tests; `tests/try-it-guard.test.ts`
(the 96-route guard), `tests/try-it-sign-out.test.ts`; browser specs
`tests/api-try-it.spec.ts` (new) and `tests/docs-page.spec.ts` (one test
added), not yet run; `web/dist`. Rust: `http/registry/operation.rs`
(`path`, `piece`), every route's description (`path: &[]` or its words),
`docs/openapi.rs`, `docs-tests.rs`, `endpoints/views.rs`;
`docs/openapi.json`.

What's left: 17.2 and 17.3; the browser specs to run (conductor).
`PATCH /admin/endpoints/{id}` gets no Try it by rule 2, because its
description marks `api_key` (and `dominion`) as required; fixing that
description would make it an "ask" route in 17.2.

Fixes after the browser run and review (17.1): Try it stops waiting after
30 s ("No answer within 30 s: Try it stopped waiting."); a request the page
would not send says "Not sent: this page isn't signed in…"; the sender
re-checks `.`/`..` parts itself and never follows a redirect (shown as
"Redirect … not followed here", since the browser hides its status); the
size is labelled "Bytes received"; the relay's HEAD has no Try it, like its
GET. Browser tests corrected: `GET /v1/models` shows the signed-in pill (a
browser's request carries the cookie; only `/health` needs no sign-in at
all), and on `/docs` the S-20.3 alert is the one `.rv-notice` (no red one).

## Done: 17.2 (milestone 17.2)

What the Gateway now does: on the API page and on `/docs`, routes that
change settings or do something (marked "waits for Apply" or "changes at
once") get the orange Try it with "Sends a real request that changes
something; you are asked first." Try it shows the body box filled from the
route's example, with "***" wherever a key would go, "A key may only be sent
back as "***"…", "Back to the example" and, while typing, "This is not valid
JSON yet: …"; the revision filled in from the page's own read, with "Read
again"; If-Match empty; the dry run as a tick box. **Send…** opens **Are you
sure?**: what will change in plain words, the exact request (the sign-in
shown only as "(this page's sign-in, not shown)"), **Cancel** focused (Enter,
Esc or a click outside cancel) and **Yes, send it**; red edge and button for
routes that delete or stop something ("Yes, apply now" for Apply). A dry run
sends at once. A key typed anywhere in a body is never sent ("Not sent: …
looks like a key…"), checked by Try it and again by its sender. Answers add
a 422's list of what to fix, a 412's "Read again", a 428's "Fill it in",
"Staged: …" (on `/docs`: "waits for Apply on the Settings page") and "Dry
run: …"; after a change goes through, the orange bar is asked at once. POSTs
that change no settings stay greyed (17.3).

`PATCH /admin/endpoints/{id}`: its description no longer marks `api_key`
and `dominion` as required (E-1.10 says the body is a merge patch), so it is
now an "ask" route; a new Rust test checks that no PATCH body requires a
field.

Files: web `src/core/typed-keys.ts` (the key guard, shared with the sender),
`core/api.ts` (`tryRoute`: changing methods, JSON body, never `/shutdown`),
`services/try-it.ts` (body box, dry run, revision start empty),
`services/try-request.ts` (body, change answers), new `services/try-words.ts`,
`services/api-docs.ts`, `screens/api/try-controller.ts`, `draw-try.ts`, new
`draw-sure.ts`, `controller.ts`, `draw.ts`, `try.css`, their tests;
`tests/try-it-guard.test.ts` (one verdict changed);
`tests/api-try-it.spec.ts` (three new browser tests, one changed; not yet
run); `web/dist`. Rust: `settings/resources/endpoints/one.rs`,
`docs-tests.rs`; `docs/openapi.json`, `web/src/types/api.ts`.

What's left: 17.3; the browser tests to run (conductor).

Fixes after the review (17.2): Yes sends exactly the request "Are you
sure?" showed (kept when it opened; typing, "Read again" and a late revision
read change nothing while it is open), and the focus stays in the dialog
(Tab and Shift+Tab between Cancel and Yes). The key guard compares names in
lower case with only letters and digits (so `apiKey`, `x-api-key`,
`accessToken`, `authorization`, `bearer`, `credentials`, `passwd`, `secrets`
are keys) and hides every value under any name holding header or env
(`extra_headers`, `env_vars`, `environment`); a new test
(`tests/typed-keys-guard.test.ts`) checks that, of every field name in the
Gateway's own request bodies, only `api_key` and `token` (and the writeOnly
`value`) read as keys and only `headers` and `env` hide values. The sender
gets the description's writeOnly names too. Checking what a value looks
like (such as "sk-…") is on the later list.

## Done: 17.3 (milestone 17.3)

What the Gateway now does: on the API page and on `/docs`, POSTs that change
no settings (a chat, web search, the Hugging Face token check, the removal
preview, Show in Explorer) get the orange Try it with "Sends a real request
that changes no settings; you are asked first." **Send…** opens the lighter
"Are you sure?" (never red) saying it changes no settings and what it still
does: a chat runs the model ("For an online model, the provider may charge
for it."), a web search goes to Brave ("Brave may charge for it."), the token
check asks Hugging Face about the Gateway's saved token, the preview deletes
nothing, Show in Explorer opens a window. Their answers are shown plainly and
never ask the orange bar. Chats are sent whole: a body with `"stream"` other
than false is not sent ("Chats are sent whole here: set stream to false."); a
chat with no `stream` gets `"stream": false`, shown in "The exact request" and
sent so; the sender checks again itself (a chat must say `"stream": false`,
and no body may ask for a stream). A chat waits up to 300 s for its reply
(other routes 30 s), and the "No answer within …" line says which.

Files: web `src/services/try-it.ts` (`whole`), `try-request.ts` (stream
check, `SENT_WHOLE`), `try-words.ts` (the lighter words), `core/api.ts` (the
sender's stream check), `screens/api/try-controller.ts`, `draw-try.ts`
(`LIGHT_HINT`; the first version's greyed line is gone), new
`screens/api/try-send.ts` (the request on its way, its time limits and the
changes bar, split from `try-controller.ts` for the 500-line limit) with
`try-send.test.ts`; their tests; `tests/api-try-it.spec.ts` (one browser
test changed, one new; not yet run); `web/dist`. No Rust change, no route
change; the 96-route guard's verdicts are unchanged.

What's left: the browser tests to run (conductor).
