# Plan for feature 34a: the Remote page, with the "changes not applied" bar

Sprint 16, milestones 16.3 to 16.8 (16.1 and 16.2 were decision 449's fix).
Page work mostly; no new Gateway routes are expected. Ends with a release
build in which you add one OpenAI-style provider on the page, with no
Notepad, and chat with its model in Workshop (see "How you try it").
S-20.43 ("more controls for connections") is 34b, with feature 30.

**Decision 480 (the owner, 2026-11-26):** `sketches/remote-page-v2.html`
is approved; 16.6 to 16.8 build from it.
**Decision 479 (the owner, 2026-11-26):** endpoints go on the Remote page,
not under Settings. 16.8 builds them there, after a quick updated sketch
(`sketches/remote-page.html`, part 7) for the owner's OK. "Settings >
Endpoints" below now means that part of Remote.

## In short (for the owner)

The Settings page gets a Remote page: the online models you have, a list
of online providers (from the Runvil cloud model sheet) to pick models
from, a box for the provider's key, and Settings > Endpoints listing your
connections. Nothing you change there is used at once: it waits in the
orange "changes not applied" bar (your approved sketch) until you press
Apply, or Revert to throw it away. Keys go only to the Gateway, which keeps
them encrypted and never shows them again. Until the Anthropic part
(29a-2), the page offers only providers that speak OpenAI's style.

Some parts are not in your mock, so they are drawn in a new sketch for
your OK first: `sketches/remote-page.html` (questions below).

## Already built (no work)

- **Gateway routes** (29a-1, features 26 and 37a): `GET /admin/endpoints`
  (connections, key `status` and `hint`, the built-in provider list as
  `supported`, the revision), `POST` and `DELETE /admin/endpoints/{id}`
  (staged, with `?revision=` and refusals pointing at `/api_key`,
  `/base_url` or a model), `GET /admin/cloud-models` and its refresh,
  `GET /admin/config`, `GET /admin/config-pending` (review rows, keys only
  as `***`, `restart_required`, `file_changed_since_staged`), `GET
  /admin/config-dirty`, `POST /admin/config-apply` and `-revert` (with
  revisions, 409 after a hand edit, E-1.3), applied with no restart. All
  have the cross-site check (S-3.18), safe writes (S-2.33) and their time
  limits (the sheet: 10 s to connect, 30 s between reads, 120 s in all).
- **The page:** frame, rail, router, screen and part registries, notices
  (red, green, "can't reach"), the API client with Workshop's bridge,
  polling only while showing, the Settings screen with its side list, and
  the Local and Discover screens to copy from. The page's route list
  (`web/src/types/routes.ts`) already has every route 34a calls.
- **Sketches:** the bar's, approved (decision 405).
- No new libraries are expected.

## What is in your mock, in the approved bar sketch, or needs the new sketch

**In your mock** (built as the mock shows, with the spec's words):
- Remote's list and panel (the mock's Model hub, Remote tab): kind filters
  with counts, rows (name, "<connection> · key set", context), the panel
  (name, context/Vision/kind tags, "API", the provider's model name). The
  mock's "Use model" button is left out (the spec).
- "＋ Add a model" on Remote, opening Add a model (Remote).
- Add a model (Remote): "Sheet generated …" with Refresh; kind chips with
  counts; provider rows (mark, name, tier chip, "<n> models", "· stale",
  "No models yet"); "Select a provider"; a provider's panel (tier, count,
  live or stale, the stale note, the type and family boxes, model rows with
  tick, kind, date, context and ability chips, "+<n> snapshots",
  "✓ Added", "＋ Add selected (<n> of <m>)"); the key box (label, hidden
  box, Connect, Cancel, "Enter a key to connect.", the note in the spec's
  words: "The key is kept by the Gateway, encrypted, and never shown
  again."); "✓ Key set" with Remove.
- Settings' side list with "Endpoints".

**In the approved bar sketch** (decision 405): the bar with its count,
Review (now, after, when, keys as "(new key)", "(removed)" or
"(unchanged)", the restart line), "Applying…", "Settings applied", a
refused apply (hand edit, failed checks) shown in the review, Revert's
question and "Changes reverted.", the restart notice.

**Needs the new sketch** (`sketches/remote-page.html`, numbered as on the
sketch):
1. Local and Remote as two rail items; Add a model without the mock's
   Local/Remote tabs, "← Back" returning to where it was opened.
2. The sheet's states: "Loading the cloud model sheet…", no sheet (the
   message with Refresh), a failed Refresh (red notice, sheet kept).
3. Anthropic left out until 29a-2 (hidden or greyed: your pick); a
   provider with no OpenAI-style address listed, and refused with the
   spec's message when you try to add it.
4. Connect and "＋ Add selected" only stage: the box closes, the ticks
   clear, the bar counts the change; "✓ Added" and "✓ Key set" appear
   after Apply.
5. Refusals: under the key box when it is open, else as a red notice;
   "The settings changed since you opened this. Check your change and save
   again." keeping the typed key.
6. Remove asks first, in the page's own panel, then stages.
7. Settings > Endpoints: each connection with its address, key chip and
   hint, its models, Remove and "＋ Add".
8. "＋ Add API key" on Remote is left out until Secrets (your answer to
   problem 3); shown on the sketch as a note only.

## Scope by spec ID

- **Remote page:** S-20.14 (without "＋ Add API key", which opens Secrets:
  feature 35), S-20.7 (`#/remote`, `#/providers`, their rail entry and
  "← Back").
- **Add a model, Remote:** S-20.19, S-20.20, S-16.32 (the page's part:
  the address from the sheet; see question 6), S-20.29 (the key box).
- **The bar:** S-20.21 (not the profile-switch restart notice: S-20.22,
  feature 35), S-20.6 (the green notice for an applied edit), S-20.4,
  S-20.2 and C-8.2 (the `apply` and `revert` actions in Workshop's panel),
  E-1.3 and S-2.8 to S-2.10 as the page shows them.
- **Settings > Endpoints:** S-20.26.
- **Routes the page now calls:** S-20.5 and C-8.5 (cloud models and
  refresh, endpoints, config, config-pending, config-dirty, apply,
  revert).
- **Required in every feature (R-7, D-108):** no new route is expected;
  the page calls only its own address (S-3.18, checked by the browser
  tests: no request leaves the page's origin, no key in an address or in
  browser storage); every write goes through the Gateway's staging (S-2.33
  already built); the routes' time limits are already built (S-8.5, the
  sheet's own). The page sets no time limit of its own in Workshop's panel
  (S-20.4).

**Not in 34a:** S-20.43 (34b); Secrets and "＋ Add API key" (S-20.23,
feature 35); Profiles, the other Settings sections, About and the stop
button (S-20.22, S-20.24, S-20.25, S-20.27, S-20.28: feature 35); a box
for a model's context size (LATER.md, decision 408); who staged a change
and the stage-scope key (E-3.4, E-3.5: features 27 and 39); Anthropic's
and Gemini's own formats (29a-2, 29a-3). Their lines stay in
not-yet-built.txt.

## The milestones, in build order

Each ends with the page's unit tests and type check passing (`npm run
test:unit`, `npm run typecheck`; no browser) and browser test files
written; the conductor runs the browser tests in the push (one Chrome,
alarm on). Test names start with the spec ID (`s20_19_...`).

### 16.3, feature 34a (part a): the page's data and rules, behind the scenes
No screen changes. Under `web/src/services/` and `web/src/core/`:
- Connections: read `GET /admin/endpoints`; stage a connect or a removal
  with `?revision=`; on 412, read again and report "changed since you
  opened this"; refusals kept with where they point.
- The sheet: read it, ask again every second while it answers 503 and a
  screen watches it; 502 kept as "no sheet" with its message; Refresh
  (one at a time), a failed one keeping the sheet. Read field by field: a
  bad entry never breaks the list.
- The changes: `GET /admin/config-dirty` every 5 seconds while showing
  and after each staging; review, Apply and Revert with the revision;
  every refusal code of S-20.21 and E-1.3; the `apply` and `revert`
  actions to Workshop.
- Online models: `GET /admin/config`'s `[[model]]` entries with their
  connection's key status.
- Plain rules with unit tests: which providers are offered (decision 451),
  kind and tier words, "<n>K ctx", "Sheet generated <date, time> UTC",
  newest first, families, snapshot groups, "✓ Added", the connect's body
  (S-20.20, S-16.32), where a refusal is shown (decision 455).
- "← Back" returns to the screen that opened it (S-20.7).

### 16.4, feature 34a (part b): the "changes not applied" bar
As the approved sketch shows, on every screen, in a browser and in
Workshop's panel: the bar and count, Review, Apply with "Applying…" and
"Settings applied" (screens read again), refusals in the review (422 with
every problem, 409 hand edit, 500, 503), a 412 on Apply showing the new
review, Revert's question and "Changes reverted.", the restart notice
until the page is reopened. Browser tests with the test's own answers,
both modes. It already shows changes staged by Workshop or a program.

### 16.5, feature 34a (part c): Add a model, Remote: browsing the sheet
Needs your OK on sketch parts 1 to 3. `#/providers` ("Add a model",
"← Back"): the sheet's states, the kind chips, the provider list (decision
451), a provider's panel, type and family boxes, model ticks, snapshot
groups, "✓ Added" and "✓ Key set" as in effect. Nothing is staged yet.
(If the OK is not in yet, only the mock's parts are built and parts 2 and
3 move to 16.7.)

### 16.6, feature 34a (part d): the Remote page
Needs your OK on sketch part 1. `#/remote` with its rail item: kind
filters with counts, the list and panel (S-20.14), "＋ Add a model"
opening the providers list, asked again every 5 seconds while showing and
after Apply or Revert.

### 16.7, feature 34a (part e): connecting, adding models, removing
Needs your OK on sketch parts 4 to 6. The key box, Connect and
"＋ Add selected" staging (S-20.20), refusals placed as decision 455 says,
the 412 message with the typed key kept, Remove asking first then staging
(S-16.28). Key rules of S-20.29 checked by browser tests: the key only in
the call's body, the box hidden-text with autofill off and cleared on the
answer, never in an address, browser storage or the page's text.
The screen drops the connect step and clears the key box after Connect
or Cancel, and keeps the typed key only on a 412 (16.3 review).

### 16.8, feature 34a (part f): the end-to-end test, and the build to try
The connections list is on the Remote page, not under Settings (decision
479; built in 16.6 and 16.7: each connection with its address, key chip,
hint and models, Remove on its panel, "＋ Add a model"). What is left: one
end-to-end browser test with the real Gateway and the fake provider:
connect on the page, Apply, the model is in `/v1/models` and answers a
chat. Then the release build for you to try.

## Decisions proposed (numbered after decision 450)

451. **The providers the page offers until 29a-2:** every provider of the
     sheet except Anthropic, whose built-in connection uses Anthropic's own
     format (S-16.25). Google Gemini is offered, connected at Google's
     OpenAI-style address as S-16.25 does (question 3). A provider with no
     OpenAI-style address stays listed (S-20.19) and is refused when added
     (S-16.32's message, shown at once without asking for a key).
452. **What "connected" means for "＋ Add selected":** a connection in
     effect or already staged, so a second "Add selected" before Apply
     sends only the models; "✓ Key set" and "✓ Added" follow only what is
     in effect (S-20.20).
453. **The revision each call carries:** the one from the page's latest
     read of what it builds on: `GET /admin/endpoints` for Connect, Add
     selected and Remove; `GET /admin/config-pending` for Apply and Revert.
454. **How often lists are asked:** Remote and Endpoints every 5 seconds
     while showing, like Local, and after each Apply or Revert; the sheet
     every second only while it is still downloading.
455. **Where a refusal shows:** under the key box when it is open (the
     spec's "in the key field"), else as a red notice; nothing is staged
     and a typed key is never shown back.
456. **The sheet is read field by field by the page,** as the library
     list is; the page's generated types keep the sheet "as published" (no
     change to the type generator).
457. **"stale" for a provider only when the sheet says `stale`;** every
     other status reads "live" (the spec's two words). Easy to change.
458. **"← Back" on Add a model** returns to the screen that opened it
     (Remote or Settings > Endpoints), else Remote.
459. **No new code area:** new folders `screens/remote`,
     `screens/providers`, `parts/changes` and `parts/endpoints` (a Settings
     section), and new files in `services/`, all inside the page's
     existing areas.

## Questions for the owner

**Answered by the owner, 2026-11-26 (decision 477):** 1 to 6 as
recommended, except 4: real logos from allowed sources (LEGAL-LIST.md);
the two-letter mark only where no allowed logo exists.

1. OK to build the parts in `sketches/remote-page.html` as sketched? Recommend: yes.
2. Before the Anthropic part, should Anthropic be hidden from the providers list or shown greyed? Recommend: hidden.
3. Offer Google Gemini now, through its OpenAI-style address (it works today)? Recommend: yes.
4. Provider marks: plain two-letter marks instead of the mock's company logos (PLAN.md question 9, still open)? Recommend: plain marks for now.
5. Of the Settings sections, 34a builds only Endpoints; the rest come with feature 35 (PLAN.md question 1). Recommend: yes.
6. The spec lets a new connection's key point to an environment variable, but your decision 398 allows that only by editing the file; the page offers only a typed key. Recommend: keep it so, and close that part of S-16.32.

## Things to watch

- Inside Workshop's panel, Workshop waits 30 seconds for an answer
  (C-8.4) while a sheet Refresh may take up to 120: a very slow Refresh
  there shows "Can't reach the Gateway" until the next answer. Nothing to
  build; noted for the spec side.
- A second Remove of a connection whose removal is already staged gets the
  Gateway's "no endpoint" message as a red notice.
- not-yet-built.txt's C-8.5 line still says `POST /admin/config-apply`
  comes "with part 26e"; the conductor checks it is current.

## How you try it (after 16.8)

Everything is done on the page: no command line, no Notepad. You need an
API key from an online provider that works the OpenAI way (OpenAI,
Mistral, OpenRouter, DeepSeek or xAI work now; Groq has no models in
today's cloud sheet), or from Anthropic, which is offered too since
16.13 and connects the same way, in its own format (PLAN-29a-2.md, "How
you try it").
1. Quit the Gateway: right-click the Runvil tray icon and choose Quit.
   Then double-click `SWAP-IN-NEW-GATEWAY.cmd`, as before, and start
   Workshop (it starts the Gateway).
2. Right-click the Runvil tray icon and choose Settings. The page opens in
   your browser.
3. Click Remote in the left menu. It lists your online connections and
   their models ("No connections yet." if there are none).
4. Only if you added OpenAI in Notepad for 29a-1: click the `openai` row
   in that list, click Remove in the panel on the right, then Remove again
   to confirm, then Apply in the orange bar. (Adding it again below keeps
   the key encrypted instead of in the settings file.)
5. Click "＋ Add a model". Wait until the providers list shows (a moment
   the first time).
6. Click your provider. Tick one chat model whose size shows "33K ctx" or
   more (Workshop needs a model of 33K or more), and click "＋ Add
   selected".
7. A key box opens. Paste your key into it and click Connect. The orange
   bar says "Changes not applied yet". Click Review if you want to see the
   change (the key shows only as "(new key)"), then Apply. A green
   "Settings applied" appears, and the provider shows "✓ Key set" and the
   model "✓ Added".
8. Click "← Back": the model is on the Remote page, under its provider,
   marked "key set".
9. In Workshop, pick the model (its name starts with the provider's name,
   for example `openai/...`) and chat. If it isn't listed yet, close and
   reopen Workshop's model menu.
To undo: on the Remote page, click the provider's row, Remove, Remove
again to confirm, then Apply. Or go back to Workshop's own Gateway: quit
the Gateway from the tray and double-click `SWITCH-BACK-GATEWAY.cmd`.

## Done: 34a part a (milestone 16.3)

Feature 34a, part a. Built 2026-11-25 (sprint 16) by a build helper; not
yet reviewed. Nothing on the page changes: the new services are not used
by any screen yet, so the built page does not include them.

**What the page now has behind the scenes:**
- The cloud model sheet (`services/sheet.ts`, `sheet-read.ts`): read field
  by field; asked every second only while it is still downloading and a
  screen watches; "no sheet" kept with its message; Refresh one at a time,
  a failed one shown as a red notice with the sheet kept.
- Connections (`services/endpoints.ts`): read every 5 seconds while
  watched; a connect or removal staged with `?revision=` from the latest
  read, the key only in the body; a 412 reads again and gives "The
  settings changed since you opened this. Check your change and save
  again."; refusals kept with where they point (`services/refusals.ts`).
- The changes (`services/changes.ts`, `review.ts`): the dirty check every
  5 seconds while watched and after each staging; the review in words;
  Apply and Revert with the review's revision, one at a time, every
  refusal of S-20.21 and E-1.3 given back for the review; `apply` and
  `revert` told to Workshop's panel; "Settings applied", "Changes
  reverted.", the restart flag.
- Online models (`services/online.ts`): `[[model]]` entries with their
  connection's key status and hint.
- Plain rules (`services/providers.ts`, `sheet-words.ts`): providers
  offered (decision 451, with `HIDE_ANTHROPIC` and `OFFER_GEMINI` as one
  constant each, pending the owner's questions 2 and 3), kind and tier
  words, "<n>K ctx", "Sheet generated <date> <time> UTC", newest first,
  families, snapshot groups, "✓ Added", "✓ Key set", "connected"
  (decision 452), the connect's body, where a refusal shows (decision 455).
- "← Back" (`core/router.ts`): a screen may list the screens it is opened
  from (`backFrom`); Back returns to the one shown before it, else its
  own `back`; the rail lights the entry the address is under.

**Files:** `web/src/services/` changes, endpoints, fields, online,
providers, refusals, review, sheet, sheet-read, sheet-words (each with its
`.test.ts` but fields); `web/src/core/` router (and `router.test.ts`),
registry, frame; `web/dist/app.js` rebuilt; `not-yet-built.txt` (C-8.5
line brought up to date).

**Left:** the bar (16.4), the providers screen (16.5), the Remote page
(16.6), connecting and removing on screen (16.7), Settings > Endpoints
(16.8). The S-20.14, S-20.19, S-20.20, S-20.21 and S-20.26 lines stay
plain: the ID check counts only Rust and browser tests.

## Done: 34a part b (milestone 16.4)

Feature 34a, part b. Built 2026-11-25 (sprint 16) by a build helper; not
yet reviewed; browser tests written, not yet run (the conductor runs them).

**What the page now does:** while anything is staged (by the page, Workshop
or a program), every screen shows the orange bar from the approved sketch,
in a browser and in Workshop's panel: "Changes not applied yet · <n>
changes", Review, Apply, Revert. Review lists each change (setting, now,
after, when; a key only as "(new key)", "(removed)" or "(unchanged)"), the
restart line, and the hand-edit line when gateway.toml was changed since.
Apply shows "Applying…", then "Settings applied" (screens read again,
`apply` told to Workshop); a refusal (422, 409, 500, 503) shows in the
review and the edit stays staged; a 412 shows the new review. Revert asks
in the page's own panel, then "Changes reverted." (`revert` told to
Workshop); a 412 there says "The settings changed since you opened this…".
After an apply needing a restart, an amber restart notice with no close
stays until the page is reopened.

**Files:** new `web/src/parts/changes/` (register, controller with its
test, draw, bar.css); `web/src/core/notices.ts` (the restart notice) and
its test; `web/src/parts/notices/` (draws it first); `web/src/services/changes.ts`
(the review is kept while something is staged, for the count) and its
test; `web/tests/changes-bar.spec.ts` (8 browser tests, both modes, two of
them on the real Gateway); `web/dist/` rebuilt; `not-yet-built.txt` (C-8.2
done; S-20.21 now "partly built").

**Left:** S-20.21's staging through `PUT /admin/config` (feature 35) and
the profile switch's restart notice (S-20.22); 16.5 to 16.8.

**After the review (16.4):** a review that cannot be read is not asked
again until something is staged again (no red notice coming back every 5
seconds); a refusal shown in the review goes when the review is read again
for a new staging; Apply clears the old notices first, as the sketch does;
the browser test's key check now covers every attribute, form value, the
console and the call addresses; S-20.2 and S-20.4 lines trimmed.

## Done: 34a part c (milestone 16.5)

Feature 34a, part c. Built 2026-11-26 (sprint 16) by a build helper; not
yet reviewed; browser tests written, not yet run (the conductor runs them).

**What the page now does:** `#/providers` ("Add a model", "← Back" to
Remote, decision 479) shows the cloud model sheet as the approved sketch
draws it: "Loading the cloud model sheet…" (asked every second), no sheet
with the Gateway's message and Refresh, "Refreshing…", a failed Refresh as
a red notice with the sheet kept; "Sheet generated … UTC"; the kind chips
with their counts; the providers (Anthropic hidden, Gemini offered) with
their mark, tier, count, "· stale" and "No models yet"; a provider's panel
(tier, count, live or stale, the stale note, type and family boxes, ticks,
"+<n> snapshots", context and ability chips, "✓ Added" and "✓ Key set" as
in effect). OpenAI, OpenRouter, Mistral, ElevenLabs, Deepgram, Soniox and
Baidu show their real logos (decision 478: copied unchanged into
`dist/icons/providers/`, OpenAI and Baidu on a light tile, Soniox rounded,
none larger than Runvil's mark); every other provider two letters. Nothing
is staged: "＋ Add selected" is shown with its count but disabled, and
Remove is left out until 16.7. A 412 on Revert now says "The settings
changed since you opened this. Look over the changes and choose Revert
again." (decision 477).

**Files:** new `web/src/screens/providers/` (register, controller, view,
logos with their tests, draw, draw-list, draw-panel, providers.css,
panel.css); `web/build.ts` (copies the logos); `web/src/parts/changes/
controller.ts` and its test; `web/src/services/providers.ts` (comments:
the owner's answers) and its test; `web/tests/providers.spec.ts` (4
browser tests, both modes) and `changes-bar.spec.ts` (Revert's words);
`crates/gateway/src/web-tests.rs` (a logo is packed as SVG); `web/dist/`
rebuilt; `not-yet-built.txt` (S-20.19 partly built, S-20.7's
`#/providers` done).

**Left:** the Remote page and its "＋ Add a model" (16.6; until then Back
leads to Remote's address, which opens Local); Connect, "＋ Add selected",
Remove (16.7); the connections list, now on Remote (decision 479).

## Done: 34a part d (milestone 16.6)

Feature 34a, part d. Built 2026-11-26 (sprint 16) by a build helper; not
yet reviewed; browser tests written, not yet run (the conductor runs them).

**What the page now does:** `#/remote` ("Remote", ☁ in the rail; the rail
is now Local, Remote, Settings; Profiles and Logs come with 35 and 28)
shows, as the approved sketch version 2 draws it (decision 480): "＋ Add
a model" (opens `#/providers`, whose "← Back" returns here, Remote lit
meanwhile); the kind filters with their counts; "<n> connections · <m>
models"; each connection in effect as a heading row, by name (mark, name,
kind, address, key chip "Key set", "No key" or "Enter again") with its
models under it (mark, name cut at 30 characters with the whole on hover,
"<connection> · key set", "<n>K ctx"); "No connections yet." when empty.
The panel shows the chosen model (name, context, "Vision", kind, "API",
the provider's name for it; the first model shown until one is chosen) or
the chosen connection (address, key chip and hint, its models "<name> ←
<provider's name>"). Logos and two-letter marks as 16.5. Both lists are
asked every 5 seconds while showing and at once after Apply or Revert
(decision 454). No "＋ Add API key" (35) and no Remove (16.7).

**Files:** new `web/src/screens/remote/` (register, controller, view with
their tests, draw, draw-list, draw-panel, remote.css); the marks are now
shared from `web/src/core/logos.ts` and `core/mark.ts` + `mark.css` (one
screen may not import another), `screens/providers/logos.ts` re-exports
them for its test; `screens/providers/` draw-list, draw-panel, view and
providers.css use them; `web/tests/remote.spec.ts` (2 browser tests, both
modes), `frame.spec.ts` (the rail of three); `web/dist/` rebuilt;
`not-yet-built.txt` (S-20.7, S-20.14, S-20.26).

**Left:** Remove on a connection and connecting (16.7); "＋ Add API key"
(35).

**After the review (16.6):** a model of several connections is listed under
each, with that connection's key; choosing a model remembers the
connection it was clicked under; "No connections yet." shows whenever there
is no connection; the browser test checks a connection's id, address and
hint are shown as text.

## Done: 34a part e (milestone 16.7)

Feature 34a, part e. Built 2026-11-26 (sprint 16) by a build helper; not
yet reviewed; browser tests written, not yet run (the conductor runs them).

**What the page now does:** on Add a model, Remote, "＋ Add selected" for
a provider not connected opens the key box in place of the models ("<name>
API key", the box, Connect, Cancel, the spec's note). The box is a plain
text box with its characters masked and autofill off; the page has no
password field (decision 483). Connect with an empty box says "Enter a key
to connect."; otherwise it stages `POST /admin/endpoints/{id}` with the
address, the key and the ticked models, the key only in the call's body.
Staged: the box closes, the ticks clear, the orange bar counts it; "✓ Key
set" and "✓ Added" come only after Apply. A provider already connected or
staged gets only its models (decision 452). The box is cleared on every
answer and on Cancel, and keeps the typed key only on a 412, with "The
settings changed since you opened this…" under it. Refusals show under the
key box when it is open, else as a red notice (decision 455). A provider
with no OpenAI-style address gets "<name> has no OpenAI-compatible
endpoint" at once in its panel, as the approved sketch draws it (the
conductor's OK). "Remove" beside "✓ Key set", and on a connection's panel
on the Remote page, asks first in the panel ("Remove <name>? Its key and
its <n> models are removed when you apply the changes."), then stages
`DELETE /admin/endpoints/{id}`; a refusal or a 412 is a red notice. One
staging at a time.

**Files:** `web/src/services/providers.ts` (the key box's words, Remove's
question, when Remove is offered) and its test; `web/src/screens/providers/`
controller, view, draw, draw-panel, panel.css, register (comment), new
`draw-key.ts`, with the controller and view tests; `web/src/screens/remote/`
controller, view, draw, draw-panel, remote.css, with their tests;
`web/tests/connect.spec.ts` (4 browser tests, both modes), `remote.spec.ts`
(Remove on the panel), `providers.spec.ts` (comments); `web/dist/` rebuilt;
`not-yet-built.txt` (S-16.32, S-20.19, S-20.20, S-20.26, S-20.29).

**Left:** the connections' list part of Settings > Endpoints, now on Remote
(16.8); the Secrets key boxes (S-20.23, feature 35); a key as `${NAME}`
(closed by decision 477, question 6).

**After the review and the browser run (16.7):** the failing Remote test
answered every admin route itself, so the title bar's own reads got a "not
faked" red notice; it now answers only its own routes (a test bug). Fixed
test-first: a staging is given back only once the changes bar has read the
review, so a quick second "＋ Add selected" sees the staged provider; when
something is staged but its review is not read yet, Add reads it before
deciding; the Remote page hides Remove once a connection's removal is
staged; a call that throws still ends the staging and empties the key box.
The browser test now also checks the key is in no text or attribute while
the call is in flight and after a 412, and that Review shows "(new key)".
Files added to: `web/src/services/changes.ts` (`stagedOf`, the staged
connections shared by both screens) and `endpoints.ts`, with their tests.

## Done: 34a part f (milestone 16.8)

Feature 34a, part f. Built 2026-11-26 (sprint 16) by a build helper;
reviewed; the conductor's browser run passed (1 of 1). No change to the Gateway or the page: the connections list was
already on the Remote page (16.6, 16.7; decision 479).

**What is now tested end to end:** with the real Gateway and a fake
OpenAI-style provider on this computer, the browser test opens the page,
clicks Remote in the left menu, "＋ Add a model", the provider "Fake AI"
(from the cloud model sheet, which the fake provider serves to the
Gateway), ticks its model, types a test key, clicks Connect, then Apply in
the orange bar. It then checks "Settings applied", "✓ Key set", "✓ Added",
the model on the Remote page "fakeai · key set", the model in the
Gateway's `/v1/models`, a chat to it answered by the fake provider, the
fake provider getting the typed key, and the key nowhere else (not in the
page, an address, the console or the browser's storage).

**The conductor's OK (2026-11-26):** S-16.24 refuses an address on this
computer sent by the page unless that connection's address is already in
gateway.toml, written by hand. So the test harness writes the fake
provider's address (no key, no models) into the test Gateway's
gateway.toml once it is live, as an owner writes a local server's by hand.
The Gateway does not read the file again by itself, so the page still sees
the provider as not connected and asks for its key. (Checked by hand
without a browser: connect with the key, Apply, `/v1/models` and the chat
all work, and the test folder is removed afterwards.)

**Files:** `crates/gateway-conformance/src/bin/browser-gateway.rs`
(`--fake-provider`: starts the fake provider in the test folder, points
the Gateway's sheet at it, writes the address by hand, stops it before the
folder is removed; 2 new unit tests); `web/tests/harness/gateway.ts` (the
option, the fake provider's address and folder, its recorded requests),
`fixtures.ts` (`providerGateway`), `global-setup.ts` (builds the fake
provider first); new `web/tests/connect-end-to-end.spec.ts` (1 browser
test); "How you try it (after 16.8)" rewritten for the page as built.

**Left:** the release build for the owner to try, and sending the owner
the steps (the conductor).

**After the review (16.8):** the test folder is removed even when the fake
provider fails to start (it already was, by the folder's own clean-up;
now done in the open); after Apply the browser test also checks the typed
key is in none of the Gateway's files in plain text (only the fake
provider's own record of what it got holds it; the Gateway's instance
lock, held locked while it runs, is the one file not read) and is not
shown by `GET /admin/config`; the two harness unit tests lost their spec-ID
prefixes (they check the harness, not the Gateway); long comment lines
wrapped. Files added to: `web/tests/harness/gateway.ts` (`filesHolding`).
