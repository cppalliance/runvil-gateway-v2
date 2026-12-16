# What to steal: a check against our Gateway

Written 2026-11-19 by a helper, for the owner. Report only: no code was
changed.

**Read:** three reports in the public `cppalliance/tools-public` repo,
folder `exhibits/what-to-steal`, and nothing else from it:
`compare-ui-stack-human-idioms.md` (the UI-stack report),
`compare-spa-crate-server-idioms.md` (the single-crate SPA servers report)
and `compare-server-delivery-human-idioms.md` (the server-delivered UI
report). They review Workshop's server and page, not ours, so each lesson
was checked against our own code (`crates/`, `web/`), PLAN-MVP2.md and the
spec. No outside project they mention was opened, and no Workshop code was
read.

## In short

Our Gateway already does most of what these reports ask for. Cross-site
requests are blocked by the rules the spec already gave us; the files
Workshop reads are saved safely; the server is organised by feature under
Vinnie's registry rule; the size limit, the two kinds of error and the
"never crash on bad input" rules are in place and checked. The real gaps
are smaller and specific: the download record is saved the plain way; a
chat reply from a stuck model server has no time limit yet (the spec's
limits for that are on the later list); the page has no way yet to stop its
timers when you leave a screen; and the page's checks stop a test from
reaching a screen's own code, so with the browser tests switched off,
sprint 5's calculations (fit badges, filters) could not be tested at all.
Two lessons clash with the spec and stay out: a blanket time limit on every
request, and refusing any request body that is not marked as JSON. One
lesson clashes with Vinnie's rule (the reports advise against a registry);
Vinnie wins, as already decided. Nothing found would make a later merge of
Workshop's server into the Gateway harder.

## The table

"Needs your OK" means it changes how the code is organised (CLAUDE.md:
that is yours to approve) or adds a library.

| # | Item | Verdict | Work | When | Needs your OK? |
|---|---|---|---|---|---|
| 1 | Block cross-site requests | Holds | Small (tests only) | 5.2 tests; 6.1 path pieces; "JSON only" goes on the later list | No |
| 2 | Save files safely | Partly holds | Small | 6.2 | No |
| 3 | Time limits | Partly holds | Small (HF) / medium (chat) | 6.1 for Hugging Face (spec); chat limits: your call | Your call on timing (spec items already on the later list) |
| 4 | Server organised by feature, Vinnie's rule | Holds | Small (two decisions) | Before 5.2 and before 6.2 | Yes, two naming/placement decisions |
| 5 | TypeScript types made from the Rust types | Doesn't hold | Medium | Later list (with the generated API document, E-2.1) | Yes (a library or a new generated folder) |
| 6 | Front end habits | Partly holds | Small to medium | Clean-up at the start of 5.3; tests next to code before 5.3 | Partly: see section 6 |
| 7 | Guardrails | Holds | Small | Keep doing it; GGUF reader tests in 5.1 | No |
| 8 | Cheap download progress | Mostly holds | Small | 6.2 | No |
| 9 | Streaming edge-case tests | Not needed yet | Small now / medium later | One small test in sprint 5 (optional); the rest later | No |
| + | Later merge of Workshop's server | Nothing makes it harder | None now | — | A merge itself will need your OK then |

---

## 1. Block cross-site requests

**Verdict: holds** for everything the Gateway serves today.

What the reports ask for, and what we have:

- **The "same-site" filter.** The sign-in cookie counts only when the
  browser says the request came from the page itself (`Sec-Fetch-Site`
  `same-origin` or `none`); a request without that header cannot use the
  cookie at all (`crates/gateway/src/auth.rs:86-95`). Programs on this
  computer that come without a key are let in only when the header is not
  `cross-site` or `same-site`, and when any `Origin` they carry is exactly
  the Gateway's own address (`crates/gateway/src/http/trust.rs:48-69`).
  The cookie is also `SameSite=Lax` (`auth.rs:80`).
- **The "DNS rebinding" trick** (a website pretending to be this computer)
  is stopped by the `Host` check on every request (`http/host.rs`,
  `http.rs:88-90`).
- **Allowed origins on WebSocket upgrades.** The Gateway has no WebSocket
  in MVP 2. The first one (live transcription, C-9.1) is a later stage; when
  it comes, it goes through the same access checks, and it should get a
  test that an upgrade from another site is refused. Later list.
- **JSON-only bodies.** Not adopted. The spec never refuses a body for its
  type: C-4.1 only describes what Workshop sends, and Vinnie's admin rules
  (E-1.6) even accept a body with no type at all. Refusing other types
  could break programs that work with Studio today (for example `curl -d`).
  Since the checks above already stop other websites, it would add little.
  **Spec wins: later list**, or a question for the spec side.

**Gaps to close (small, no approval needed):**

- **5.2:** load and unload are the first page routes that change
  something. Add a test for each that the cookie is refused with
  `Sec-Fetch-Site: cross-site` and with no such header (S-3.3 already asks
  for this; the general checks are tested, these routes are not yet).
- **6.1:** the registry hands route pieces such as `{owner}` and `{name}`
  over undecoded (`http/registry.rs:71`). The Hugging Face routes must
  apply S-17.14's rule (a bad owner or name is a 400 `malformed_request`),
  with tests for encoded slashes and `..`.

## 2. Save files safely (temporary file, then rename)

**Verdict: partly holds.**

Already safe:

- `gateway.json`, the file Workshop reads: written to a temporary file,
  synced, then renamed over it, as the contract requires (C-1.3;
  `crates/gateway/src/discovery.rs:170-190`).
- The first-run settings file: written to a temporary file, then linked
  into place only if no file is there (`settings.rs:274-276`).
- A downloaded model file: downloaded as `.part`, checked, then renamed
  (`download/fetch.rs:206-222`).
- The llama.cpp install and its record: built in a staging folder, then
  the whole folder is renamed (`llama/install.rs:172`, `llama/place.rs:175-200`).

Not safe:

- **The download record** (`.runvil-<QUANT>.json`, S-18.6) is written in
  one plain step (`download/record.rs:70`). If the Gateway or the computer
  stops halfway, the record is cut off; the spec then treats it as missing,
  so the model can no longer load without Hugging Face (S-18.7). The spec
  does not demand a safe write here, but it changes nothing you can see.

**Recommendation:** in **6.2**, when the download manager rewrites this
record (it gains the vision file) and adds the `.cancelled` file, use one
shared "temporary file, then rename" helper for both, reusing the one
`gateway.json` already has. Small; no approval needed.

Later list: the record of running model servers (S-1.15) must be written
this way when it is built (the spec says so); sweeping away temporary files
left by a crash (the reports' "orphan sweep") is not in the spec.

## 3. Time limits on requests and on calls to other servers

**Verdict: partly holds.**

Calls to other servers that already have limits:

- the model server: 5 s to connect (`chat.rs:43,66`), 2 s per health check
  (`llama/server.rs:30-32`), and the load limits that follow progress
  (S-1.11, built);
- GitHub: 30 s to connect, 60 s between reads (`llama/github.rs:25-28`);
- Hugging Face downloads: 15 s to connect, 60 s between reads
  (`download/hub.rs:21-25`);
- the graphics-card list: 30 s, and `/admin/system` waits at most 6 s for
  it (`system/cards.rs:18`, `system.rs:38`).

The gap: **a chat reply has no limit once the model server has answered
the connection.** If the model server hangs, the Gateway keeps sending
"keep-alive" lines every 5 seconds, so Workshop never gives up either. The
spec already has the answer: the first-word limit (S-8.5, default 20
minutes) and the stall limit (S-8.6, 2 minutes between pieces). Both are on
LATER.md (line 128) from MVP 1.

**Recommendations:**

- **6.1 (spec, no question):** Hugging Face search and model pages get the
  spec's 30-second limit for the whole request (S-17.13, S-17.14), with a
  test against the fake Hugging Face that stays silent.
- **Your call:** bring S-8.5 and S-8.6 forward into sprint 5 (medium,
  about one session; they are spec items, not extras), or leave them on
  the later list as now.
- **Not adopted:** the reports' blanket limit on every incoming request
  (for example 30 s). It clashes with the spec: the progress stream never
  ends by itself (C-7.4), a first word may take 20 minutes (S-8.5), and the
  page sets no time limit of its own (S-20.4). Spec wins.

## 4. Server organised by feature, under Vinnie's registry rule

**Verdict: holds.**

- Each part of the Gateway signs up its own routes in its own `routes.rs`
  (for example `chat/routes.rs`, `llama/routes.rs`, `progress/routes.rs`,
  `system/routes.rs`, `web/routes.rs`), collected without any list
  (`http/registry.rs:1-10, 89-91`). The dispatcher names no part, and
  `cargo xtask tidy` checks that.
- **Where the reports disagree with Vinnie, Vinnie wins.** The
  server-delivered UI report says "no registry macros" and prefers each
  feature handing over its own router. Vinnie's rule (PLAN-MVP2.md,
  "Everything registers itself") is the opposite, and stays.
- The reports praise one typed shared state rather than a "service
  locator"; that is what `Gate` is (`http/gate.rs`). Their idea of giving
  each route only the part of the state it uses is not adopted: Vinnie's
  rule gives every route the same signature. Later, if ever.

**Two decisions for you before the work reaches them (code organisation):**

1. **Before 5.2.** PLAN-MVP2.md's code layout says "Load and unload routes
   join the existing `llama` and `http` modules" (line 552). Since 4.1,
   `http` may hold only the checks, the dispatcher and the registry (line
   550, and the architecture check fails otherwise). This looks like
   leftover wording: load and unload should live in `llama` only. Please
   confirm.
2. **Before 6.2.** The plan adds a new area `downloads` (the download
   manager), but an area named `download` already exists (MVP 1's
   first-run download, `crates/gateway/src/download.rs`). Two areas with
   nearly the same name invite confusion. Please choose: grow the existing
   `download` area, or keep two areas with clearly different names.

## 5. TypeScript types made from the Rust types

**Verdict: doesn't hold.** The page reads every answer as "unknown" and
picks fields out by hand (`web/src/core/pill.ts:62-76`,
`web/src/parts/cpu/register.ts:8-17`). That is safe (a wrong answer shows
"—", never a crash) but nothing checks that the page and the Gateway agree.

Why not now:

- Hugging Face's search answers are passed on unchanged (S-17.13), so for
  Discover there is no Rust type to make TypeScript from.
- Vinnie's enhancements already plan an API description made from the same
  definitions as the routes (E-2.1, `/openapi.json`, checked by tests,
  E-2.4). Making the TypeScript types from that one source later avoids
  building a second, separate mechanism now.

**Recommendation: later list**, together with E-2.1. Medium work. **Needs
your OK** when it comes: either a library (ts-rs, MIT) or a small generator
of our own in `xtask` plus a folder of generated files. Meanwhile (no OK
needed), each new screen keeps its expected answer shape in one place in
its own folder and keeps checking it as it reads.

## 6. Front end habits

**Verdict: partly holds.** One habit at a time:

**a. One-way layers (base, services, ui).** We have two layers, not three:
`core` (shared) and the screens and parts, which may use `core` but never
each other; `core` can never reach into a screen or part. `cargo xtask
web-check` enforces it (`crates/xtask/src/web.rs:141-163`). Splitting
`core` into `base` and `services` would rename and move files: **needs your
OK**. Not needed for MVP 2: later list.

**b. Shared state kept in services.** Already the pattern for notices:
`core/notices.ts` keeps one record and tells whoever watches it
(`notices.ts:28-77`). Sprints 5 and 6 need shared state of the same kind:
the list of models and their load and download progress, used by the Local
screen, Discover and the title bar's download bar. Because screens and
parts may not use each other, that state must live in `core` (or a new
`services` folder). The plan describes `core` as "the registries, router
and bridge" (PLAN-MVP2.md line 551), so adding these stores there widens
it. **Small, but needs your OK on where it goes** (my suggestion: in
`core`, one file per kind of data, like `notices.ts`).

**c. Automatic clean-up of listeners.** Half there. A screen can already
hand back "what to do when it is left", and the router calls it
(`core/registry.ts:38`, `core/router.ts:52-56`). But the timer helper
`every()` (`core/poll.ts:26`) and `watch()` (`core/notices.ts:74`) give no
way to stop. Sprint 5's Local screen will ask for load progress every few
seconds; without a stop, those timers keep running after you leave the
screen. **Do first in 5.3:** `every()` and `watch()` return a "stop", and a
screen's leave step calls them (or the screen gets one "clean-up bag" that
the router empties). Small; changes inside existing `core` files only, **no
OK needed**.

**d. Styling next to each component.** Holds: the Local screen imports its
own `local.css` (`screens/local/draw.ts:7`), the notices their own
`notices.css`, and `core/core.css` keeps the shared look. New screens
follow the same habit; **no OK needed**.

**e. One test runner, tests next to the code.** Partly. There are two
runners by need: Node's own for quick tests and Playwright for the browser
tests (R-72; switched off). All tests live in `web/tests`, and the checks
insist on that. **The important finding:** the rule "nothing outside a
screen's folder may use it" also applies to tests
(`crates/xtask/src/web.rs:141-163` reads every `.ts` file). So a quick test
cannot reach a screen's own code. With the browser tests switched off,
sprint 5's calculations (fit badge = size × 1.2, the All/Downloaded/
Available filters) and sprint 6's ("Recommended", "Fits my machine") would
have no test at all. **Before 5.3, needs your OK:** allow `*.test.ts` files
inside a screen's or part's own folder, run by Node's runner and never put
into the page. Small change to `web-check` and the test settings. (The
other way, putting every calculation into `core` so `web/tests` can reach
it, needs no OK but swells `core` with screen-only code.)

**Summary for sprints 5–7:** c and d can be followed from the start with
no change to the organisation; a is fine as it is; b and e need a small
decision from you first.

## 7. Guardrails

**Verdict: holds.**

- **File size limit:** no Rust file over 500 lines
  (`crates/xtask/src/checks.rs:15, 102-110`) and no TypeScript file over
  500 lines (`web-check`), both run before every push. CSS files are not
  counted; none is near the limit (later list, tiny).
- **Two error types:** the network one is plain and fixed to the contract's
  shape, with every mapping written out by hand (`http/error.rs:27-35`;
  nothing turns into it automatically); start-up errors are detailed
  (`startup.rs:63-90`, `StartError`, plus `SettingsError` and
  `DiscoveryError`). Exactly the reports' advice.
- **Never crash on bad client input:** the build refuses `unwrap`,
  `expect`, `panic`, `todo` and `exit` outside tests (root `Cargo.toml`
  lints); the page reads answers inside `try` and checks every field
  (`core/api.ts:74-81`).

**One thing to carry into sprint 5:** 5.1 reads model files' headers
(GGUF) to find "Vision" and the context. A model file is outside input: the
reader must turn a cut-off or nonsense file into an error, never a crash,
and read only a bounded amount. Add tests with a truncated file and a file
of random bytes in 5.1. No OK needed.

## 8. Download progress kept cheap, and skipped when nobody is watching

**Verdict: mostly holds.**

- The page asks only while it is showing, and stops while hidden
  (`core/poll.ts:16-33`).
- The Gateway's progress line keeps only the newest value and wakes
  readers only when the text actually changes, which is at most once per
  percent (`progress.rs:66-77`). With nobody reading, nothing is sent.
- Per received chunk it builds one short text and takes one lock
  (`download.rs:163-170`, `llama/models.rs:224-230`): cheap at our sizes.

**Recommendation for 6.2 (small, no OK needed):** the download manager
keeps the byte counts as plain counters and builds the percent text only
when asked or when the percent changes; the page asks for the download
list only while showing, and the title bar's download bar stays hidden in
Workshop's panel (C-8.2, your answer to question 5).

## 9. Streaming edge-case tests

**Verdict: not needed yet.** Today the Gateway passes the model server's
events on unchanged; it never reads the thinking text or tool calls inside
them (`chat/stream.rs:1-21`). Workshop does that reading. So "thinking
straight into a tool call" cannot go wrong inside the Gateway yet.

It will matter when the Gateway starts changing streams: the thinking
split (S-6.16, S-6.17), tool-call repair (S-7.11 to S-7.16) and characters
cut across pieces (S-8.9). All are on LATER.md (lines 132-137). When they
are built, the tests should include: thinking then a tool call with no text
between; the empty `content: ""` first piece that must not end thinking
early; and the stream cut at random places, including in the middle of a
character (S-8.9 asks for that). **Later list.**

**Optional now (small, sprint 5, no OK needed):** one test that feeds the
existing event splitter the same stream cut at every possible point and
checks the events come out unchanged.

## And: would anything make a later merge of Workshop's server harder?

**No.** Points worth keeping in mind:

- Vinnie's registry helps a merge: Workshop's routes could sign up like
  any part of the Gateway, and the dispatcher stays free of any part's
  name (the reports' "keep the joining code free of switches" advice).
- The Gateway is one program with no library part (`crates/gateway/Cargo.toml`,
  `[[bin]]` only). A merge would add one, or bring Workshop's server in as
  a new area. That is a code-organisation decision for you at the time,
  not now.
- Workshop's server uses WebSockets. Our routes receive the raw request,
  so an upgrade can be served, but the first WebSocket route must go
  through the same access checks (item 1).
- The reports warn against stopping the program or setting up logging
  from inside the server. We do both only in `main.rs`, and the build
  refuses `exit` elsewhere. The stop already has a 10-second force limit
  (`startup.rs:60, 268`), which the reports also recommend.
- On Windows the linker can drop sign-ups from code nothing else uses. Our
  "every route is found" test guards against it; a merged-in server would
  need the same test.
- Sprints 5–7 keep the merge easy as long as the new areas (`library`,
  `hf`, the download manager) each stay self-contained and sign up their
  own routes.

## Lessons from the reports that do not apply

Recorded so nobody re-opens them: cache headers and hashed file names (the
reports themselves dropped them; the spec sets the page's headers, S-3.13);
Workshop's own socket rewrite, panels, code editor and window shell (not
our code); the reports' backoff rules for reconnecting (the Gateway does
not reconnect to anything in MVP 2).
