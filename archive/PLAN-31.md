# Plan for feature 31: Web search

Sprint 16, milestones 16.25 to 16.29 (draft by the plan helper, 2026-11-26;
not yet accepted). All behind the scenes: no screen, no sketch. Ends with a
release build in which a program (the Harness client, or Workshop where it
searches) gets web results through the Gateway with your Brave Search key
(see "How you try it").

## In short (for the owner)

Programs like the Harness client ask the Gateway to search the web
(`POST /v1/tools/web_search`). The Gateway passes the question to Brave
Search with your Brave key, cleans up the results (removes formatting and
tracking bits from links, drops broken links, keeps at most 2 results per
site) and sends them back. Without a `[tools.web_search]` section in
gateway.toml the route answers "not set up" (404), as Workshop expects.
Your Brave key is used only for Brave, is never logged and never shown.
A search that takes longer than 25 seconds is given up, so the program
always gets an answer within its 30 seconds.

There is nothing new on the page: the key's row comes with Secrets and the
search settings with Settings > Tools (both feature 35;
`sketches/MISSING-FROM-MOCK.md` already says so). So no sketch is needed.

One question needs you first: how many results to ask Brave for (question 1).

## Already built (no work)

- **The settings:** `[tools.web_search]` is read and checked with every
  key, range and message of S-23.8 (`settings/keys.rs`, `rules.rs`,
  `values.rs`); shown in `GET /admin/config` with its defaults and "takes
  effect at apply" words (`view/entries.rs`); readable and changeable
  through `GET`/`PUT /admin/settings/tools.web_search` (E-1.7, 37a); the
  old Gateway's file with this section is accepted (C-12.3).
- **The key:** staged and saved encrypted (S-2.13), shown only as status
  and hint (S-2.12), kept by `"***"` on a round trip and cleared by a
  changed `base_url` (decision 377), refused as a new `${NAME}` (decisions
  406, 477), listed and set through `/admin/secrets` (E-1.14, 16.12).
- **Shared pieces:** the settings in effect, replaced whole at each apply
  (`settings/live.rs`), so a changed search section takes effect at apply
  with nothing more to rebuild; the keyless check (S-3.2,
  `http/trust.rs`) and the cross-site check (S-3.18); the error envelope
  and the passed-on provider errors (S-4.18) used by online chat; the
  10-second connect limit and the redirect rule of online chat
  (`chat/online.rs`); log masking of known keys (`log.rs`, S-3.15); the
  fake online provider with chosen answers and recorded requests
  (`gateway-fakes`); the pinned Harness client in the conformance crate
  (R-32), which includes `GatewaySearch`.
- No new libraries are expected (`reqwest`, `serde_json`, `url` and
  `tokio` are in use).

## What is in your mock, in a sketch, or needs a new sketch

Nothing. Feature 31 adds no screen, menu item or control. The web search
key row (S-20.23) and the Tools section (S-20.25) are feature 35
and get their own sketch check then.

## Scope by spec ID

- **The route:** C-6.1, C-6.2, S-23.9 (all four steps, the 25-second
  limit, every error row), S-23.8 (what is left: the search actually set
  up from the section, taking effect at apply).
- **The key in use:** what is left of S-2.13 and S-2.14 for the web
  search's key (used without a restart; an unreadable saved key counts as
  no key), S-2.27's web search part, S-2.9's "web search rebuilt at
  apply", S-3.15 for the Brave key (never in a log line or an error).
- **Routes and errors it joins:** S-3.2 (web search is one of the keyless
  routes for programs on this computer), S-4.18 (the provider's own errors
  on this route), C-11.2's rows 404 `not_found` and 503
  `upstream_unavailable`.
- **The Harness client:** C-17.1's `GatewaySearch` part and R-31's search
  part (the real client against the real Gateway with a fake search
  provider behind it), C-16.2 for the search reply.
- **Required in every feature (R-7, D-108):** the cross-site check on the
  new route (S-3.18, tested); no settings file is written by this feature
  (S-2.33 already covers the section's writes); the time limits: the
  25-second limit on the Brave call (S-23.9, the section's own), the
  10-second connect limit inside it (decision 489), and a cap on how much
  of Brave's answer is read (decision 490). S-8.5 and S-8.6 apply to
  relayed model replies, not to this route, whose own limit S-23.9 sets.
- **Docs (38a):** the route's description and example in
  `docs/openapi.json` (`cargo xtask docs`), and the page's generated route
  list.

**Not in 31:** the Secrets page's web search row and Settings > Tools
(S-20.23, S-20.25: feature 35); `GET /admin/capabilities`'s
`features.web_search` (E-1.20, built with that route); the old-bug list
has no web search bug (ISSUES-SURVEY.md). Their lines stay in
not-yet-built.txt.

## The milestones, in build order

Each is built test-first (tests named by spec ID, for example
`s23_9_count_held_to_max_count`), with inside tests and, where the
behaviour is visible from outside, outside tests in `gateway-conformance`
that start the built Gateway and use a fake search provider only. No test
ever calls the real Brave. No browser tests (no page change).

Code placement (decision 487): no new code area. The search goes under
`chat` (beside the online relay whose limits and error rules it shares),
as `chat/web_search.rs` with `chat/web_search/` parts; its settings in
effect in a new `settings/web_search.rs` (settings.rs is at 481 lines).

### 16.25, feature 31 (a): the settings in effect and the request checks
Behind the scenes; no route yet.
- The settings in effect carry the search when the section is there: the
  provider, `base_url`, the counts, the defaults, `strip_tracking`, and
  the key in effect (S-2.2: the file's literal or `${NAME}`, else the
  saved key; an empty or unreadable one counts as none), read again at
  each apply (S-2.9, S-2.13, S-2.14). The key joins the log masking
  (S-3.15).
- S-23.9 step 1 as plain rules with unit tests: unknown fields refused;
  `query` trimmed, 1 to 512 characters; `freshness`, `safesearch`,
  `country`, `search_lang`, `include_domains`, `exclude_domains` (decision
  491); each refusal's message starting `web_search: `.
- Step 2: `count` defaulting and held to 1 to `max_count` (decision 492);
  the defaults for `freshness` and `safesearch`; Brave's own `count` as
  question 1 decides.

### 16.26, feature 31 (b): reading Brave's answer and cleaning the results
Behind the scenes; plain rules with unit tests.
- Brave's answer read field by field (decision 493): a bad result never
  breaks the list; an answer that is not Brave's JSON is a
  `upstream_protocol` failure.
- Step 4 in the spec's order: markup removed, spaces collapsed, character
  references decoded (decision 494), cut to 512 / 4,096 / 8 × 1,024 / 64
  characters; tracking parameters removed with `strip_tracking`;
  `site_name` filled in (decision 495); links that are not `http`/`https`
  or longer than 2,048 characters dropped; `include_domains` and
  `exclude_domains` matching the domain or its subdomains; at most
  `max_per_host` per site (decision 496); up to `count` results.
- The reply's shape (C-6.1): `query` (trimmed), `results` with `title`,
  `url`, `description`, `extra_snippets` always, `age` and `site_name`
  only when there is one.

### 16.27, feature 31 (c): the route, with its time limit
- The fake search provider: the fake online provider also answers
  `GET <any>/web/search` in Brave's shape with chosen results, records each
  request with its headers and query, and refuses a `count` above 20 as
  Brave does (plus the existing chosen answers for errors and delays).
- `POST /v1/tools/web_search`: 404 `not_found` with no section (C-6.2);
  the request checks of 16.25 (400 `malformed_request`); 503
  `upstream_unavailable` with no key; otherwise one call to
  `<base_url>/web/search` with the key only in `X-Subscription-Token` and
  Brave's parameters, given up after 25 seconds (502 `upstream_transport`),
  connecting within 10 seconds; the cleaned reply.
- Keyless from this computer (S-3.2), refused from another website
  (S-3.18), with the key from anywhere the listener admits; a changed
  section or key takes effect at the next apply, no restart.
- The route's description and example in the docs; route table test.
- Outside tests: the C-6.2 test idea (`query: "   "` gives 400), the 404,
  the 503, a search answered by the fake, the key received by the fake and
  nowhere else (no answer, log line or file holds it in plain text).

### 16.28, feature 31 (d): when Brave fails
- Brave's own error answer: its status and message as S-4.18 says (429
  `upstream_rate_limited`, other 4xx `upstream_client_error`, 5xx
  `upstream_error`), the message starting `web_search: ` and cut at 4,096
  characters, any copy of the key in it hidden (S-3.15).
- Can't connect, cut off mid-answer, too slow: 502 `upstream_transport`;
  not Brave's JSON, or larger than the cap: 502 `upstream_protocol`.
- Redirects follow online chat's rule (decision 489): the key never goes
  to another place.
- A caller that goes away stops the Brave call.
- Inside and outside tests for each row, with the fake provider's chosen
  answers and delays.

### 16.29, feature 31 (e): the Harness client, and the build to try
- Conformance tests that drive the real `GatewaySearch` (pinned client,
  pointed at the test Gateway explicitly, C-1.6) against the Gateway with
  the fake search provider: a search with every option, results compared
  field by field; the 400, 404 and 503 seen as the client's backend error
  with status and body; the scenarios of the client's own search tests a
  correct Gateway can produce (R-31, C-17.1).
- not-yet-built.txt: C-6.1, C-6.2, S-23.8, S-23.9 go; S-2.9, S-2.13,
  S-2.14, S-2.27, S-3.2, S-3.15, S-4.18, C-11.2 and C-17.1 lines lose
  their web search parts.
- The release build for you to try.

## Decisions proposed (numbered after decision 486)

487. **No new code area:** the search goes under `chat` (it shares online
     chat's limits, redirect rule and error rules), its settings under
     `settings`, the fake in `gateway-fakes`, as decision 435 did for the
     online code. A separate area can be the owner's later call.
488. **The 422 for a web search key with no `[tools.web_search]` section
     stays as 16.12 built it** (no change in 31). The section needs its
     `provider`, so a key alone cannot switch the search on, and S-2.6
     shows a saved search key only inside its section, so a key staged
     without one would be lost at the next write. The check already looks
     at the staged settings, so staging the section first (by hand, by
     `PUT /admin/settings/tools.web_search`, which can carry the key too,
     or later on Settings > Tools) then the key works.
489. **The Brave call connects within 10 seconds** (inside the 25), as
     every other outside call does, and follows redirects by online chat's
     rule: the key is sent only to `base_url`'s own place.
490. **At most 8 MiB of Brave's answer is read;** more is 502
     `upstream_protocol` ("web_search: the answer is larger than 8 MiB").
     Easy to change.
491. **What the request checks accept:** `country` two ASCII letters,
     `search_lang` two or three ASCII letters, passed to Brave as sent; a
     domain is lower- or upper-case letters, digits and hyphens in labels
     of 1 to 63 (not starting or ending with a hyphen), at least two
     labels, at most 253 characters, with no scheme, port, path or
     trailing dot; a field sent as `null` counts as left out. Easy to
     change.
492. **`count` must be a JSON number;** its whole part is held to 1 to
     `max_count` (so 0 and negatives give 1); anything else is 400
     (`web_search: count must be a number`).
493. **Brave's answer:** a JSON object is Brave's; no `web` or no
     `web.results` means no results; anything that is not a JSON object is
     502 `upstream_protocol`. A result with no `url` text is dropped.
494. **Character references:** numeric ones (`&#39;`, `&#x27;`) and the
     common named ones (`&amp; &lt; &gt; &quot; &apos; &nbsp;` and the
     typographic quotes, dashes and `&hellip;`) are decoded; an unknown
     name is left as written. No new library. Lengths count characters,
     not bytes.
495. **`site_name`:** Brave's own site name for the result when it gives
     one, else the link's host. (Depends on question 2.)
496. **"Per site" means per host, compared without case** (`www.a.com`
     and `a.com` are two sites). Easy to change.

## Questions for the owner

1. **How many results to ask Brave for.** The spec asks Brave for three
   times the results wanted, up to `max_count`, so the clean-up still
   leaves enough; `max_count` may be set up to 255. But Brave refuses any
   search asking for more than 20. With the default settings (10 wanted,
   `max_count` 20) Brave is asked for 20 and all is well; only if you
   raise `max_count` above 20 would searches start failing with Brave's
   error. Options: (a) never ask Brave for more than 20, so searches
   always work and give at most 20 results; (b) follow the spec word for
   word, so Brave's refusal reaches the program; (c) refuse a `max_count`
   above 20 in the settings (changes the spec's range). Recommend: (a),
   and the spec side is told (a new SPEC-QUESTIONS.md row).
2. **May the builder read Brave's public API documentation pages** (the
   web search page the spec links in S-23.9, and its response and error
   description pages), to get the names of the fields in Brave's answer
   and its error body? The spec names Brave's query parameters but not
   its answer's fields, and that page is not on CLAUDE.md's reading list.
   Recommend: yes, only those documentation pages, no code from anywhere.

## Things to watch (nothing to build; the spec settles them)

- **The reply's size:** the Harness client accepts at most 256 KiB. With
  20 results each at the spec's longest (512 + 4,096 + 8 × 1,024 + a
  2,048-character link) the reply could pass that. Real Brave results are
  far shorter; noted for the spec side.
- **Languages:** Brave also knows `search_lang` values like `pt-br` and
  `zh-hans`; the spec's "two or three letters" refuses them with a 400.
- **Keyless use:** any program on this computer may search without the
  Gateway's key (S-3.2, your decision 4), so it spends your Brave quota.
  Brave's free plan allows about one search a second; more come back as
  429 `upstream_rate_limited`.
- **A changed `base_url` clears the saved Brave key** unless a new key is
  sent with it (decision 377).
- **An old Gateway's file** with a working `[tools.web_search]` section
  and key starts searching as soon as this build is swapped in.

## Later list (proposed for LATER.md)

- Passing Brave's `Retry-After` on with a 429 (S-23.9 does not say so).
- Setting the web search key with no section creating the section
  (`provider = "brave"`) instead of the 422.
- Other search providers, more pages of results, caching results.

## How you try it (after 16.29, with Notepad)

**What you need:** your own Brave Search API key. You get it yourself
from Brave by signing up for their Search API. It is a line of letters and
numbers, often starting with `BSA`.

**Why Notepad:** the Settings page has no web search screen yet; that
screen comes with feature 35. So for now you turn web search on by adding
three lines to the Gateway's settings file. This is the only step that
uses Notepad.

1. Right-click the Runvil tray icon and choose Quit, to stop the Gateway.
   Then double-click `SWAP-IN-NEW-GATEWAY.cmd`, as before.
2. Make a safe copy of your settings file first: copy
   `%USERPROFILE%\.runvil\gateway.toml` (paste that into File Explorer's
   address bar to find the folder) to your desktop.
3. Open `gateway.toml` in Notepad. First use Edit > Find to look for
   `[tools.web_search]`: if it is already there, change the lines under it
   instead of adding new ones (the same heading twice breaks the file).
   Otherwise, at the very end, add these three lines,
   putting your own key between the quotes in place of `BSA...`:
   ```
   [tools.web_search]
   provider = "brave"
   api_key = "BSA..."
   ```
   Save and close Notepad.
4. Start Workshop as usual; it starts the Gateway, which now reads the
   three lines.
5. In Workshop's chat, ask about something recent, for example "Search the
   web for this week's news about Rust and tell me the top three links."

**Not confirmed: the Workshop part.** Workshop's code shows that its chat
offers the model a set of web tools, and that any search it makes goes
through the Gateway. It has no on/off switch of its own. What could not be
confirmed is how the page shows a search, and whether the model you choose
will decide to search at all; some models use tools better than others. If
the answer has no links from the web, that may be the model, not the
Gateway.

**The results now have titles and descriptions** (cleaned of formatting),
with their links and site names. Two things are still missing: how old a
result is, and Brave's own name for the site (the site name shown is the
link's address, such as `www.rust-lang.org`). The one Brave page the spec
links doesn't name those two fields, so they wait for your answer. Extra
snippets are read too, but Brave only sends them when asked, and the spec
doesn't ask (also waiting for you).

**Only `https://` for Brave's address:** if you ever change `base_url`
under `[tools.web_search]`, it must start with `https://` (plain `http://`
is allowed only for a test server on this same computer), so your Brave
key is never sent unencrypted. Otherwise the Gateway refuses the setting
and says so.

**If something goes wrong:** open `%USERPROFILE%\.runvil\logs\gateway.log`
in Notepad and look at the last lines; they say what failed. Your Brave key
is never written there.

**To undo:** put your safe copy of `gateway.toml` back, or double-click
`SWITCH-BACK-GATEWAY.cmd`.

Your key sits in plain text in `gateway.toml` until feature 35 adds the
Secrets screen, where you will enter it on the page and it is kept
encrypted.

## Done: 31 part (milestone 16.25)

**What the Gateway now does (behind the scenes; no route yet):**
- With a `[tools.web_search]` section, the settings in effect carry the
  search: Brave, its address (default Brave's, trailing `/` dropped), the
  counts, the default freshness and safe search, `strip_tracking`, and the
  key in effect: the file's (written, or from `${NAME}`), else the key saved
  from the page; an empty or unreadable one counts as none. Worked out at
  start-up and again at each apply, so a changed section or key takes effect
  at apply with no restart. Without the section there is no search.
- The key joins the keys hidden from the log (at start-up and at apply) and
  is never shown when the settings are printed for debugging.
- The request checks of S-23.9 steps 1 and 2 as plain rules: unknown fields,
  `query` (trimmed, 1 to 512 characters), `freshness`, `safesearch`,
  `country`, `search_lang`, the domain lists, `count` (a number, held to 1
  to `max_count`), the defaults; every refusal starts `web_search: `.

**Files:** new `settings/web_search.rs` (+ tests), `chat/web_search.rs`,
`chat/web_search/request.rs` (+ tests); `settings.rs`, `settings/values.rs`
(the freshness rule shared), `settings/apply.rs`, `settings/apply/effects.rs`,
`startup/config_file.rs`, `chat.rs`; tests added to `settings/apply-tests.rs`
and `settings/live-tests.rs`; `not-yet-built.txt` (S-23.8, S-23.9, C-6.2
lines say what is left).

**Left:** 16.26 to 16.29 as planned; Brave's own `count` waits for
question 1. No outside test yet: nothing is visible from outside until the
route (16.27).

## Done: 31 part (milestone 16.26)

**What the Gateway now does (behind the scenes; no route yet):**
- Reads Brave's answer one field at a time (decision 493). A JSON object
  is Brave's answer; no `web` or no `web.results` list means no results; a
  result with no `url` text is dropped and the rest are kept; anything else
  (not JSON, or JSON that is not an object) is 502 `upstream_protocol`,
  "web_search: the answer is not the provider's JSON".
- **Not read yet:** each result's title, description, age, extra snippets
  and Brave's own site name. The spec does not name Brave's fields for
  them, so they are not guessed: they sit in one marked function
  (`unnamed_fields` in `answer.rs`) that waits for owner question 2 and
  for now reads nothing, so the title and description come back empty and
  `site_name` is the link's host.
- Cleans the results in S-23.9 step 4's order: markup removed, spaces
  collapsed, character references decoded (decision 494), text cut to
  512 / 4,096 / 8 × 1,024 / 64 characters with no mark added; tracking
  parameters removed with `strip_tracking`; `site_name` the provider's
  own, else the link's host (decision 495); links that are not
  `http`/`https` or are longer than 2,048 characters dropped;
  `include_domains` and `exclude_domains` matching the domain or its
  subdomains; at most `max_per_host` per host, without case (decision
  496); up to `count` results.
- Builds C-6.1's reply: `query` and `results`, each with `title`, `url`,
  `description` and `extra_snippets` always, and `age` and `site_name` only
  when not empty. The link is trimmed and otherwise returned as Brave wrote
  it (apart from tracking parameters); it is only parsed to check it.

**Accepted decisions taken (the four proposals of 16.26):** text cut with
no "…"; `age` and `site_name` left out when empty after cleaning; the
first 8 snippet items that are text kept; the link checked by parsing but
returned as given.

**Files:** new `chat/web_search/answer.rs`, `clean.rs`, `text.rs`, each
with its `-tests.rs`; `chat/web_search.rs`; `not-yet-built.txt` (S-23.9
and C-6.1 lines say what is left).

**Review fixes:** a long run of unclosed `<` is cleaned in one pass
(no slow-down on a huge field); a numeric reference to a control
character (tab and newline too) is left as written; a host's trailing `.`
is dropped before the domain lists and the per-site count
(`example.com.` is `example.com`); tests pin that a link's user
information and port are not part of its host, and that fields that are
not text never drop a result.

**Left:** Brave's five field names (owner question 2); 16.27 to 16.29 as
planned.

## Done: 31 part (milestone 16.27)

**What the Gateway now does:**
- Answers `POST /v1/tools/web_search`. Without a `[tools.web_search]`
  section: 404 `not_found` ("web_search: web search is not set up: add a
  [tools.web_search] section to gateway.toml"). A bad request, or a body
  that is not JSON: 400 `malformed_request`, message starting
  `web_search: `. No key in effect: 503 `upstream_unavailable`.
  Otherwise it asks the provider once, `GET <base_url>/web/search`, with
  the key only in `X-Subscription-Token` (marked sensitive) and Brave's
  `q`, `count`, `freshness`, `safesearch`, `country`, `search_lang`, and
  gives back the cleaned results of 16.26.
- **Owner question 1 (not answered yet):** the provider is never asked for
  more than 20 results (the recommended answer). This is one marked value,
  `PROVIDER_MOST` in `chat/web_search/ask.rs`; change it there if the
  answer differs.
- Time limits: the whole call is given up after 25 seconds (502
  `upstream_transport`), connecting within 10 seconds (decision 489); at
  most 8 MiB of the answer is read (decision 490, 502 `upstream_protocol`
  beyond). Error messages never hold the key or the address asked.
- A program on this computer may search without the Gateway's key (S-3.2);
  a request from another website is refused (S-3.18); the key works from
  anywhere the listener admits.
- The search in effect is set at start-up and replaced at each apply: a
  section or key added, changed or removed takes effect at the next apply,
  no restart.
- The route is in `docs/openapi.json` (new section "Live transcription and
  web search") and the page's generated route list.
- The fake online provider answers `GET <any>/web/search` in Brave's shape
  with the results a test chooses (any JSON, so no Brave field name is
  guessed), records each request, and refuses a `count` above 20 with 422.

**Accepted decisions taken:** the 404's wording; "web_search: the body is
not valid JSON" for a body that is not JSON; the fake's 422 (its status and
body wait for question 2).

**For now, until 16.28:** Brave's error answer keeps its status and S-4.18's
code but its message is only "web_search: the search provider answered
<status>"; a redirect is not followed (502 `upstream_transport`).

**Files:** new `chat/web_search/ask.rs`, `route.rs`, `routes.rs` (each with
tests), `chat/web_search/examples/`; `chat/web_search.rs` (the search in
effect), `chat.rs`, `startup.rs`, `settings/apply/effects.rs`,
`http/registry/operation.rs` (the new docs section); the `dead_code`
marks gone from `answer.rs`, `clean.rs`, `request.rs`, `text.rs`;
`http-routes-tests.rs`, `http-keyless-tests.rs`; fake:
`gateway-fakes/src/provider.rs`, new `provider/search.rs` and
`tests/provider_search.rs`; outside: new
`gateway-conformance/tests/web_search.rs`, `tests/access.rs`;
`docs/openapi.json`, `web/src/types`; `not-yet-built.txt` (S-2.13,
S-2.14 and S-23.8 lines gone; S-2.9, S-2.27, S-3.2, S-4.18, S-23.9, C-6.1,
C-6.2, C-11.2 shortened).

**Left:** 16.28 (the provider's errors and messages, redirects, a caller
going away, the failures' outside tests); 16.29 (the real `GatewaySearch`,
the build to try); Brave's five field names (owner question 2).

## Done: 31 part (milestone 16.28)

**What the Gateway now does when the search provider fails:**
- Brave's own error answer keeps its status, with S-4.18's type and code
  (429 `upstream_rate_limited`, 401 and 403 `authentication_error`, other
  4xx `upstream_client_error`, 5xx `upstream_error`). The message is
  `web_search: ` plus S-4.18's message: the body's `error.message` when it
  is JSON with one, else the body's text, else (an empty body) "the search
  provider answered <status>". Every copy of the key in it becomes
  `<redacted>` before the cut: as written, JSON-escaped, and
  percent-encoded (upper- or lowercase hex), and a start of the key of 4
  or more characters where the body read was cut. Then line breaks become
  spaces, and the whole message is cut at 4,096 characters. A copy of the
  key changed in other ways (base64, another letter case) is not
  recognized, an accepted limit.
- **Brave's own error field names:** S-4.18 itself names `error.message`,
  so nothing is guessed. If owner question 2 shows that Brave puts its
  message in another field, that one field is read in `provider_message`
  (`chat/web_search/failure.rs`). Until then a Brave error without
  `error.message` reaches the program as its body's text.
- Can't connect, an answer that breaks off, too slow (25 seconds), a
  redirect not followed, or more than 20 redirects: 502
  `upstream_transport`. Not Brave's JSON, an answer over 8 MiB (stopped as
  it streams in, not after it ends), or a redirect with no address to
  follow (300, 304, or no `Location`): 502 `upstream_protocol`. No message
  holds the key or the address asked.
- Redirects follow online chat's rule (decision 489): the key goes only to
  `base_url`'s own place, and once a redirect leaves it, the key is not
  sent again for that search. A redirect to a forbidden address, or to
  another server on this computer or the home network, is not followed.
- A key that a header can't carry (one with a control character) gives
  503 `upstream_unavailable`, and nothing is sent.
- A caller that goes away stops the call to Brave (tested inside).

**Accepted decisions taken (the four proposals of 16.28):** a 3xx that
can't be followed gives 502 `upstream_protocol`; a refused redirect gives
`upstream_transport` (S-23.9 has no `upstream_connect`); the 4,096 cut
includes `web_search: `; the body text comes before the status message
(S-4.18).

**Files:** new `chat/web_search/failure.rs` (+ `failure-tests.rs`) and
`ask-failure-tests.rs`; `chat/web_search/ask.rs` (redirects, the new
failures), `chat/web_search.rs` (module notes); fake:
`gateway-fakes/src/provider/search.rs` (new `oversized` and `breaks_off`
answers), `tests/provider_search.rs`; outside: the conformance file
`web_search.rs` split, within its area, into `web_search/setup.rs`,
`answers.rs` (the 16.27 tests, unchanged) and a new `failures.rs`;
`not-yet-built.txt` (S-4.18, S-23.9 and C-6.2 shortened).

**Left:** 16.29 (the real `GatewaySearch`, the build to try); Brave's five
result field names (owner question 2). The 25-second limit has no outside
test (it would take 25 seconds); the inside test covers it with a short
limit.

## Done: 31 part (milestone 16.29)

**What the Gateway now does:** nothing new inside; this milestone proves it
from outside with Runvil's own search client. Six new outside tests start
the built Gateway with the fake search provider behind it (never the real
Brave) and search through the Harness client's real `GatewaySearch`
(pinned commit `1664eaf`, pointed at the test Gateway directly):
- a search with every option comes back cleaned (trimmed query, tracking
  removed, the domain lists, at most 2 per site, cut to the count), and
  the provider got Brave's parameters with the Brave key only;
- a search with no options gets the Gateway's own defaults;
- a blank query (400), no web search section (404), no key (503), Brave's
  own errors (429, 500, with its key hidden) and an unreachable provider
  (502) all reach the client as its backend error with the Gateway's status
  and body, word for word; a long message is cut by the client to its own
  limit.

**Accepted decisions taken:** `plugin-web` (BSL-1.0, the same pinned
commit, already in the tree through the client) is a test-only library of
the conformance crate, since the client searches only through its
`SearchProvider` trait; C-16.2's line is left as it is.

**Files:** new `crates/gateway-conformance/tests/web_search/harness.rs`;
`tests/web_search.rs`, `Cargo.toml`, `README.md` of the conformance crate;
`Cargo.lock` (one line); `not-yet-built.txt` (C-6.2 gone; C-6.1 and C-17.1
shortened); "How you try it" above, rewritten.

**Left for feature 31:** owner question 1 (the Gateway asks Brave for at
most 20 for now); owner question 2 (Brave's five result field names, so
titles, descriptions, ages, extra snippets and Brave's site names: S-23.9
and C-6.1 stay partly built); the release build for you to try; the
Workshop steps of "How you try it" are not confirmed.

## Done: 31 part (milestone 16.38)

**The Brave page read (decision 512 item 2):** only the one page the spec
links (S-23.9),
https://api-dashboard.search.brave.com/app/documentation/web-search/query,
only for field names. Each item of `web.results` there has `title`, `url`,
`description` and `extra_snippets` (a list of text). The page names **no
age field and no site name of Brave's own**, and says nothing about the
error body. It also says extra snippets come only when the call adds
`extra_snippets=true`, which S-23.9 step 3 does not list. No other page
was read.

**What the Gateway now does:**
- Reads each result's `title`, `description` and `extra_snippets` (the
  items that are text) and cleans them by 16.26's rules: markup removed,
  spaces collapsed, references decoded, cut to 512 / 4,096 / 8 × 1,024
  characters. A field that is not text reads as none and never drops the
  result.
- **Not read:** the age and Brave's own site name, since the linked page
  names neither (not guessed). `age` stays out of the reply and
  `site_name` is the link's host. The Gateway does not send
  `extra_snippets=true`, so real Brave sends no snippets yet. Both are
  questions for the owner.
- Decision 512 item 9: a `tools.web_search.base_url` with plain `http://`
  is refused unless its host is on this computer (`localhost`, 127.0.0.0/8
  or `::1`, also written as IPv6), with "tools.web_search.base_url must be
  an https:// address unless it is on this computer (localhost, 127.x.x.x
  or ::1), so the key is never sent unencrypted". This holds at start-up
  (the Gateway does not start; the log says why) and for staged changes
  (422). Names ending `.localhost`, private addresses and `0.0.0.0` count
  as off this computer. The fake on `http://127.0.0.1` still works.

**Files:** `chat/web_search/answer.rs` (+ tests), `route-tests.rs`;
`settings/values.rs`, `settings/web_search-tests.rs`; fake:
`gateway-fakes/src/provider/search.rs` (new `brave_result`),
`provider.rs`, `tests/provider_search.rs`; outside: `web_search/answers.rs`,
`harness.rs`, new `web_search/plain_http.rs`, `tests/web_search.rs`;
`not-yet-built.txt` (S-23.9 and C-6.1 shrink to the age and site name).

**Left for feature 31:** the age and Brave's site name (the owner may allow
reading Brave's response-objects page); whether to ask Brave for
`extra_snippets=true`; the release build for the owner to try; the
Workshop steps of "How you try it" are not confirmed.

## Done: the two web search leftovers (milestone 19.15)

**Brave pages opened (decision 531; only field names taken, nothing else
used):**
- https://api-dashboard.search.brave.com/app/documentation/web-search/query
  (the page S-23.9 links), only to look for a link to the result fields;
  it has none.
- https://api-dashboard.search.brave.com/app/documentation/web-search/responses,
  which shows only an example with `title`, `url`, `description` and
  `extra_snippets`, no age or site name.
- https://api-dashboard.search.brave.com/api-reference/web/search/get,
  Brave's web search API reference, the page describing each web result's
  fields: a result's age is `age` (text, "2 days ago") and its site name is
  `profile.name` ("The name of the profile").

**What the Gateway now does:**
- Reads each result's `age` and Brave's own site name `profile.name` (text
  only; anything else reads as none). Step 4 cleans them as before: `age`
  cut to 64 characters and left out when empty; `site_name` is Brave's when
  given, else the link's host (decision 495). `page_age`,
  `profile.long_name` and `meta_url` are not read (proposed and accepted).
- Asks Brave with `extra_snippets=true` on every search (decision 531 (3),
  SPEC-QUESTIONS.md row 55), so real Brave now sends extra snippets.
- The fake Brave, like Brave, sends `extra_snippets` only when asked with
  `extra_snippets=true`.

**Files:** `chat/web_search/answer.rs`, `ask.rs` (+ `answer-tests.rs`,
`ask-tests.rs`, `route-tests.rs`); fake: `gateway-fakes/src/provider/search.rs`,
`tests/provider_search.rs`; outside: `web_search/answers.rs`, `harness.rs`;
`not-yet-built.txt` (S-23.9 and C-6.1 gone).

**Left for feature 31:** the release build for the owner to try; the
Workshop steps of "How you try it" are not confirmed.
