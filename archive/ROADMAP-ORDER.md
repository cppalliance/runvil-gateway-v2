# Roadmap order

Written 2026-11-21 as a check of your proposed order; reordered on
2026-11-22 to your new order (see "Order change of 2026-11-22" below). It
checks each feature against what it needs first, using the "Before" lines
of [ROADMAP-MENU.md](ROADMAP-MENU.md) and the spec IDs behind them. It is a
plan only: no code was changed. Feature numbers are the menu's. "a" and "b"
mark the parts of a split feature. The work is done in six groups, in this
order.

## The order from 2026-11-30 (the owner's decision 629)

This replaces the plan for sprints 22 to 24 in "Today's sprints" below
(Vinnie's extras, quality check, installer). Building starts after
Friday's usage reset (the owner, 2026-11-30). Sizes are in milestones (one
milestone is about one helper session with its review and fixes; sprints
19 and 20 each did 13 to 15). They come from ROADMAP-MENU.md and are
probably low (its warning still holds).

**Order change (the owner, 2026-11-30, decision 633): the installer comes
first, as sprint 22, built now, before Friday's usage reset**: the swap
installer's last part, the file the owner can try and send to Vinnie and
others. Matching the old Gateway becomes sprint 23, after Friday's reset;
the installer file is made again after it, so it holds that work. What the
installer must do (the owner, decision 634): for someone who already has
Runvil, it installs the new Gateway, then lets them switch to the new
Gateway or back to Workshop's own, either way, any time, without
reinstalling; it always shows clearly which Gateway is in use. Milestones
22.1 (switching any time, "in use now") and 22.2 (making the one file, was
16.32).

**Change (the owner, 2026-11-30, after 22.2): the double-click files, not
the installer.** The owner prefers SWAP-IN-NEW-GATEWAY.cmd and
SWITCH-BACK-GATEWAY.cmd; they and their tests stay. The installer
(`Swap-In-New-Gateway.exe`, the switcher, `cargo xtask swap-installer`) is
on LATER.md, its code kept. Milestone 22.3 (installer feature): the share
kit, one zip for Vinnie with the new Gateway, the two double-click files
working from wherever it is unpacked, a plain note and a checksum (`cargo
xtask share-kit`). The share kit is not sent (the owner, 2026-11-30); it
stays as it is.

**New (the owner, 2026-11-30): a page-structure sprint before the next page
is built.** A read-only check of the page (web/) against five practices:
- Size limit per file: **there** (500 lines, `cargo xtask web-check`).
- Layer folders with one-way imports: **partly** (core, services,
  screens, parts; checked for relative imports only). Under 1 milestone.
- Shared state in services: **mostly** (6 loose variables, 5 in core,
  1 in screens/discover). About 1 milestone.
- Types made from the Rust side: **partly** (made from docs/openapi.json
  and checked when stale, but about 15 to 20 files still read untyped
  replies with their own hand-written shapes). 2 to 3 milestones.
- A shared clean-up helper every screen uses: **missing** (each screen
  stops its own listeners and timers by hand; about 30 files). 2 milestones.
Together about 6 to 7 milestones, one sprint.

**Sprint 23, page structure and state ownership (the owner, 2026-12-01:
first, as sprint 23; about 8 to 10 milestones). Done 2026-12-01 (started
early, the owner's choice), milestones 23.1 to 23.8 (PLAN-23.md,
STATE-OWNERSHIP.md).**
Matching the old Gateway moves to sprint 24 and every later sprint moves
one number on. Two parts:
1. **The page (web/), the four gaps above:** one-way imports checked for
   every import, not only relative ones; the loose shared variables moved
   into services (one store per subject); the page reading replies with
   the types made from the Rust side instead of hand-written shapes; a
   shared clean-up helper every screen uses, with a check.
2. **The server's state ownership (the owner, 2026-12-01; the 2026-12-01
   read-only review):** write the server-side ownership rule down (each
   subject's state has one owner in the shared hub, changed only through
   that owner, and which settings take effect at apply versus at restart),
   add a check for it, and find out whether Apply and switching profiles
   can write the same settings file at the same time (switching profiles
   writes the state file under its own lock, not the settings lock). If
   they can, fix it with a failing test first. About 1 to 2 milestones,
   plus a fix if needed.

**Sprint 24, matching the old Gateway: DONE 2026-12-04 (24.1 to 24.20, SPRINT-24-BUILDS.md).** (after sprint 23; about 10 to 14 milestones; one
long sprint, possibly spilling into a second). What Workshop and the old
Gateway's contract (COMPATIBILITY.md) rely on that isn't built yet:
1. A sketch of Settings > General with the Stop button first (S-20.25's
   General part, S-20.28), updating `sketches/stop-button.html`, which was
   **approved 2026-12-03 as recommended** (sketches/stop-button.html: the tab is
   "Gateway", Stop in its own box at the bottom, an in-page question, a red
   notice on a refusal). Was never approved before. Shown to the owner at the start; the page part is built
   last, only after the OK, which the owner gives separately (the owner,
   2026-12-01). Behind-the-scenes work goes on meanwhile.
2. **Done 2026-12-02 as 24.2 to 24.8, built first at the owner's request
   (SPRINT-24-BUILDS.md).** 11 Loading and unloading, the rest (3 to 4): several models side by
   side, a request loading the model it names, idle unload with
   conversations saved, the "would it load?" check, the full
   `/admin/status`, the progress stream merging fast changes (C-7.4), the
   model list kept under 64 KiB (C-5.2). Needed first by 21. A real-model
   check at the end. Card-memory parts (S-10.28's card refusals) stay
   "partly built" until 13.
3. 21 Embeddings and rerank (2 to 3): `POST /v1/embeddings`,
   `POST /v1/rerank` (C-15.1, C-15.2), the default embedding model,
   `kind_mismatch` for local models (C-11.3). Needs 11 (above) and 12
   (done). A real-model check at the end (download at most 3 GB).
4. 15 Request clean-up (3): bad fields refused with clear messages, safe
   tool and reply schemas, structured replies, history tidying, several
   answers in one reply, and the old Gateway's error codes it produces
   (C-11.2's rows). Needs 14 (done). Independent of 11 and 21.
5. The command queue's two cancel routes (1): `POST /admin/queue/cancel`
   and `/admin/queue/cancel-pending` (S-18.36; the old page called them,
   C-8.5). Added because it is old-Gateway contract and small; it acts on
   what already exists (downloads, apply, the speech load).
6. The Settings > General screen and the Stop button (1 to 2), from the
   approved sketch.

Order inside the sprint: 1 (the sketch, then waiting for the OK), 2, 3, 4,
5, 6. Steps 4 and 5 need nothing from 2 and 3, so they can move earlier if
a real-model check has to wait.

**Also "old Gateway", checked and left where they are** (the owner asked,
2026-11-30):
- The spec's own "Status" lines show the old Gateway also had most of
  features 13, 16 to 20, 23 and 24 (about 200 items: graphics-card
  fitting, thinking and sampling, tool-call repair, waiting lines,
  pictures, adapters, downloads). Workshop doesn't rely on them through
  the contract, so they are in the themed sprints right after the
  installer, ordered so they come first. **The owner's answer
  (2026-11-30, decision 632):** none moves into sprint 22; sprint 22 stays
  as planned (what Workshop relies on), then the installer (sprint 23),
  then the rest of the old Gateway's features in sprints 24 to 27, before
  anything new from the spec (sprints 28 on). Those features also hold
  about 50 items the old Gateway didn't have; they are built with their
  feature, the way every feature is built (confirmed by the owner,
  2026-12-01). Since 2026-12-01 these sprints are numbered 25 to 28.
- The old Gateway's routes the owner kept off the first release (decision
  9, spec S-19.39): speech synthesis and voices, batch transcription, the
  file cache routes, `/admin/restart`, the `X-Runvil-Client` header
  (C-15.3 to C-15.7). They stay "later"; feature 42 proves they answer
  "not found".
- Feature 17's contract line (C-17.1) is only a test the Harness client's
  own code can't make yet, and its old bug (runvil-harness#12) waits for
  the spec side. Nothing to build now.
- Feature 7's outside tests from another address (C-1.5, C-1.6, C-3.7,
  C-8.1): built and tested inside; an outside test would make the Gateway
  listen where other computers reach, which could make Windows ask about
  its firewall. Placed with the release checks (below).

**Sprint 22, installer** (moved first by decision 633; see above): 22.1
and 22.2 (PLAN-SWAP-INSTALLER.md), **done 2026-11-30**; then the owner
chose the double-click files instead (installer on LATER.md) and 22.3, the
share kit (not sent, the owner, 2026-11-30). It can be made again after
sprint 24 (`cargo xtask share-kit`).

**Then the rest of the spec, in themed sprints** (about 37 to 47
milestones). Ordered so the parts the old Gateway had come first, and
never ahead of what they need:
  **Order change (the owner, 2026-12-03):** graphics cards and memory (13)
  move up to sprint 25, right after sprint 24: feature 11 left its card
  parts "partly built" (the fit and estimate in validate-model, S-10.21's
  estimate, co_residency's refusal), they decide how loads behave on the
  owner's 8.9 GB card, and 20 needs 13. Chat answers and downloads move
  one sprint on. Dependencies checked: 13 needs only 12 (done).
- **Sprint 25, graphics cards and memory** (4 to 6): 13 (needs 12). Much
  of it can only be fully tried on other hardware. Finishes feature 11's
  card parts.
- **Sprint 26, chat answers** (8 to 10): 16 Thinking and sampling (needs
  15), 17 Tool-call repair (needs 14 and 15), 18 Streaming, waiting lines
  and stopping replies (needs 11 and 14).
- **Sprint 27, downloads** (6 to 7): 23 Downloads, the rest, with the
  remembered download folders (S-19.19; needs 11 and 22), then 24
  ModelScope and faster downloads (needs 23).
- **Sprint 28, pictures and helper models** (7 to 8): 19 Pictures, audio
  and video (needs 12 and 15), 20 Adapters and helper models (needs 12,
  13 and 23).
- **Sprint 29, online extras and the page's rest** (7 to 8): 30 Online
  providers, extras, with 34b (needs 18); 35's remaining Settings sections
  (Workshop, Dominions, Tools, About); 36 Local and Discover extras (needs
  9, 12, 21, 22, 25; its pieces also show 13's and 23's work). Sketches
  first for anything not in the mock.
- **Sprint 30, other engines and the spec's "later" items** (5 to 7): 33
  SGLang, vLLM and AMD's NPU engine (needs 11, 12, 23, 28; needs hardware
  this laptop lacks), then 42 the spec's "later" items (was sprint 23's
  quality check; the old bugs' third check stays dropped, decision 628).

**Then Vinnie's extras** (about 4 milestones, plus the MCP client):
- **Sprint 31:** 39 Agent tools (3; needs 37 and 38, done), with the rest
  of the admin API (1): the problems list on three routes (E-1.5),
  capabilities (E-1.20) and the agent parts of E-1.15 and E-1.19.
- **The MCP client:** not in the spec yet; sized and placed once the spec
  side specifies it.

**Listed separately, to place after the owner talks to Andrew** (confirmed
by the owner, 2026-12-01):
- 40 Linux and macOS (3 to 4): needs those machines. Linux: Andrew is
  porting the Gateway on his own branch, and his sessions may do Linux
  work (the owner, 2026-12-04).
- 41 Releases, CI and last checks (2): release files in the shape
  Workshop's tools fetch, `--version`, automatic checks, the contract's
  last rule tests, `npm audit`, other browsers, the CSS limit. Where
  releases go is the owner's call (C-13.1 names the old Gateway's repo).
- The old bugs' final check before release (1).
- Feature 7's outside tests from another address (1; see above).
- The breaking-change check against the last release (E-2.5), once there
  is a release.

**Dependencies checked (2026-11-30):** nothing in this order comes before
something it needs. Sprint 22 unblocks most of what follows (16 and 17
need 15; 18 and 23 need 11; 36 needs 21). The old plan's sprint 22
(Vinnie's extras) moves to sprint 30; its quality check (42) moves into
sprint 29; the installer moves from 24 to 23. **Since 2026-12-01 (the
page-structure sprint is 23):** matching the old Gateway is 24, chat
answers 25, downloads 26, graphics cards 27 (since 2026-12-03: graphics
cards 25, chat answers 26, downloads 27), pictures 28, online extras
29, other engines 30, Vinnie's extras 31. Nothing comes before what it
needs: sprint 23 needs nothing new, and the General screen (sprint 24)
now comes after the page-structure work, as the owner asked.

## Today's sprints (the owner's plan, 2026-11-27; replaced from sprint 22 on by decision 629 above)

One themed sprint at a time, in this order, until 6:30 PM; no new
milestone after 5:45 PM. Each sprint ends with a checkpoint: a release
build, a short summary, simple steps to try what's new, and HANDOFF.md
updated. It follows the items of "A. Opus work" below.
- **Sprint 17, visible screens:** Try it (7b), Logs (7c), Profiles (7d),
  from the approved sketches.
- **End of sprint 17, the demo for Vinnie (the owner's addition,
  2026-11-27):** sketches/gateway-demo.html, one self-contained file that
  runs the real page in a demo mode with made-up sample data (no Gateway
  needed): every built screen, Try it answering from the sample data, the
  menu as it is (Local, Remote, Profiles, Logs, API, Settings), clearly
  labelled placeholders for screens not built yet, and nothing real or
  private (no keys, no folder paths from this computer). The demo's sample
  data and build step live beside it in sketches/, never in the Gateway or
  its page. Committed and pushed before sprint 18 starts. Profiles comes
  first, even if that leaves the demo short of time (the owner, 2026-11-27).
- **Sprint 18, security (done 2026-11-28, milestones 18.1 to 18.10; the public
  address locked until 19.1):** 27 Security extras (7f), plus the Secrets and
  Security screens under Settings (part of 35; a sketch first for anything
  not in the mock, built behind the scenes meanwhile).
- **Sprint 19 starts with (the owner, 2026-11-28, decisions 620 and 621):**
  19.1 the wrong-key slow-down through the public address (its plan is kept
  at the end of PLAN-27.md; the public address stays locked until it is
  built), then 19.2 the llama.cpp download tightened like cloudflared's.
- **Sprint 19, models and requests:** 12 per-model load settings (9),
  14 more chat routes (10), and the two web search leftovers (7e).
  **Done 2026-11-29 (milestones 19.1 to 19.15):** 19.1 and 19.2 as above;
  feature 12 in 19.3 to 19.9 (PLAN-12.md, with a real-model check); feature
  14 in 19.10 to 19.14 (PLAN-14.md, with a real-model check); the two web
  search leftovers in 19.15 (PLAN-31.md).
- **Order change (the owner, 2026-11-29):** dictation comes next, with
  Vinnie's voice code (spec D-153, R-95; CLAUDE.md's one exception to start
  fresh), then Gemini; the three sprints that were 20 to 22 follow as 22 to
  24. Dictation (B.14 below) and Gemini (B.1) leave the Fable list's order.
- **Sprint 20, dictation:** 32 Dictation (live transcription), ported from
  Vinnie's voice code (PLAN-32.md), with 37's speech-model entries
  (E-1.13). **Done 2026-11-29 (milestones 20.1 to 20.13).**
- **Sprint 21, Gemini:** 29a-3 Online providers, Gemini, with its
  translation: Google's own format, including streaming and tools, then
  adding it on the Remote page; milestones 21.1, 21.2, … **Done
  2026-11-30 (milestones 21.1 to 21.3, PLAN-29a-3.md).**
- **Tonight (the owner, 2026-11-29, decision 627):** when dictation is
  finished, sprint 20's checkpoint (release build, summary, steps to try
  dictation, HANDOFF.md), then straight on in the same session with sprint
  21. Code kept small, reviewers check for unnecessary code; stop at 70%
  weekly usage; work until about 7 AM, no new milestone after 6 AM; by
  morning a release build, a summary of both sprints, HANDOFF.md and the
  "Waiting for you" list.
- **Sprint 22, Vinnie's extras:** 39 Agent tools (12), plus the General
  screen under Settings (the Gateway screen, renamed by decision 622) with
  the Stop button (part of 35).
- **Sprint 23, quality check:** 42 the spec's "later" checks (13). The
  old bugs' third check (15) is dropped (the owner, 2026-11-29, decision
  628); the final check before release (B.19) stays.
- **Sprint 24, installer:** the swap installer's last part (14).

## The order from 2026-11-26: Opus work first, then Fable work

Your planning change of 2026-11-26 (decision 484): Opus runs around the
clock until its weekly limit runs out (probably Monday or Tuesday), then
the work switches to Fable sprints. So the work suited to Opus comes first
and the Fable work is gathered after it, never ahead of something it
depends on (the "Before" lines of ROADMAP-MENU.md). This list replaces the
order of groups 5 to 8 below; their notes and the fixes of problems 1 to 9
still hold. Groups 1 to 4 are done.

**A. Opus work**
1. 34a The Remote page: 16.7 and 16.8 left (sketch version 2 approved,
   decision 480).
2. The Engines rename (16.14, decision 479).
3. 29a-2 Anthropic, the rest: 16.11 (E-1.9, E-1.10), 16.12 (E-1.14),
   16.13 (Anthropic on the page).
4. 31 Web search.
5. 38b Docs made from the code, second part (the API section in Settings
   needs a sketch first, decision 479).
6. 22, the last part: the Model folders screen, now under Local
   (decision 479; its approved sketch gets a quick update first if the
   move changes it noticeably).
7. The Windows swap installer: 16.30 and 16.31 done; the rest (16.32, the
   file to try) moved to item 14 below (your priority change, 2026-11-27,
   decision 535).
Your order change of 2026-11-27 (decision 536): the visible parts of the
page first. Logs and Profiles are sketched early, while 7a and 7b are built.
7a. API as its own menu item (16.48), with "Expand all"/"Collapse all" and
    the Model folders' "Slow" after 5 s (decisions 531 to 533).
7b. "Try it" on the API page (your addition, 2026-11-27): each route gets
    a Try it button that builds its input boxes from the API description,
    sends the request with the page's sign-in, and shows the real answer.
    First reading requests (GET) only; then changing requests, each with a
    clear "Are you sure?" step showing what will change. Sketch drawn
    (sketches/api-try-it.html); nothing is built before your OK on it.
7c. 28 Logs and the request monitor (Logs as its own menu item). A sketch
    first. Depends on nothing later.
7d. Profiles as its own menu item, split out of feature 35 (its "Before"
    items 4, 5 and 26 are done). A sketch first. Its speech-model part
    (the old bug runvil-gateway#29) waits for 32 Dictation (Fable work).
7e. 31 Web search, the two leftovers (16.49): Brave's age and site-name
    fields, and asking Brave for snippets (decision 531).
7f. 27 Security extras, with the scoped keys from 37 (its "Before" items 7
    and 26 are done).
8. 10 Model names and the model list, the rest: done in 16.33 to 16.37
   (only what later features bring is left).
9. 12 Load settings and model server options, the rest.
10. 14 More request routes.
11. 35 Settings, Secrets, Security and Gateway screens (Profiles moved to
    7d).
12. 39 Agent tools, with the last pieces of 37.
13. 42 The spec's own "later" items.
14. The Windows swap installer, the rest: 16.32, the file to try (moved
    here from item 7, decision 535).
15. ~~Old bugs, third check~~ dropped (the owner, 2026-11-29, decision
    628; the final check before release, B.19, stays). Was: (your
    addition, 2026-11-27) after the rest of the Opus work. Same rules as the second check ("4. Old bugs, second
    check" below), including issues filed since; ISSUES-SURVEY.md updated.

**B. Fable work** (in this order; the Opus-suited items marked † are here
only because they need Fable work first)
1. 29a-3 Online providers, Gemini, with its translation (Gemini works
   meanwhile through its OpenAI-style connection). Moved up to sprint 21
   (the owner, 2026-11-29).
2. 11 Loading and unloading, the rest (several models, idle unload).
3. 21 Embeddings and rerank † (needs 11 and 12).
4. 23 Downloads, the rest † (needs 11 and 22; with S-19.19).
5. 24 ModelScope and faster downloads † (needs 23).
6. 13 Graphics cards, memory and fitting.
7. 15 Request clean-up.
8. 16 Thinking and sampling † (needs 15).
9. 17 Tool-call repair.
10. 18 Streaming, waiting lines, stopping replies.
11. 30 Online providers, extras, with 34b † (needs 18: some items extend
    14's routes and use 18's request ids).
12. 19 Pictures, audio and video.
13. 20 Adapters and helper models (needs 23).
14. 32 Dictation (needs 23). Moved up to sprint 20 (the owner,
    2026-11-29); what it needs of 23 is checked in PLAN-32.md.
15. 33 Other engines: SGLang, vLLM, AMD NPU (needs 23 and 28).
16. 36 Local and Discover extras † (needs 21).
17. 40 Linux and macOS † (needs most of the other features).
18. 41 Releases and last checks † (needs most of the other features).
19. Old bugs, final check before release (your addition, 2026-11-27):
    same rules as the second check, including issues filed since.

Pieces that follow their feature wherever it lands: 37's speech-model
entries (E-1.13) come with 32; its capabilities (E-1.20) with 39; the
online side of 14's, 18's and 21's routes with those features.

## The order

*Groups 5 to 8 below are kept for their notes; the order above replaces
their order (decision 484).*

**1. Drop-in basics** (done; 16 to 21 sessions)
1. 3 Open questions and small fixes: done
2. 38a Docs made from the code, first part: done
3. 4 File places and old settings files: done
4. 5 Profiles and switching them: done
5. 6 Tray, Launch at Login, installer, command line, clean stop: done
6. 7 Who may connect: done
7. 8 Model servers: records, leftovers, restarts: done
8. 9 Newest llama.cpp, updates, fallback: done

(Features 1 and 2 were done before: 8.1 to 8.3 were reviewed on 2026-11-20,
and the browser tests are back in the pre-push checks since 2026-11-21.)

**2. Models already on the computer** (done in sprints 11 and 12, milestones
12.1 to 12.6; only the model-folders screen is left, after 34a's bar)
1. 22 Models already on the computer, the rest, in [PLAN-22.md](PLAN-22.md)'s
   order: 22f Remove from disk, the rest; 22h Suggested folders and the
   folder browser; 22i Cache sizes; 22j Clear. One session each. Also
   S-19.41 (slow scan folders). S-19.19 (remembered download folders) goes
   with 23.
   Done: 22a, 22b, 22c, 22d, 22e and 22g.

**3. What old settings need** (done in sprint 12, milestones 12.7 to 12.11)

Only the parts of features 10, 11 and 12 that a `gateway.toml` written for
the old Gateway relies on (C-12.3: old settings must keep working; the key
list is S-2.32). Today such a file loads and every key is checked, but
several keys have no effect yet. The rest of 10, 11 and 12 waits for the
"local model extras" group.
1. 10, the model list (1 session): the list fields a `[[local_model]]` entry
   sets, shown in `/v1/models` (S-9.2 and C-5.1, their parts): `kind`,
   `description`, `parallel_tool_calls`, `max_output`, `default_temperature`,
   and `images = false`; with `thinking: never` for an entry whose `kind` is
   `embedding` or `classifier` (S-6.21's part). Not built.
   `images` shows true only once pictures work (feature 19).
2. 12, load settings (1 to 2 sessions): `parallel` (S-11.5); `gpu_layers` in
   the entry: a number, or 0 for the processor only (S-11.6), and -1 if a
   file has it (S-10.29); `flash_attention = false` (S-11.8's part,
   S-11.25); `n_predict`, and the two memory formats each on its own
   (S-11.25); `chat_template_file`, with its path checks (S-11.19; S-2.18's
   and S-2.19's lines for it; S-2.4's line for its check). These reach the
   model server in S-11.3's order (the parts of S-11.1, S-11.2, S-11.3 and
   S-1.7 for these keys). Not built.
3. 11: nothing more. Old files have no loading keys, and a start-up profile
   naming more models than the limit already loads them all (S-10.32's
   start-up part, built).
4. 23, one piece (1 session; your choice, 2026-11-22): a model whose
   `source` is an `https` link with a checksum pin loads (S-18.37). The
   rest of 23 stays in "local model extras".

Extra, so it waits: aliases, forgiving names and public names in requests,
`/v1/models/{id}`, the bare `org/repo` entry, loading on request, idle
unload, several models side by side, the full `/admin/status`, extra
options and `env`, chat templates as text, S-11.9's sizes, memory locking,
the options list, and the rest of 10, 11 and 12.

Old-file keys outside 10, 11 and 12, built with their own features:
online connections and models (29a), the web search key (31), speech (32),
the picture projector
(19), helper-model decoding (20), sampling defaults filling requests (16),
embedding and classifier entries actually answering (21), and keeping the
no-effect keys when an apply rewrites the file (26).

**4. Old bugs, second check** (done in sprint 12, milestones 12.13 and 12.14;
13 pass, 0 fail, 8 wait; your step, 2026-11-22;
moved before online models by you, 2026-11-22)
1. Read the GitHub issues again, open and closed, in
   cppalliance/runvil-gateway and the other public cppalliance repos whose
   names start with "runvil" (not runvil-design), including any filed since
   the first survey (ISSUES-SURVEY.md). Same rules as before (CLAUDE.md):
   only what each bug was (title, description, comments describing the
   problem); never the linked pull requests, commits, code or fixes; no
   comments, reactions or anything opened on any repo; skip anything about
   Unsloth Studio or a proof of concept.
2. Test every Gateway-related bug that the new Gateway can now be tested
   against, with outside tests (C- style: the built program, its routes,
   files and command line only), written test-first. Each test names the
   spec ID it checks and gives the issue's address in a comment (R-93).
   Where an issue expects something the documents describe differently,
   the documents win; where they say nothing, ask you and build nothing.
3. Update ISSUES-SURVEY.md and give you a plain-language status: which bugs
   the new Gateway passes, which it fails, and which still wait for
   features not built yet.
Failures are not fixed in this step: they are listed for you. A failing
test is kept out of the pre-push checks (marked as waiting, with the
issue's address) so pushes still pass, until you decide what to do.

**5. Online models** (18 to 22 sessions)
1. 26 Settings: staging, applying, saved keys (milestones 12.15 to 12.17 so
   far: plan, 26a, 26b): large, 4, with 12's checks
   on staged extra options, `env` and chat templates and 11's "load again"
   flag (problems 2 and 4)
2. 37a The complete admin API, core: large, 3 to 4 (see problem 6)
   (done: 13.8 to 13.10 and 14.3 to 14.6; access by a key's scope waits
   for 27)
3. 25 Hugging Face token, gated and private models: medium, 2
   (done: 14.7 to 14.11; the parts waiting for 10, 11, 14 and 23 stay
   listed in not-yet-built.txt)
4. 29a-1 Online providers, OpenAI-style (OpenAI and the many providers
   that use the same style), with what every provider type shares:
   connections, online models, the cloud sheet, the `model_not_local`
   answers and the three request checks of problem 5. Ends with a build you
   can try. 29a in all: large, 4 to 5, with the pieces of 10, 11 and 15 it
   needs (problem 5); built one provider type at a time (your order,
   2026-11-23). (29a-1 done: 15.1 to 15.4, sprint 15.)
5. 34a The Remote page: medium, 3 to 4, with the "changes not applied"
   bar (problem 3; the bar is not in your mock, so a sketch first). Moved
   right after 29a-1 (your order, 2026-11-23) so you add providers through
   the page, not by editing the settings file. The bar's sketch is approved
   (2026-11-23, `sketches/changes-not-applied-bar.html`); any other
   part of the page not in your mock gets its own sketch the same way. The
   model-folders screen follows the bar (sketch approved). Until 29a-2 and
   29a-3, the page offers only OpenAI-style providers; each later part
   adds its provider type to the page. Ends with a build you can try.
   (16.3 and 16.4 done in sprint 16: the page's data and the bar; 16.5
   to 16.8 build from the approved `sketches/remote-page-v2.html`, decision
   480; then the Engines rename, 16.14, decision 479.)
6. 29a-2 Online providers, Anthropic, with its translation. Ends with a
   build you can try.
7. 31 Web search: small to medium, 1 (next after the Remote page, the
   Engines rename and Anthropic's remaining parts; your order, 2026-11-26)

29a-3 (Gemini with its own translation) moved to "everything else", to be
built in a Fable sprint (your decision, 2026-11-26, decision 482). Until
then Gemini stays reachable through its OpenAI-style connection (decision
451).

**After online models:** 38b Docs made from the code, second part: small
to medium, 1 to 2 (moved here from before 29a-1 by you, 2026-11-24).

**6. Windows swap installer** (2 to 3 sessions; your step, 2026-11-22;
Windows only for now)

Your decision: an installer that swaps the new Gateway into an existing
Runvil install, something you could send to Vinnie or others to try. It:
- finds the Runvil install (the default `%LOCALAPPDATA%Runvil`, or wherever
  it is installed), and stops with a clear message if there isn't one;
- makes sure no Gateway is running first;
- keeps the old Gateway as a backup, and offers an easy way to switch back.

How it is done:
1. When this step is reached, propose the details to you in plain language,
   including anything needed from you, and **wait for your OK before
   building it**.
2. Tests use stand-in folders only (a made-up install in a temporary
   folder). The installer is never run on your real install by a session;
   only you run it there.

**7. Local model extras** (16 to 22 sessions)
1. 10 Model names and the model list, the rest: large, 2 to 3
2. 11 Loading and unloading, the rest: large, 3 to 4
3. 12 Load settings and model server options, the rest: large, 2 to 3
4. 21 Embeddings and rerank: medium, 2 (moved here, problem 1)
5. 13 Graphics cards, memory and fitting: large, 4 to 6
6. 23 Downloads, the rest (with S-19.19): large, 3 to 4

**8. Everything else** (54 to 65 sessions)
1. 32 Dictation: large, 3
2. 14 More request routes: large, 3 to 4
3. 15 Request clean-up: large, 3
4. 16 Thinking and sampling: 2 to 3
5. 17 Tool-call repair: large, 3
6. 18 Streaming, waiting lines, stopping replies: large, 3 to 4
7. 30 Online providers, extras, with 34b: large, 3
8. 35 Settings, Secrets and Profiles screens: large, 3 to 4
9. 36 Local and Discover extras: large, 3
10. 27 Security extras, with the scoped keys from 37: large, 3 to 4
11. 28 Logs and the request monitor: 2 to 3
12. 24 ModelScope and faster downloads: large, 3
13. 19 Pictures, audio and video: large, 4 to 5
14. 20 Adapters and helper models: large, 3
15. 33 Other engines: large, 4 to 6
16. 39 Agent tools, with the last pieces of 37: large, 3 to 4
17. 40 Linux and macOS: large, 3 to 4
18. 41 Releases and last checks: medium, 2
19. 42 The spec's own "later" items: small, 1

20. 29a-3 Online providers, Gemini, with its translation (moved here from
    "online models" by you, 2026-11-26; built in a Fable sprint). Ends
    with a build you can try. Gemini works meanwhile through its
    OpenAI-style connection.

## The page's menu and structure (the owner's decision, 2026-11-26)

Decision 479 (OVERNIGHT-DECISIONS.md). The left menu, top to bottom:
**Local, Remote, Profiles, Logs, API, Settings** (Settings at the bottom;
API added 2026-11-27, decision 533).
- **Local:** the model list, model details, Add a model (Discover) and
  Model folders (moved here from Settings > System; its approved sketch
  gets a quick update first if the move changes it noticeably).
- **Remote:** providers and endpoints together, custom ones included (a
  local server, a proxy); adding a provider or endpoint; their models.
  Endpoints are on Remote, not under Settings (34a, milestone 16.8; a quick
  updated sketch first, since the approved Remote sketch drew them in
  Settings).
- **Profiles** (feature 35): its own menu item, built with 35.
- **Logs** (feature 28): its own menu item, the Gateway's log and the
  request monitor; error messages on the page link straight to the
  relevant log. Built with 28.
- **Settings:** System, Engines (llama.cpp now; SGLang and others with
  33), Secrets, Security and Gateway (the Stop button and Launch at Login).
- **API** (decision 533, 2026-11-27): its own menu item between Logs and
  Settings, holding what 16.41 to 16.43 built as Settings > API (the routes
  and the settings reference; Try it later, item 7a). `/docs` keeps working.
  Moved out of Settings with the next milestone that touches the page
  (16.48). SPEC-QUESTIONS.md row 56.
- Now: the llama.cpp section is renamed Engines, with llama.cpp inside
  (milestone 16.14, a small change).

The spec (S-20.7, S-20.24 to S-20.27, S-20.31) still describes the old
arrangement: SPEC-QUESTIONS.md row 46.

## Order change of 2026-11-22

**What you changed.** The rest of 22 now comes first, on its own. Then only
the parts of 10, 11 and 12 that old settings files need. Then the online
group, in a new order (26, 37a, 25, 38b, 29a, 34a, 31, 21; 25 moved up
before 38b and 29a). Then the rest of 10, 11 and 12, with 13 and 23, as
"local model extras". "Everything else" is unchanged. The old numbered
group names are gone: each group has a plain name.

**What the new order breaks, most serious first.** Each problem is
something a feature needs that now comes after it.

1. **21 (embeddings and rerank) now comes before the rest of 10, 11 and 12.
   Serious.** Local embeddings need 10's model kinds and embedding-model
   check (S-9.16, S-9.2), 11's loading on request and request counting
   (S-10.2, S-10.3, S-10.10; the default embedding model is loaded on first
   need), and 12's layer options and option order (S-11.6, S-11.3, S-11.16).
   It does not need 13: its card check uses the device list, already built.
   Options: (a) move 21 to "local model extras", right after 12 (it has no
   known caller, C-15.1 and C-15.2); (b) split it: the online half (the two
   routes for online models, S-16.5) stays here, the local half moves after
   12; (c) bring those pieces of 10, 11 and 12 forward (about 3 more
   sessions in this group). Recommended: (a).
2. **26 (staging) before 12's checks on staged extra options. Medium, a
   safety gap.** Any program holding the key may stage edits, so a staged
   `extra_args` list gets every check, `env` may not be staged, and a staged
   chat template is checked (S-11.15, S-11.16, S-11.24, S-11.20, S-11.21,
   all 12's). Once applied, a list sits in `gateway.toml` and counts as
   written by hand, so a list staged before the checks exist would later
   escape them. Options: (a) build those checks with 26 (about 1 more
   session); (b) 26 refuses any staged change to `extra_args`, `env` or
   `chat_template` until 12 (a stopgap the spec does not describe: your
   call); (c) accept the gap until 12. Recommended: (a).
3. **34a (the Remote page) before 35's changes bar. Medium.** Connecting a
   provider on the Remote page only stages it; it takes effect when applied
   from the "changes not applied" bar (S-20.20, S-20.21), which is 35's, in
   "everything else". Its "＋ Add API key" also opens Secrets (S-20.23, 35).
   34a also waits for PLAN.md question 1 and for sketches where the mock has
   no screen. Options: (a) build the changes bar (review, apply, revert)
   with 34a (1 to 2 more sessions); (b) move 34a after 35; (c) build 34a
   now and leave it unable to apply until 35. Recommended: (a); "＋ Add API
   key" waits for Secrets as a small follow-up.
4. **26's apply before 11's `reload_required`. Low to medium.** After an
   apply changes a loaded model's settings, `/admin/status` and the library
   should say the model needs a reload (S-10.7, 11's); today it is always
   false. Options: (a) 26 builds the flag; the load route's own restart part
   stays with 11; (b) accept until 11. Recommended: (a).
5. **29a (online providers) and 10, 11, 15, 18. Low.** The load, unload,
   load-progress and model-details routes must refuse an online model with
   `model_not_local` (parts of S-10.5, S-10.8, S-10.22, S-10.28 and S-9.17,
   10's and 11's). An alias naming an online model works only once 10
   matches aliases. The online chat checks (S-16.9) use three of 15's checks
   (`n`, `logprobs`, unknown content parts), and request ids are 18's. The
   last two were already so before this change. Recommended: 29a builds the
   `model_not_local` answers and the three checks it needs (15 reuses
   them); aliases and request ids stay "partly built" until 10 and 18.
6. **37a (admin API) before 10's aliases and 12's load settings. Low.**
   The alias routes (E-1.11) can add aliases that do nothing in requests
   until 10; local model entries (E-1.8) can hold load settings that take
   effect only once 12 uses them. Both are only checked and saved, which is
   all 37a does. Recommended: accept.
7. **25 (Hugging Face token) before 23, 10 and 11. Low.** A caller's own
   token for downloads a request starts (S-18.13) waits for 23's downloads
   on request; asking about a repo not on the computer (S-9.18) waits for
   10; the token notices in `/admin/status`'s model entries (S-10.25) wait
   for 11. Gated and private downloads through the download routes work at
   once. The token has no screen until 35's Secrets. Recommended: accept;
   those lines stay "partly built".
8. **38b (settings schema) before 12 and 13. Low.** Their keys are already
   read and checked, so the schema can describe them now; when 12 adds its
   template and extra-option checks, the schema follows (see "Things to
   watch"). Recommended: accept.
9. **Old files whose model `source` is an `https` link with a checksum.
   Low.** Such a file loads, but that model cannot load until 23 (S-18.37),
   which is now later. Options: (a) add S-18.37 to "what old settings need"
   (about 1 session); (b) leave it in 23. Your call (see the decisions
   below).

**Your answers (2026-11-22):** take the recommendation for problems 1 to
8 ((a) for 1 to 4, the 29a pieces for 5, accept 6 to 8); for 9, (a): the
`https` source with a checksum joins "what old settings need". Anything
these add to the page that is not in your mock (the "changes not applied"
bar, for one) gets a sketch and your OK first; only the parts behind the
scenes are built until then. The order above already includes these.

Nothing in 31 needs anything later. The spec's own question about the order
of stages (R-92, SPEC-UPDATE-2026-11-21.md section 3) still stands: this
order still puts "everything else" items ahead of contract items in places.

## Changes from your first proposal (2026-11-21), still in force

- **38 split, only part a early:** generating the route docs and the page's types early is good (each later route gets its description as it is built, and pages 34 to 36 get ready-made types), but the settings schema describes the settings that 4 rewrites and the shape that 26 adds, and the scope marks need scoped keys (27 and 37).
- **10 before 11:** loading a model by the name a request gives needs 10's naming rules first.
- **12 before 13:** 13 builds on 12's load settings. 21 needs 12 too (now problem 1).
- **13 after 11:** the fitting rules lean on 11's load routes (S-10.5 to S-10.7, S-10.28).
- **25 after 26 and 37a:** the token is staged like any setting and saved encrypted (S-17.8 builds on S-2.7 and S-2.13, which are 26's).
- **16 in "everything else", after 14 and 15:** filling in sampling and thinking hooks into 15's clean-up steps (S-5.1, S-5.27) and also covers 14's routes (S-6.7, S-6.8).
- **37 kept beside 26, but split:** its core goes right after 26 so 25, 29, 31 and 32 build their settings changes with revision checks and dry runs from the start; its scoped keys need 27's named keys (S-3.16).
- **29 kept in the online group, but split:** it also covers routes and features of 14, 18 and 21, which are not built yet.
- **34's last item waits for 30:** S-20.43 ("more controls for connections") shows 30's features.
- **30 added (missing from your first list):** after 18, because some of its items extend 14's routes (S-16.44, S-16.50).
- **24 added (missing from your first list):** anywhere after 23; placed with 19 and 20.

## Splits

- **38a** (drop-in basics, done): the OpenAPI document made from the routes (E-2.1, E-2.2 without the scope mark), the committed copy and the checks that keep it true (most of E-2.5), and the page's TypeScript types made from the Rust types.
  **38b** (online models, after 37a): the settings schema (E-2.3), the `/docs` page (E-2.4; its About link waits for 35) and the rest of E-2.5. The scope mark (`x-scope`) goes with 27.
- **37a** (online models, after 26): revisions, dry runs, structured errors, the shared rules, settings sections, local model entries, aliases, profiles, the change set and apply, the change log, export and import, comments kept, the log level setting (E-1.1 to E-1.8, E-1.11, E-1.12, E-1.15, E-1.16, E-1.19, E-1.21, E-1.22, part of E-1.23).
  The rest goes with the feature that makes the thing it manages: online models, connections, secrets and the cloud sheet's address (E-1.9, E-1.10, E-1.14, rest of E-1.23) with 29; speech models (E-1.13) with 32; scoped keys (E-1.17, E-1.18) with 27; capabilities (E-1.20) and the agent-related fields of E-1.15 and E-1.16 with 39.
- **29a** (online models): connections, online models, chat completions to OpenAI-style, Anthropic and Gemini providers with translation, and the cloud sheet.
  Built in three parts, one provider type each, every part ending with a release build the owner can try (the owner, 2026-11-23): **29a-1** OpenAI-style, with everything the provider types share (connections, online models, the cloud sheet, `model_not_local`, problem 5's checks); **29a-2** Anthropic, with its translation; **29a-3** Gemini, with its translation. A part may take more than one milestone; the build to try comes at the end of each part. 34a (the Remote page) comes between 29a-1 and 29a-2 (the owner, 2026-11-23).
  The online side of other routes goes with the feature that builds each route: old-style completions, Responses and Anthropic Messages (S-16.4's other rows, S-16.14) with 14; request ids and cancelling for online requests (part of S-16.10) with 18; embeddings and rerank (S-16.5) with 21.
  *Alternative:* move 14 and 18 into the online group before 29 and keep 29 whole. That adds 6 to 8 sessions to the online group.
- **34a** (online models): the Remote page without S-20.43. **34b** (S-20.43) with 30.
- **10 and 12** are each built in two parts: what old settings need first ("what old settings need"), the rest in "local model extras". The later part extends the first; it does not redo it.

## Decisions to answer before each group

**Settled by the spec update of 2026-11-21** (SPEC-UPDATE-2026-11-21.md): several tool calls per reply (D-116, feature 17); PLAN.md question 4 and the whisper.cpp download (D-119, D-121, feature 32); question 5, the cloud sheet schema (R-69, feature 29); question 8, Hugging Face errors as 502 (D-111); question 11, the old-Gateway rules (D-101, D-118; C-16.3 and R-28 removed). Cross-site blocking (S-3.18) leaves feature 27: it is required now (D-108) and comes first in sprint 9. The `.env` reader switches to `dotenvy` (R-7, the owner, 2026-11-21).

**Drop-in basics** (done)
- All answered: OVERNIGHT-DECISIONS 34 and 58, the LATER.md ideas, PLAN.md questions 7 and 8; the TypeScript part of 38a; how you try 4 with your real `.runvil` folder; tests using a stand-in for the Windows registry in 6. Question 9 (vendor logos) is still open.

**Models already on the computer**
- Before 22j: PLAN.md question 10's "Clear" point (S-19.26 against S-19.38; OVERNIGHT-DECISIONS 224).
- Before 22h's outside tests: drive roots (OVERNIGHT-DECISIONS 226).
- Before S-19.41: slow scan folders (OVERNIGHT-DECISIONS 270).
- Before 22 and 23: question 10's remembered download folder (S-18.24 and S-19.19).

**What old settings need**
- Whether an `https` model source with a checksum pin (S-18.37) joins this group (problem 9).

**Old bugs, second check**
- Before it starts: none; it uses only what is built by then.

**Online models**
- Before 26: PLAN.md questions 2 (saved keys on a settings round trip) and 6 (the key file on Windows); problems 2 and 4 above.
- Before 21: problem 1 above.
- Before 29: question 10's status tags (S-16.2 against S-16.3); problem 5 above.
- Before 34a: question 1 (which Settings screens come first), sketches where the mock has no screen, and problem 3 above.
- Before 31: question 10's Brave `count` cap.

**Windows swap installer**
- Before it is built: your OK on the proposed details (see the step).

**Local model extras**
- Before 12: trying a failed `--help` read again (LATER.md).
- 13 needs other hardware for full tries (QA.md).

**Everything else**
- Before 17: question 10's status tags (S-7.1 against S-7.2).
- Before 18: question 10's slot count (S-8.11).
- Before 28, 33 and 35: question 10's missing logs and engines screens (S-20.7).
- Before 35 and 36: question 1, if not already answered for 34.
- Before 28: whether model-server logs get cleaned up.
- Before 41: where releases go (C-13.1 names the old Gateway's repo), and whether to compare with the old Gateway.
- 33 and 40 need other hardware or other machines for full tries (QA.md).

## Sessions per group

| Group | Sessions |
|---|---|
| Drop-in basics | 16 to 21 (done) |
| Models already on the computer | 4 to 5 left (6 done) |
| What old settings need | 3 to 4 |
| Old bugs, second check | 2 to 3 |
| Online models | 18 to 22 |
| Windows swap installer | 2 to 3 |
| Local model extras | 16 to 22 |
| Everything else | 54 to 65 |
| **Left** | **about 99 to 124** |

These come from the features' own sizes and include your answers of
2026-11-22. Those fixes add about 2 to 4 sessions to "online models" (1 for 12's staging checks, 1 to 2
for the changes bar, a little for `reload_required`); moving 21 (problem 1)
shifts 2 sessions from "online models" to "local model extras"; the
`https` source adds 1 to "what old settings need". The menu
warns that, going by the pace so far, 150 to 250 sessions in all is more
honest.

## Things to watch

- With 38a early, every later feature must write a description and an example for each new route and refresh the committed copy. This is a small cost per feature, and it is the point: the docs never fall behind.
- With 37a early, every later feature that adds settings or checks (10, 11, 12, 13, 16, 19, 20 and others) must add each key's description and checks, so the schema and the admin routes stay complete.
- The keyless list and the this-computer-only list (feature 7) grow with every new route: 14, 21, 31 and others must mark their routes.
- Features 9 and 13 both look at the graphics cards (S-13.5 uses S-12.3's `nvidia-smi`). 9's part is built so that 13 can reuse it.
- Features 4 and 6 write the first-run settings, with speech included, long before dictation (32) exists. Feature 32 must accept what they wrote.
- After the 29 split, features 14, 18 and 21 must also cover online models. Until then the shared IDs stay marked "partly built".
- 22 comes before 10: the library's rows use model names, so 10's naming rules may touch them a little.
- 10 and 12 come in two parts: the second part builds on the first, so their partly built lines in `not-yet-built.txt` must say exactly what is left after "what old settings need".
- Feature 35 shows an error from the public address (S-3.21), which is feature 27's and comes later. This is a small follow-up.
