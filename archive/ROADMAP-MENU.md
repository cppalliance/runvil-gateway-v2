# Roadmap menu: everything left after MVP 2

Written 2026-11-20 for the owner. A menu, not a plan: pick features in any
order. Nothing here is built yet unless it says so.

## In short

- **42 features** in 9 groups, numbered for reference only. The numbers are not an order of priority.
- **Total, roughly 110 to 130 helper sessions** if each feature goes as estimated (MVP 2 took about 13). This is probably low: so far about 28 milestones fully cleared only about 62 IDs, and 805 are left. My honest range is 150 to 250 sessions.
- **Must-haves: 0 marked.** ENHANCEMENTS.md (Vinnie's list) marks none of its items as a must-have. It only says "Every item here is planned, not yet built."
- **17 features hold items of the old Gateway's contract** (COMPATIBILITY.md, what Workshop and other Runvil programs rely on): 3 to 7, 10, 11, 17, 21, 29, 31, 32, 35, 36 and 40 to 42. Feature 21's two routes have no known caller. Owner decisions that block features are listed after group I.
- Every not-yet-built ID and every ENHANCEMENTS.md ID is mapped to a feature in the appendix.

## How to read a feature

- **What:** what it does for someone using Runvil or Workshop.
- **From:** where it comes from. "Workshop needs it" means COMPATIBILITY.md
  (the old Gateway's contract, which Workshop relies on). "Spec" means
  SPEC.md, with its main IDs. "Vinnie" means ENHANCEMENTS.md.
- **Size:** small (up to one session), medium (1 to 2 sessions), large
  (3 or more). One session is about one milestone, as in MVP 2. Each
  milestone also gets its review and fixes, which are counted in.
- **Before:** features that should be done first.

Every feature also needs its stand-ins for outside services (the fake model
server, fake Hugging Face and so on; LATER.md lists the gaps), so that is
not repeated below.

---

## A. Finishing what is built

### 1. Reviews of the overnight work
- **Done 2026-11-20:** each of 8.1, 8.2 and 8.3 was reviewed by a fresh
  helper the same night (see their commits); 8.1's fixes were made
  test-first, 8.2 and 8.3 had no clear bugs.
- **What:** a fresh helper reviews milestones 8.1 (security fixes), 8.2
  (chat time limits) and 8.3 (model descriptions), which are built and
  pass their checks but are not yet reviewed. Clear bugs are fixed
  test-first.
- **From:** the working routine in CLAUDE.md.
- **Size:** small (about one session for all three).
- **Before:** nothing.

### 2. Browser tests switched back on
- **Done 2026-11-21:** run 8 passed in full; the browser tests run in the
  pre-push checks again (KNOWN-PROBLEMS.md). The real Hugging Face test
  still waits for the owner's go.
- **What:** a full run of the browser tests in Chrome that passes, then the
  tests go back into the checks before every push. 12 browser tests have
  never run. Also the one test against the real Hugging Face (a 429 MB
  download into a temporary folder), written but never run.
- **From:** KNOWN-PROBLEMS.md. Several page IDs count as built only on the
  strength of these tests (S-20.3, S-20.8, S-20.11 to S-20.13, S-20.15 to
  S-20.17), and S-20.2 and S-20.7 rest on them alone.
- **Size:** small for Claude; it needs your go for each run and your look
  at the Windows Security log afterwards.
- **Before:** nothing.

### 3. Open questions and small fixes
- **Done 2026-11-21:** your answers are recorded: OVERNIGHT-DECISIONS.md
  34 and 58 and PLAN.md questions 7 and 8 stay as built (34 and 58 may be
  proposed to the spec side); the LATER.md ideas stay on the later list.
  C-2.3 now has its outside test
  (`c2_3_a_held_back_download_does_not_delay_publication_or_answers`); only
  the speech engine's part waits for the speech engine (S-23). The C-3.7
  line is corrected: cancelling a download on shutdown is proven (now
  `s1_25_s18_29_c3_7_...`); only the outside test of the 403 for another
  computer is left (C-1.6). 64 and 69b were answered earlier the same day
  (in OVERNIGHT-DECISIONS.md). Still open: question 9 (vendor logos).
- **What:** your answers to questions already written down, and the small
  changes they lead to. Each is under an hour of work.
  - OVERNIGHT-DECISIONS.md: 34 (a gated repo answered 403 rather than 404),
    58 (a version name with spaces around it), 64 (two questions on the
    chat time limits), 69b (relative links in model cards).
  - LATER.md ideas: check a model's file before unloading the one before
    it; hide "0.0 GB" for a model not downloaded; say why tags or a model
    card are missing; a "Loading README…" line; card links that cannot open
    in Workshop's panel; the "Downloading 0%" line at every start; the
    sign-in cookie shared by every program on this computer; very short
    keys and keys with spaces; two small model-server oddities (an extra
    `Accept` header, redirects passed on).
  - PLAN.md questions kept for later: 7 (a Workshop set up with no key), 8
    (Hugging Face server errors: 502 or their own status), 9 (vendor logos).
  - C-2.3 (start answering first, load later) was built in MVP 1 but no test
    carries its name yet.
  - `not-yet-built.txt`'s C-3.7 line looks out of date: it says cancelling
    a running download on shutdown is missing, but that is built and
    proven (test `s1_25` in
    `crates/gateway-conformance/tests/downloads/cancel.rs`). The line
    should be checked and corrected (not changed by this menu).
- **From:** the project's own lists; most are questions for the spec side.
- **Size:** small (one session once you have answered).
- **Before:** nothing.

---

## B. Drop-in replacement for the old Gateway

What Workshop expects so the new Gateway can simply take the old one's
place. Features 4 to 7 and 9 are what PLAN.md calls stage 3; feature 8 is
housekeeping that fits here.

### 4. The contract's file places and old settings files
- **What:** the Gateway reads and writes its settings, logs and folders
  where the old Gateway did (`<home>\.runvil\gateway.toml` and so on),
  instead of the separate `gateway-v2` folder. A `gateway.toml` written for
  the old Gateway keeps working, including `${VAR}` and the `.env` file.
  All settings sections are read and checked.
- **From:** Workshop needs it (C-12.1, C-12.3, C-12.4, C-3.2). Spec S-2.1 to
  S-2.5, S-2.11, S-2.16 to S-2.27, S-2.29, S-2.32, S-1.12. LATER.md: a
  profile naming a model twice refused, and `max_request_mb` read.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil#72`: an older settings file stopped the Gateway at start, the reason only in the log (C-12.3).
- **Size:** large (3 to 4).
- **Before:** nothing. **Note:** once built, a trial run would use your
  real `.runvil` folder, where the old Gateway's files live. Tests stay in
  temporary folders. How you try it needs your decision first (CLAUDE.md).

### 5. Profiles and switching them
- **What:** Workshop's profile menu lists your real profiles, switching
  works, and your choice is remembered across restarts.
- **From:** Workshop needs it (C-7.1 to C-7.3, C-12.2, C-3.8). Spec S-10.26,
  S-1.2.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#30` (with 35): a new, unapplied profile set active became "No profile", and that stuck after a restart.
- **Size:** medium (1 to 2).
- **Before:** 4.

### 6. Tray, Launch at Login, installer and command line
- **What:** the tray icon with its menu (Settings, Quit), the "Launch at
  Login" entry, the installer's speech choice read at first run, the rest
  of the command line (`--config`, `--profile`, `--no-tray`, the
  `diagnostics` report), and stopping cleanly when the console window is
  closed.
- **From:** Workshop needs it (C-3.9 to C-3.11, C-3.6, C-8.3). Spec S-1.26,
  S-1.27. LATER.md's launch and log items, and letting the program that
  opens the browser outlive the Gateway (today every program the Gateway
  starts ends with it), which the tray's Settings item needs.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#2`: with no home folder, even `--help` and the diagnostics report failed.
- **Size:** medium to large (2 to 3). Tested inside the code and by you by
  hand, as CLAUDE.md allows for the tray and Launch at Login.
- **Before:** 4 and 5.

### 7. Who may connect: this computer and other computers
- **What:** programs on this computer may use a few routes without the
  key: chat and the other model routes (local models only), the model
  lists, web search, `/health` and the page (S-3.2, the spec's decision 4).
  Everything else still needs the key. Some routes refuse other computers
  (403); a fixed address can be set; optional access from the home network.
- **From:** Workshop needs it (C-10.2, C-10.4, C-1.5, C-1.6, C-8.1). Spec
  S-3.2 to S-3.6, S-2.28, S-20.1.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#26` (with 26): any program on the computer could read the saved provider keys without the Gateway's key.
- **Size:** medium (2).
- **Before:** 4.

### 8. Model servers: records, leftovers and restarts
- **What:** the Gateway keeps a record of the model servers it starts,
  stops ones left over from a crash, starts a crashed one again on the next
  request, cleans up after a load nobody waits for, and retries a failed
  connection once.
- **From:** spec S-1.13 to S-1.15, S-1.17 to S-1.20, S-1.11. WHAT-TO-STEAL
  item 2 (save the record safely).
- **Size:** medium (2).
- **Before:** best after 4 (the record's file place).

### 9. llama.cpp: newest build, updates and fallback
- **What:** the Gateway installs the newest llama.cpp release rather than
  one pinned build, picks the right build for the graphics card (NVIDIA,
  AMD, Vulkan, processor), offers updates with release notes, can switch
  builds, and falls back to the processor when the graphics card fails.
- **From:** spec section 13 (S-13.1 to S-13.42), S-1.4, S-1.6, S-1.16.
  LATER.md's install items, running on the processor, and `/admin/status`
  leaving out a model that waits for llama.cpp to install.
- **Size:** large (4 to 5).
- **Before:** 8. NVIDIA and AMD parts can only be fully tried on other
  hardware (QA.md).

---

## C. Answering chats with local models

What PLAN.md calls "the rest of SPEC". Workshop chats today; these make the
answers match Studio's.

### 10. Model names and the model list
- **What:** aliases, forgiving names (letter case, a missing quant),
  public names, `GET /v1/models/{id}`, a model's kind and description in
  the list, a model's chat template, a bare `org/repo` entry.
- **From:** Workshop needs part of it (C-5.1, C-5.2). Spec section 9
  (S-9.1 to S-9.22), S-4.1.
- **Size:** large (3).
- **Before:** 4 (aliases live in the settings).

### 11. Loading and unloading: the rest
- **What:** a request can load the model it names; several models side by
  side; unloading after idle time, with conversations saved and restored;
  "would it load?" checks; the full `/admin/status`; the progress stream
  merging fast changes.
- **From:** Workshop needs a little (C-7.4). Spec section 10 (S-10.1 to
  S-10.25, S-10.28), S-9.20, S-9.21, S-1.3. LATER.md: leftover saved
  conversation files deleted at start-up.
- **Size:** large (3 to 4).
- **Before:** 10.

### 12. Load settings and model server options
- **What:** each model's own settings (extra options, environment, request
  slots, graphics layers, flash attention, chat templates), checked before
  use, and the list of options the installed llama.cpp accepts.
- **From:** spec section 11 (S-11.1 to S-11.25), S-1.7, S-10.29.
  LATER.md: the model-server options left from milestones 2.3 and 3.2,
  among them trying a failed `--help` read again (the spec reads it once
  per program file; a question for you).
- **Size:** large (3).
- **Before:** 4.

### 13. Graphics cards, memory and fitting
- **What:** finds every graphics card, estimates how much memory a model
  needs, picks the largest context that fits, spreads a model over cards,
  retries after running out of memory, shows live card use.
- **From:** spec section 12 (S-12.2 to S-12.51), S-11.4.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil#171` (with 36): a small model got a 4,096-token context though it supports 32K, so Workshop refused it; Discover had shown it as a fit.
- **Size:** large (4 to 6). Much of it can only be tried on other hardware.
- **Before:** 12.

### 14. More request routes
- **What:** old-style completions, token counting, Anthropic Messages (for
  Claude Code), OpenAI Responses (for Codex), tokenize, `/props`,
  `/metrics`, `/slots`, llama.cpp's model routes, the version and the
  `/health` details.
- **From:** spec section 4 (S-4.2 to S-4.19), S-5.16, S-5.31, S-5.32.
- **Size:** large (3 to 4).
- **Before:** nothing (10 helps).

### 15. Request clean-up
- **What:** checks and tidying of each chat before the model sees it:
  bad fields refused with clear messages, tool and reply schemas made safe,
  structured replies, history tidying, control words disarmed, several
  answers in one reply.
- **From:** spec section 5 (S-5.1 to S-5.30), C-11.2's remaining rows.
- **Size:** large (3).
- **Before:** 14 for the Anthropic and Responses parts.

### 16. Thinking and sampling
- **What:** the makers' recommended settings filled in per model family,
  thinking switched on and off the way each model expects, thinking kept
  apart from the answer.
- **From:** spec section 6 (S-6.1 to S-6.21).
- **Size:** medium to large (2 to 3).
- **Before:** 15.

### 17. Tool-call repair
- **What:** when a model writes a tool call as plain text, the Gateway
  turns it into a proper call, in plain and streamed replies, with one
  retry. Also WHAT-TO-STEAL item 9: tests for streams cut at odd places.
- **From:** spec section 7 (S-7.1 to S-7.25). The Harness client's tests
  (C-17.1) cannot yet send tools through the real client (LATER.md).
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-harness#12`: a local model never gave several tool calls in one reply, because llama.cpp was never asked to. S-7.21 says this setting is not sent; the owner is taking it to the spec side (2026-11-21), so the Gateway stays as it is until the spec says otherwise.
- **Size:** large (3).
- **Before:** 14 and 15.

### 18. Streaming, waiting lines and stopping replies
- **What:** a fair waiting line per model, request ids, stopping a reply
  from outside, the list of replies in progress, prompt progress, a clear
  answer when a conversation is too long (and optional shortening), the
  error event when the Gateway stops mid-reply.
- **From:** spec section 8 (S-8.2 to S-8.30), S-1.24. OVERNIGHT-DECISIONS 64.
- **Size:** large (3 to 4).
- **Before:** 11 and 14.

### 19. Pictures, audio and video
- **What:** chats with pictures, recordings and short clips: checked,
  converted, fetched safely from links, and passed to models that can
  take them.
- **From:** spec section 14 (S-14.1 to S-14.41), S-1.7 (the projector).
- **Size:** large (4 to 5).
- **Before:** 12 and 15.

### 20. Adapters and helper models
- **What:** fine-tune adapters on a model, and small helper models that
  make replies faster, found and fetched with their model.
- **From:** spec S-15.1 to S-15.30, S-18.19, helper parts of S-17.17 to
  S-17.21.
- **Size:** large (3).
- **Before:** 12, 13 and 23.

### 21. Embeddings and rerank
- **What:** `POST /v1/embeddings` and `POST /v1/rerank`, with a default
  embedding model and its own controls.
- **From:** the old Gateway's contract (C-15.1, C-15.2; no known caller,
  kept by your decision 9, because Vinnie names rerank a strength). Spec
  S-15.31 to S-15.44, S-10.13, C-11.3.
- **Size:** medium (2).
- **Before:** 11 and 12.

---

## D. Finding and downloading models

### 22. Models already on the computer

*Page placement (decision 479, 2026-11-26): Model folders sit under Local, not Settings > System.*
- **What:** lists, and can load, models already in the Hugging Face cache,
  LM Studio, Ollama, Hermes and folders you choose to scan; a folder
  browser; cache sizes and clearing the Gateway's own caches; "Show in
  Explorer". The Hugging Face cache is only ever read, never deleted from.
- **From:** spec section 19 (S-19.1 to S-19.50), S-9.7, S-9.8, S-9.23,
  S-1.5, S-17.18. Left out of MVP 2 (LATER.md).
- **Size:** large (3 to 4).
- **Before:** 4.

### 23. Downloads: the rest
- **What:** downloading into a folder you choose, a speed limit, progress
  read from the disk, updates that fetch only changed files, downloads a
  request starts, the command queue, unfinished downloads listed after a
  restart, and loading with no internet when the files are already here.
- **From:** spec S-18.1 to S-18.42 (the parts left), S-17.16, S-17.22,
  S-17.31, S-17.32. LATER.md: starting offline, download log lines,
  working out the checksum while the file arrives instead of reading it
  again, and a stronger guard for the first-run download test.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-workshop#16` (with 32): dictation stopped working while a model was downloading.
- **Size:** large (3 to 4).
- **Before:** 11 and 22.

### 24. ModelScope and faster downloads (Xet)
- **What:** models from ModelScope (for users in mainland China) and
  Hugging Face's faster Xet transfers, with fallback to plain downloads.
- **From:** spec S-17.1 to S-17.3, S-17.20, S-17.23 to S-17.29, S-17.33,
  S-18.8 to S-18.11. Left out of MVP 2 (LATER.md).
- **Size:** large (3).
- **Before:** 23.

### 25. Hugging Face token, gated and private models
- **What:** save and check your Hugging Face token, download gated and
  private models, the Hugging Face relay, and "Gated"/"Private" answers.
- **From:** spec S-17.4 to S-17.12, S-17.15, S-17.30, S-17.34, S-3.8,
  S-18.4, S-18.13 to S-18.15, S-10.30, S-2.25. Left out of MVP 2.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#25`: "Test Connection" called a made-up Hugging Face token valid.
- **Size:** medium (2).
- **Before:** 26 (the token is saved encrypted).

---

## E. Settings, security and logs

### 26. Settings: staging, applying and saved keys
- **What:** read and change the settings through the Gateway: a change is
  staged, reviewed, then applied or reverted. Keys typed on the page are
  saved encrypted and never shown again; a key is made at first run if
  none is set.
- **From:** spec S-2.6 to S-2.10, S-2.12 to S-2.15, S-10.23, S-10.27,
  S-10.32. PLAN.md questions 2 and 6 (saved keys on a round trip; the key
  file on Windows).
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#24`: after Apply the page showed the new settings while the Gateway ran the old ones until a restart. `runvil-gateway#26` (with 7): saved provider keys readable by any program on the computer.
- **Size:** large (3).
- **Before:** 4.

### 27. Security extras
- **What:** several named API keys, a way for an app to check it is
  talking to the real Gateway, origin checks on every request, chosen
  websites allowed, security headers on every reply, an optional public
  address through Cloudflare.
- **From:** spec S-3.1, S-3.12, S-3.16 to S-3.22, S-2.31.
- **Size:** large (3).
- **Before:** 7 and 26.

### 28. Logs and the request monitor

*Page placement (decision 479, 2026-11-26): Logs is its own menu item (the Gateway's log and the request monitor); error messages on the page link straight to the relevant log.*
- **What:** read, follow and export the logs, with keys hidden; a monitor
  of recent requests with their prompt, reply and speed; the log viewer
  page.
- **From:** spec S-21.2 to S-21.25, S-20.36, S-3.15. LATER.md: model-server
  logs pile up, one per start (the spec may not ask for clean-up: a
  question for you).
- **Size:** medium to large (2 to 3).
- **Before:** nothing.

---

## F. Online and speech features

### 29. Online providers: the core
- **What:** connect OpenAI-style, Anthropic and Gemini accounts with your
  key; their models appear in Workshop's list; chats are translated
  between formats; the cloud model sheet is read at start-up.
- **From:** spec S-16.1 to S-16.35, S-3.7, S-8.1, S-8.31. The contract's
  C-14.1 and C-14.2 serve the cloud sheet's publisher
  (`runvil-cloud-providers`), not Workshop.
- **Size:** large (4 to 5). Fully trying it needs paid keys (QA.md).
- **Before:** 14, 18 and 26. **Note:** C-14.2 asks our sheet schema to
  equal the old Gateway's file, which the start-fresh rule forbids reading
  (PLAN.md question 5): your decision first.

### 30. Online providers: extras
- **What:** several connections of one kind, extra headers, turning a
  connection off, choosing its models, testing a connection, readable
  errors, per-connection thinking styles.
- **From:** spec S-16.36 to S-16.54.
- **Size:** large (3).
- **Before:** 29.

### 31. Web search
- **What:** `POST /v1/tools/web_search`, which the Harness client uses.
- **From:** Workshop's side needs it (C-6.1, C-6.2, C-17.1). Spec S-23.8,
  S-23.9.
- **Size:** small to medium (1).
- **Before:** 26 (the search provider's key).

### 32. Dictation (live transcription)

*The old Gateway's transcription code may be ported (the owner, 2026-11-26; spec D-153, R-95; CLAUDE.md): exactly R-95's paths at commit 52fd92d…, nothing else; first list any other file that code names and ask the owner; every read goes in OLD-GATEWAY-READS.md.*
- **What:** Workshop's dictation: speech to text over a live connection.
- **From:** Workshop needs it (C-9.1 to C-9.3). Spec S-23.1 to S-23.7,
  S-1.2. WHAT-TO-STEAL item 1: a test that another website cannot open
  the live connection.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#21`: speech worked only with an NVIDIA card (one fixed build whatever the hardware). `runvil-workshop#16` (with 23): dictation stopped during a download. `runvil-gateway#29` (with 35): removing one speech model from a profile failed with a raw error.
- **Size:** large (3).
- **Before:** 4, 5 and 23 (speech models come by pinned-link downloads,
  S-18.37, and the command queue). **Note:** PLAN.md question 4: the spec
  points to sources the start-fresh rule forbids. Also, S-23.4 fetches the
  speech program (whisper.cpp) from `cppalliance/runvil-gateway`'s release
  page, the old Gateway's repo. Both need your decision first.

### 33. Other engines (SGLang, vLLM, AMD NPU)

*Page placement (decision 479, 2026-11-26): each engine gets its place inside Settings > Engines, beside llama.cpp.*

*The owner's decision 623 (2026-11-29), two parts. (a) Now, before this feature: Settings > Engines shows, below llama.cpp, a short note listing the engines planned for later (SGLang, vLLM and AMD's NPU engine) with a line saying they are coming in a later version; no sketch needed, fitted into the current look, built with the next milestone that touches the page (sprint 20). (b) When this feature is built: the Engines list shows every engine; one that can't run on this computer is greyed out with a short reason. The note of (a) then goes.*
- **What:** one-click install of SGLang and vLLM (through WSL on Windows)
  and AMD's NPU engine, then loading models on them.
- **From:** spec section 22 (S-22.1 to S-22.25), S-18.43. Vinnie asked for
  SGLang's one-click setup by name (DECISIONS.md D-29), not in
  ENHANCEMENTS.md.
- **Size:** large (4 to 6). Needs hardware this laptop lacks.
- **Before:** 11, 12, 23 and 28.

---

## G. The web page: the rest

### 34. The Remote page

*Page placement (decision 479, 2026-11-26): providers and endpoints together on Remote, custom ones too (a local server, a proxy); endpoints are not under Settings.*
- **What:** the Remote page for online providers: the providers list,
  connecting one and adding its models, the Endpoints settings.
- **From:** spec S-20.14, S-20.19, S-20.20, S-20.26, S-20.43, S-20.7.
- **Size:** medium (2).
- **Before:** 29.

### 35. Settings, Secrets and Profiles screens

*Page placement (decision 479, 2026-11-26): Profiles is its own menu item; Settings holds System, Engines, Secrets, Security and Gateway (the Stop button, Launch at Login).*
- **What:** the "changes not applied" bar with review, apply and revert;
  Profiles; Secrets; the Settings screens (System, Gateway, Workshop,
  Dominions, Tools, About); the stop button in a browser.
- **From:** Workshop needs part of it (C-8.2's apply and revert messages,
  C-8.4, C-8.5). Spec S-20.4 to S-20.6, S-20.21 to S-20.25, S-20.27,
  S-20.28.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#27`: the Profiles heading showed twice, with a wide gap. `runvil-gateway#28`: the status line said "0 models" while the active profile had two. `runvil-gateway#29` (with 32): removing a speech model from a profile failed with a raw error and no hint. `runvil-gateway#30` (with 5): a new profile set active became "No profile".
- **Size:** large (3 to 4).
- **Before:** 4, 5 and 26.

### 36. Local and Discover extras
- **Also (the owner, 2026-11-21):** the Local page's "under 32,768 tokens" note (S-20.10), with its sketch first; the Gateway already sends it.
- **What:** "↓ Download" and publishers' pictures on Local; a model's own
  settings; llama.cpp, embedding model and cache screens; "Show in
  Explorer"; favourites; sharing load settings as a link; more Discover
  filters; low-disk warnings; finer "fits" marks; the scan-folder screen;
  "Gated"/"Private" badges.
- **From:** spec S-20.9, S-20.10, S-20.18, S-20.29 to S-20.42, S-2.30;
  the routes the page calls (C-8.5). Mostly left out of MVP 2 (LATER.md).
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil#171` (with 13): Discover showed a model as a fit that then got too small a context.
- **Size:** large (3). Each piece waits for its server feature.
- **Before:** 9, 12, 21, 22, 25.

---

## H. Vinnie's enhancements (ENHANCEMENTS.md)

ENHANCEMENTS.md says to build these three layers in this order. It marks
none as a must-have.

### 37. The complete admin API
- **What:** every setting and model entry gets its own route, with dry
  runs, revision checks so two editors never overwrite each other, write-only
  secrets, keys limited to chosen tasks, a change log, export and import,
  and comments in `gateway.toml` kept when it is rewritten.
- **From:** Vinnie, E-1.1 to E-1.23.
- **Size:** large (4 to 5).
- **Before:** 26 and 27; 29 and 32 for their entries.

### 38. Docs made from the code

*Page placement (decision 479, 2026-11-26): a new Settings > API section shows the admin API's docs made from the code (38b); it needs a sketch first.*
- **What:** an OpenAPI description, a settings schema and a docs page, made
  from the routes themselves so they never drift. WHAT-TO-STEAL item 5:
  the page's TypeScript types made from the same source.
- **From:** Vinnie, E-2.1 to E-2.5.
- **Size:** medium (2). The TypeScript part needs your OK (a library or a
  generated folder).
- **Before:** 37.

### 39. Agent tools (MCP)
- **What:** a small set of tools an AI agent can use to prepare settings
  changes, which take effect only after you confirm them on the page; keys
  never pass through the agent.
- **From:** Vinnie, E-3.1 to E-3.9.
- **Size:** large (3).
- **Before:** 37 and 38.

---

## I. Release

### 40. Linux and macOS
- **What:** the Gateway built and tested on Linux and macOS: stopping model
  servers there, file permissions, Apple Silicon, `.tar.gz` llama.cpp
  builds, and a fix to the test safeguard there.
- **From:** Workshop needs it on those systems (C-1.3, C-3.1). Spec S-1.11,
  S-1.21, S-1.23, S-1.24, S-12.7, S-13.7, S-13.12, S-19.45, S-19.47.
- **Size:** large (3 to 4). Needs those machines.
- **Before:** most of the other features.

### 41. Releases, CI and last checks
- **What:** release files in the shape Workshop's tools fetch, `--version`
  matching the release, automatic checks for Windows, macOS and Linux, the
  contract's last rule tests (standard shapes first, stable field names),
  web library security advisories (`npm audit`), other browsers (QA.md), a
  CSS size limit, and a comparison with the old Gateway if you allow it.
- **From:** Workshop needs it (C-13.1, C-13.2, C-16.1, C-16.2, C-11.2).
  C-16.3 is different: it is not a wire contract but a list of the old
  Gateway's own conventions, which the start-fresh rule forbids copying.
  No tests are planned for it; it waits for your answer to PLAN.md
  question 11.
- **Size:** medium (2).
- **Before:** most of the other features. **Note:** C-13.1 names
  `cppalliance/runvil-gateway` for releases; CLAUDE.md lets helpers push
  only to `cprevatte/gateway-v2`. Your decision.

### 42. The spec's own "later" items
- **What:** the spec puts some items on its "later" list: not built in the
  first release. Each still needs a test proving the Gateway does without
  them, as the spec says, so its ID leaves `not-yet-built.txt`.
- **From:** spec S-5.33, S-6.22, S-7.12, S-7.26, S-10.31, S-11.26, S-12.52,
  S-14.39, S-14.42, S-15.45, S-17.35, S-19.39, S-20.44, S-21.27, S-22.23;
  the old Gateway's unused routes C-15.3 to C-15.6 (your decision 9) and
  C-15.7. Also C-8.4 (what Workshop's proxy forwards): Workshop does call
  it, but the cache routes in it are on the spec's "later" list (S-19.39),
  so its test proves the rest works and those answer "not found". Its
  `/admin/` part also grows with feature 35.
- **Old bugs to test** (ISSUES-SURVEY.md): `runvil-gateway#20`: the address the Gateway prints shows only "not found" (S-20.44 is on the spec's later list).
- **Size:** small (1).
- **Before:** nothing.

---

## Owner decisions that block features

**Settled by the spec update of 2026-11-21** (SPEC-UPDATE-2026-11-21.md): several tool calls per reply (D-116, feature 17); PLAN.md question 4 and the whisper.cpp download (D-119, D-121, feature 32); question 5, the cloud sheet schema (R-69, feature 29); question 8, Hugging Face errors as 502 (D-111); question 11, the old-Gateway rules (D-101, D-118; C-16.3 and R-28 removed). Cross-site blocking (S-3.18) leaves feature 27: it is required now (D-108) and comes first in sprint 9. The `.env` reader switches to `dotenvy` (R-7, the owner, 2026-11-21).

Already-open questions from PLAN.md and elsewhere, gathered so you can
answer them ahead of time:

- **PLAN.md question 1, Settings page scope:** which screens ship first.
  Blocks 34, 35, 36.
- **PLAN.md question 10, six small spec conflicts:** can "Clear" delete a
  model file the settings name (S-19.26 against S-19.38; blocks 22); when
  a remembered download folder is dropped (S-18.24 and S-19.19 point to
  each other; blocks 22, 23); the logs and engines screens missing from
  S-20.7's address list (blocks 28, 33, 35); status tags that look
  inconsistent (S-7.1/S-7.2, S-16.2/S-16.3; blocks 17, 29); which slot
  count applies in S-8.11 (blocks 18); Brave's search `count` capped at 20
  while `max_count` allows 255 (blocks 31).
- **PLAN.md question 11, rules that refer to the old Gateway** (R-4, R-6,
  R-7, R-16, R-17, R-20, R-26, R-28, R-53, R-69 and C-16.3): until you
  update DECISIONS.md, helpers drop the "match the old Gateway" parts.
  Blocks C-16.3 in 41, and touches 29 (R-69, the sheet schema).
- **Questions 2, 4, 5 and 6**, and the notes in features 4, 29, 32 and 41,
  as written there.
- **Open spec question, several tool calls per reply** (old bug
  runvil-harness#12, ISSUES-SURVEY.md): a local model never gives several
  tool calls in one reply, because S-7.21 does not pass that setting to
  llama.cpp. The owner is taking it to the spec side (2026-11-21); the
  Gateway stays as it is until then. Blocks that part of 17.
- **Feature 3's questions** block nothing large; each changes a small part
  of what is built.

---

## Not on the menu: ideas outside the spec

These are not in any spec document, so they need your call before they go
anywhere (R-3, the rule that the builder builds only what the documents
describe):

- your mock's extras: likes, downloads and age on Local rows, every
  quantization in a local model's details, parameter counts;
- WHAT-TO-STEAL: splitting the page's `core` into two layers (6a), giving
  each route only its part of the shared state (4), an optional test
  feeding the event splitter every possible cut (9), sweeping away
  temporary files left by a crash (2), a later merge of Workshop's server.

## Already done (so nothing looks dropped)

- **ENHANCEMENTS.md:** none of its 37 items (E-1.1 to E-3.9) is built.
  Related work from Vinnie that is done: every route, screen and page part
  signs itself up (milestone 4.1); a body with no type is still read, as
  E-1.6 asks (8.1).
- **WHAT-TO-STEAL-CHECK.md:** done: 1 (cross-site tests; JSON-only bodies,
  by your call, 8.1), 2 (safe saves), 3 (time limits, 8.1 and 8.2), 4
  (organised by feature), 6b to 6e (shared state, clean-up, styles and tests
  beside the code), 7 (guardrails), 8 (cheap progress). Left: 5 (feature 38),
  9 (feature 17), the live-connection test (feature 32), the CSS limit (feature
  41), 6a and 4's state idea (above).
- **LATER.md:** done: model descriptions (8.3); chat time limits for local
  chats (8.2). Every other entry is in a feature above, except two that need
  no work: the Harness client's tests built with this repo's toolchain
  (your choice) and a llama-server found on `PATH` being used before
  installing one (as the spec designs).
- **KNOWN-PROBLEMS.md:** the account lockout is avoided with the prepared
  Chrome profile, and your Security-log checks were clean; left: feature 2.

---

## Appendix: every ID and its feature

All 805 IDs in `not-yet-built.txt`, which include the 37 ENHANCEMENTS.md
IDs (E-1.1 to E-3.9). One row per spec section. A star
(*) marks a "partly built" line; its features build the part left. "1 to 5"
means every ID from 1 to 5 in that section, all of which are on the list;
IDs not shown are already built. Several features after an arrow means the ID
is shared; it leaves the list when the last of them is done.

| Section | IDs → feature |
|---|---|
| S-1 | 1* → 4, 5, 6, 8; 2* → 5, 23, 32; 3* → 11; 4* → 9, 11; 5 → 22; 6 → 9; 7* → 12, 8, 19; 11* → 8, 40; 12* → 4; 13 to 15 → 8; 16 → 9; 17 → 8; 18* → 8, 10; 19, 20* → 8; 21, 23 → 40; 24* → 18, 40; 26 → 6, 35; 27 → 6 |
| S-2 | 1 to 5 → 4; 6 to 10 → 26; 11 → 4; 12 to 14, 15* → 26; 16 → 4; 17 → 4, 22; 18 to 24 → 4; 25* → 4, 25; 26, 27 → 4; 28 → 7; 29 → 4; 30 → 36; 31 → 27; 32 → 4 |
| S-3 | 1* → 27; 2* → 7; 3* → 7, 6; 4 → 7; 5* → 7, 27; 6* → 7, and each new route's feature; 7 → 29; 8* → 25; 9* → 11, 23; 11* → 11, 14; 12 → 27; 15* → 26, 28; 16 to 22 → 27 |
| S-4 | 1* → 10, 11, 14, 29; 2 → 14; 3* → 15, 16, 17, 18, 19; 4 to 15, 18*, 19 → 14 |
| S-5 | 1 to 12, 13*, 14, 15 → 15; 16* → 14; 17 to 30 → 15; 31, 32 → 14; 33 → 42 |
| S-6 | 1 to 12, 13*, 16 to 20, 21* → 16; 22 → 42 |
| S-7 | 1 to 11 → 17; 12 → 42; 13 to 25 → 17; 26 → 42 |
| S-8 | 1* → 29; 2*, 3, 4 → 18; 5* → 11, 14, 18, 29; 6* → 14, 29; 7* → 18; 8* → 14, 18; 9 to 30 → 18; 31 → 29 |
| S-9 | 1*, 2* → 10; 3 → 29, 32; 4*, 6 → 10; 7*, 8* → 22; 9*, 10*, 11*, 12, 13, 14*, 15, 16*, 17*, 18, 19 → 10; 20, 21 → 11; 22 → 10; 23 → 22 |
| S-10 | 1*, 2, 3*, 4*, 5*, 6, 7, 8*, 9*, 10*, 11*, 12 → 11; 13 → 21; 14 to 21, 22* → 11; 23* → 26; 24*, 25 → 11; 26 → 5; 27 → 26; 28* → 11; 29 → 12; 30 → 25; 31 → 42; 32* → 26 |
| S-11 | 1, 2*, 3* → 12; 4* → 13; 5 to 7, 8*, 9, 10, 11*, 12, 13*, 14 to 25 → 12; 26 → 42 |
| S-12 | 2 to 5 → 13; 7 → 40; 9*, 10*, 11 to 51 → 13; 52 → 42 |
| S-13 | 1*, 2, 3*, 4*, 5, 6 → 9; 7* → 9, 40; 8*, 9, 10 → 9; 12* → 9, 40; 16 to 40, 41*, 42 → 9 |
| S-14 | 1 to 38 → 19; 39 → 42; 40, 41 → 19; 42 → 42 |
| S-15 | 1 to 28, 30 → 20; 31 to 44 → 21; 45 → 42 |
| S-16 | 1 to 35 → 29; 36 to 54 → 30 |
| S-17 | 1, 2 → 24; 3* → 24, 25; 4*, 5*, 6 to 12, 15* → 25; 16* → 23; 17* → 23, 24, 20; 18* → 22; 19* → 22, 20; 20* → 24; 21* → 22, 20; 22 → 23; 23 to 29 → 24; 30 → 25; 31, 32 → 23; 33 → 24; 34 → 25; 35 → 42 |
| S-18 | 1* → 23, 22, 24; 2* → 23, 20, 22; 4* → 25; 6*, 7 → 23; 8 to 11 → 24; 12 → 23; 13*, 14 → 25; 15* → 23, 25; 19* → 20; 22 to 27 → 23; 28, 29* → 23, 24; 30 to 33, 34*, 35*, 36 to 42 → 23; 43 → 33 |
| S-19 | 1, 2, 3*, 4 to 6, 7*, 8 to 13, 14*, 15 to 23 → 22; 24*, 26* → 22, 23; 27 → 22; 28* → 22, 23; 29 to 38 → 22; 39 → 42; 40 to 44 → 22; 45 → 22, 40; 46 → 22; 47 → 22, 40; 48 to 50 → 22 |
| S-20 | 1* → 7; 2* → 2, 35, 36; 4* → 35; 5* → 35, 36; 6* → 35; 7* → 2, 34, 35; 9*, 10* → 36; 14 → 34; 18* → 36; 19, 20 → 34; 21 → 35; 22 → 35, 5; 23 to 25 → 35; 26 → 34; 27, 28 → 35; 29* → 36, 34, 35; 30 to 35 → 36; 36 → 28; 37 to 42 → 36; 43 → 34; 44 → 42 |
| S-21 | 2 to 10, 14 to 25 → 28; 27 → 42 |
| S-22 | 1 to 22 → 33; 23 → 42; 24, 25 → 33 |
| S-23 | 1 to 7 → 32; 8, 9 → 31 |
| C-1 | 3* → 40; 5*, 6 → 7 |
| C-2 | 3 → 3 |
| C-3 | 1* → 40; 2* → 6, 4; 6* → 6, 4, 5; 7* → 7; 8* → 5; 9, 10 → 6; 11 → 6, 32 |
| C-5 | 1* → 10, 29, 32; 2* → 10 |
| C-6 | 1, 2 → 31 |
| C-7 | 1*, 2*, 3 → 5; 4* → 11 |
| C-8 | 1* → 7; 2* → 35; 3* → 6; 4 → 35, 42; 5* → 35, 36 |
| C-9 | 1 to 3 → 32 |
| C-10 | 2*, 4 → 7 |
| C-11 | 2* → 41, and each feature's feature; 3* → 21 |
| C-12 | 1 → 4; 2 → 5; 3, 4 → 4 |
| C-13 | 1, 2 → 41 |
| C-14 | 1, 2 → 29 |
| C-15 | 1, 2 → 21; 3 to 7 → 42 |
| C-16 | 1 to 3 → 41 |
| C-17 | 1* → 31, 17 |
| E-1 | 1 to 23 → 37 |
| E-2 | 1 to 5 → 38 |
| E-3 | 1 to 9 → 39 |
