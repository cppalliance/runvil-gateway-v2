# Plan: MVP 2, the Local page (stage 2)

**Approved by the owner on 2026-11-19, with the changes and answers in "The owner's decisions" below.** Sprint 4 is under way; each milestone has a status line below. A fresh session starts sprint 4 from this file. Rules for every session are in [CLAUDE.md](CLAUDE.md); MVP 1's plan and results are in [PLAN.md](PLAN.md). Written from the spec at `C:\Users\cleanroom\Documents\gateway-spec` (the same checkout MVP 1 used) and the owner's design mock (gist `f5716694…`, revision `a1793bd`, 2026-09-18).

## Summary

MVP 2 adds one web page to the Gateway: **Local**. On it you can:

- see the models on this computer, and which one is loaded;
- search Hugging Face for models and download one, with a progress bar and a cancel button;
- load and unload models. The loaded model is the one Workshop's model picker offers.

The page opens in two places:

- **In a browser:** double-click `runvil-gateway.exe` while the Gateway is running, and the page opens signed in.
- **In Workshop:** Workshop's Gateway panel shows the same page, starting on Local.

**First, the server's structure (your decision from Vinnie, 2026-11-19).** No file may list every route, page, screen or part. Each one signs itself up with a general registry, and the server finds it there. Today's Gateway does not fully work this way (see "Everything registers itself" below). So MVP 2 starts by changing that, with tests, before any of the Local page is built.

It is built in four sprints (numbered after MVP 1's four):

| Sprint | Name | What you can try at the end |
|---|---|---|
| 4 | The registry, then the empty page | Workshop connects and chats exactly as before, and the page opens in a browser and in Workshop's panel, with the title bar, the left menu and your computer's memory, disk and processor shown |
| 5 | Your models | Qwen3-4B is listed; unloading it removes it from Workshop's picker, loading it brings it back |
| 6 | Find and download | Search Hugging Face, download a small model with progress, cancel and resume, load it, chat with it in Workshop |
| 7 | Finish | Remove from disk, a full test with real downloads, a review, and your final try |

**You test in Workshop at the end of each sprint** (four times), not after each milestone. Each milestone still ends with tests, a review and a short note.

**Right after MVP 2: model descriptions.** Showing a model's description (its Hugging Face "model card") is left out of MVP 2 by your decision. It is the first item planned after MVP 2 (see "Next, right after MVP 2" and LATER.md).

**What the page follows.** Your mock gives the look: dark colours, orange accent, title bar, narrow left menu, list on the left, details on the right. The spec gives the behaviour and the safety rules. Where they differ, the spec wins, because R-70 says the mock is "adjusted only as SPEC section 20 says". The differences are listed under "1. Your mock and the spec" below.

**Tools.** The page is written in TypeScript. Section 3 lists every new tool and library with its license. Every library that goes into the Gateway or its page is on the allowed list. Two tools that only run here and never ship are not (npm and the browser the tests drive). **On 2026-11-19 you allowed npm and Google Chrome (already installed), as tools only, instead of Edge.** They may run on this laptop for building and testing, but nothing from them may end up in the Gateway, and every library that goes into the Gateway or its page must still have one of the allowed licenses. Milestone 4.1 does not need them.

**Time.** About 12 to 19 Claude sessions (roughly 19 to 38 hours of Claude's work). MVP 1 was estimated the same way and finished in 3 days, so the lower end is likelier. Your time is about 4 to 7 hours, spread over the sprints.

**The owner's decisions (2026-11-19).** You approved the plan with these changes:

- **Hardware figures stay.** The page keeps the computer's memory, disk and processor figures, because "Fits my machine" depends on them.
- **No model descriptions in MVP 2.** The model description (model card) is left out of MVP 2. It is the first item after MVP 2.
- **Testing.** You test in Workshop at the end of each sprint, not after each milestone.
- **Your answers to the six questions** (section 4): you accepted every suggestion.

**The owner's answers at the end of sprint 4 (2026-11-19).** Yes to all three:

- **Licenses inside Playwright.** Playwright's bundled code under Blue Oak 1.0.0 (minimatch) and CC-BY-4.0 (caniuse-lite) is accepted, as a test tool only. Nothing from Playwright goes into the Gateway or its page.
- **Slow graphics check.** While the graphics check has not answered, the page shows the figures without graphics memory, and `/admin/system` gives the note "llama-server --list-devices has not answered yet". The owner accepts this wording.
- **Order of page parts.** Page parts may say what order they appear in, so the four figures show in the spec's order. Added to the plan.

**Browser tests switched off (2026-11-19).** Starting Chrome with a fresh profile for the browser tests made failed Windows sign-ins and locked the account (KNOWN-PROBLEMS.md). The browser tests are off, in the pre-push checks too, until the owner approves a fix and its proof.

---

## Everything registers itself

### What today's Gateway does

**Half of it.** The part that answers requests is already general: it looks each request up in a table and never names a particular route. But two things go against the new rule:

- **One file lists every route.** `crates/gateway/src/http/routes.rs` holds a single list of all seven routes the Gateway serves (`/health`, `/v1/models`, `/v1/chat/completions`, `/admin/profiles`, `/admin/status`, `/admin/progress`, `/shutdown`). Adding a route means editing that file.
- **The dispatcher knows one route by name.** Chat has a special case in the dispatcher. Also, the answers for profiles, status, progress and shutdown sit together in one "admin" file, not with the part of the Gateway they belong to.

The same file also lists llama-server's own routes, which the Gateway refuses on purpose (S-4.16). They are not the Gateway's routes, but under the new rule they move to the llama.cpp part, which signs them up as "refused".

This fits the spec. R-25 asks for "one route registry" whose areas each own and declare their routes. Vinnie's rule adds that nothing collects them by hand.

### The change (milestone 4.1, before the Local page)

- **A general registry.**
  - Each part of the Gateway signs up its own routes in its own file: chat in the chat part, the model list in the llama.cpp part, shutdown in the stop part, and so on.
  - Each route says:
    - its method;
    - its path, which may have named pieces such as `{owner}` or a final "rest of the path";
    - who may call it;
    - the code that answers it.
- **A general dispatcher.**
  - It finds the route in the registry and runs the checks the route asks for.
  - It then calls the route's code. Chat is no longer a special case.
  - The "not found" and "method not allowed" answers come from the registry too.
- **Nothing for you to see.** Workshop and every outside test behave exactly as before. That is how we know the change is safe.
- **Tests:**
  - every one of MVP 1's outside tests passes unchanged;
  - the registry finds each of today's routes with the same method and access as before;
  - two parts signing up the same method and path stop the Gateway at start with a clear message, tested;
  - paths with named pieces, and "method not allowed", are tested;
  - a new architecture check in `xtask` fails if the dispatcher names any particular part of the Gateway, or if a route is signed up outside its own part's folder.

### The Local page works the same way

- **Screens sign themselves up.** Each screen (Local; Discover; later Remote, Profiles and so on) gives:
  - its address (`#/local`);
  - its menu entry and icon, if it has one;
  - its title;
  - whether it shows in a browser, in Workshop's panel, or both;
  - the code that draws it.

  The left menu and the address handling are built from what has signed up. That is why MVP 2's menu shows only Local: nothing else has signed up yet.
- **Parts of the frame sign themselves up too:** the hardware pills, the download bar and the notices. Each part says where it goes (title bar, top of the screen) and what it needs. Each part keeps its own timer for asking the Gateway (for example every 5 seconds), so no file lists every timer.
- **No list of files either.**
  - Each screen or part lives in its own folder with a `register.ts`.
  - The build step finds every `register.ts` by itself and includes it. No hand-written file imports them all.
  - A check fails if a screen or part is imported by name from elsewhere.
- **The page's files.** The page's files are served from one route. The built folder is packed into the Gateway at build time from the folder's contents, so no file lists the page's files either.

The one place parts are still named is Rust's own module tree (each folder is declared to the compiler, `mod chat;`). That is how the language finds code, not a list of routes. The architecture check keeps the dispatcher itself free of any part's name.

## 1. Your mock and the spec

**From your mock (the look):**

- **Colours and type:**
  - dark background, panels and lines;
  - the orange accent;
  - green for the Local tab and selection, orange for Discover;
  - the system font (nothing loaded from outside);
  - rounded corners.
- **Layout:**
  - title bar about 58 px tall;
  - left menu 56 px wide, widening to 150 px with the › toggle;
  - list on the left (about 38 % of the width), details on the right.
- **Elements and wording:**
  - the list rows and filters;
  - the details panel;
  - the fit badges;
  - Discover's search box, sort menu, type chips and format box;
  - the "Fits my machine" switch;
  - the quantization table with "Recommended";
  - the download bar in the title bar;
  - the "Scroll sideways for more" hint on wide tables (with the model description, after MVP 2).
- **Calculations:**
  - the fit badges (needed memory = size × 1.2);
  - "Recommended";
  - "Fits my machine".

  The spec copies these from your mock.

**From the spec (the behaviour and the safety rules):**

- **Name and mark.** The product is "Runvil Gateway" with the Runvil icon. The mock says "PromptForge Gateway" with a "P" mark.
- **Data comes from the Gateway.**
  - Your mock calls Hugging Face straight from the browser; the page asks the Gateway instead (R-74).
  - Your mock has 9 sample models and made-up hardware numbers. They are removed (R-84).
  - Hardware numbers are read only. Your mock lets you edit them in pop-up boxes; those are removed (R-82).
- **Addresses.** Each screen has an address, such as `#/local` and `#/discover`, so Workshop can open Local and the browser's Back button works. Your mock has none.
- **Safety (R-73 to R-85):**
  - no script inside the page itself;
  - every name and error is shown as plain text;
  - model descriptions are cleaned before they are shown (after MVP 2, when descriptions are shown);
  - strict browser protections;
  - no keys in the page.

  Your mock's cleaner misses several cases (for example `javascript:` links written in Markdown), so the page uses the spec's cleaning rules instead.
- **Behaviours the mock leaves out:**
  - load progress, "Loading…" and "Downloading…" on rows;
  - the "Unloaded X to make room" note;
  - a failed model's error;
  - green and red notices;
  - the confirmation panel before removing;
  - the downloads' finished, failed and cancelled notices.

**Where they disagree** (the spec wins in each case, under R-70):

| Topic | Your mock | The spec |
|---|---|---|
| A model's details on Local | Every quantization of the model, each with a Download button that does nothing | One row: its quantization, size, fit badge, and Load or Download |
| Local list rows | Likes, downloads and age on the right | Not listed (S-20.9) |
| Details extras | Parameters, a short blurb and a sample description | "Vision" and "<n>k context" from the model's file (S-20.10) |
| Removing | At once, with no question | The page asks first and says how much it frees (S-20.12, S-20.13) |
| "✓ Downloaded" in Discover | Matched by name | Matched by the library's record of the repo |
| "No disk space" | The quantization's size | Everything the download fetches, including the vision part |
| "<n> parts" | Counts files | Read from the file name (`-00001-of-<n>`) |
| Where pictures come from | Vendor logos chosen by name | The publisher's picture from Hugging Face, else the page's own mark |
| Discover's own Local/Remote tabs | Yes | Not needed: Local and Remote become separate pages (your decision) |

**Where the spec disagrees with your newer decisions:**

- **Separate Local and Remote pages.** S-20.7 still describes one "Model hub" with Local and Remote tabs and a menu of Model hub, Profiles, Secrets and Settings. Your decision of 2026-11-18 makes Local and Remote separate pages. DECISIONS.md does not record it yet. Question 4 confirms the details. You may want to record it on the spec side.
- **Progress inside Workshop's panel.** The contract (C-8.2) says the page in Workshop's panel "shows no progress of its own". The spec (S-20.4, S-20.11, S-20.18) shows load and download progress on the model's own row there, and hides only the overall progress line. You chose the spec's reading (question 5).

**Things neither the mock nor the spec covers, which I settle the minimal way** (tell me if you disagree):

- **The left menu shows only Local in MVP 2.** Remote, Profiles, Secrets and Settings appear when they are built. There are no greyed-out placeholders.
- **No vendor logos.** The hardware pills use plain icons. The mock's NVIDIA leaf would be wrong on this Intel laptop anyway. This also leaves PLAN.md's logo question (9) for later.

## 2. Sprints, milestones and what you can try

Every milestone ends as in MVP 1:

- tests pass;
- a short note on what the Gateway now does;
- a review by a fresh helper;
- fixes made test-first;
- all the local checks pass;
- a commit and push.

**Sprint 4: The registry, then the empty page**

- **4.1 The registry** (before anything of the Local page). The change described in "Everything registers itself": routes move to their own parts and sign themselves up; the dispatcher becomes general; the new tests and the architecture check are added. Nothing new is served.
  - Its check by hand is part of the sprint-end test: Workshop connects, lists Qwen3-4B and chats exactly as before.
  - **Status (2026-11-19): done.** Reviewed; no clear bugs. The review tightened the architecture check (five gaps, each fixed test-first).
- **4.2 Tools** (npm and Google Chrome, allowed by you on 2026-11-19 as tools only, section 3).
  - A `web` folder for the page, with TypeScript, esbuild and Playwright.
  - The checks before every push gain:
    - the TypeScript type check;
    - the browser tests;
    - a license check of every web library;
    - a check that the built page matches its source;
    - the 500-line limit for TypeScript files;
    - the ID check reading the browser tests;
    - the page's own registry checks (above).
  - First, a look at Workshop's own code, to see how its panel frames the page, before anything depends on it.
  - **Status (2026-11-19): done.** Reviewed: one clear bug (an interrupted browser test left its Gateway running), fixed test-first, plus a flaky test fixed and two check gaps closed. Playwright, a test tool, carries bundled code under Blue Oak 1.0.0 (minimatch) and CC-BY-4.0 (caniuse-lite), neither of which ships: accepted by the owner, 2026-11-19. Workshop's panel serves the page from Workshop's own address under its own policy, so the page's framing protections do not block it (`web/WORKSHOP-PANEL.md`). The `web` folder, the type check, `cargo xtask web-check` and the browser-test harness (Chrome, a Gateway per test in a temporary folder, the stand-in Workshop) are in place and in the pre-push checks.
- **4.3 Serving and signing in.**
  - The Gateway serves the page at `/config/`, with the spec's browser protections.
  - The sign-in link (`/auth?key=…`) sets a cookie the browser keeps.
  - A second launch of `runvil-gateway.exe` opens the page in your browser. `--print-url` and `--browser` work as the contract says.
  - **Status (2026-11-19): done.** Reviewed: no clear bugs against the spec; a launch that had to wait for a Gateway still starting no longer opens a browser (C-3.5 says "a live one"; Workshop expects silence), fixed test-first with smaller fixes. The Gateway serves the page (still the 4.2 placeholder) and the Runvil icon at `/config/` with S-3.13's protections, to programs on this computer without a key; `/auth?key=…` sets the sign-in cookie, which counts in place of the key on every route from the page itself; a second launch opens the page signed in (`--print-url` prints the address instead, `--login` does nothing); `--print-url` and `--browser` work on a launch that serves. New library: hmac 0.13 (MIT OR Apache-2.0). Tests never open a browser: test builds record the address instead.
- **4.4 The frame.**
  - The page's registry of screens and parts.
  - The title bar, the left menu and the screen addresses, built from it.
  - The two ways of opening the page (browser, or Workshop's panel through its message bridge).
  - The error notices and the "not signed in" message.
  - The four hardware pills (graphics memory, memory, free disk, processor) from the new `/admin/system`.
  - **Status (2026-11-19): done.** Reviewed: no clear bugs against the spec; fixed test-first: a hanging device list no longer blocks `/admin/system` (it answers within 6 s, with `gpu_note` "llama-server --list-devices has not answered yet" until the cards are known: accepted by the owner, 2026-11-19), and a lost reply no longer freezes the pills. Plus bridge tests and origin fixes. `GET /admin/system` (new `system` area) reports the processor, memory and the least free drive among the Gateway's own folders through `windows-sys` (two new features, `Win32_System_SystemInformation` and `Win32_Storage_FileSystem`; no new library), and the graphics cards from the model server's `--list-devices` (detected again when over 5 seconds old); key holders get the folder as `""`. The page has its registries of screens and parts, the hash router (an unknown address opens `#/local`), the title bar with the Runvil icon and "Runvil Gateway", the rail (only Local), the four hardware pills (each its own 15-second timer, asking only while showing), the notices, the "can't reach" banner and the "not signed in" message, in a browser and in Workshop's panel through the bridge (inert without a good bridge). The Local screen's list is empty until sprint 5. Browser tests in both modes; the sign-up check now reads only the page's sources, so a browser test can check the registries. Review: no spec mismatches; fixed test-first: a slow or hung device list no longer holds up `/admin/system` (one detection runs by itself, a request waits for it at most 6 s), a reply that never comes no longer stops the pills, the bridge origin is read as the browser writes origins, and a panel page opened on its own waits for Workshop. Workshop unloads a hidden panel (`web/WORKSHOP-PANEL.md`).
- **Try it:**
  - In a browser: with Workshop running, double-click `runvil-gateway.exe` in `%LOCALAPPDATA%\Runvil`. The page opens, titled Runvil Gateway, with your memory and disk shown and an empty Local list.
  - In Workshop: open the Gateway panel. The same page shows, on Local.

**Sprint 5: Your models**

- **5.1 The list.**
  - `GET /admin/library` lists the settings file's model and every model the Gateway downloaded into its models folder.
  - `GET /admin/model-info` reads a model file's header for "Vision" and its context.
  - **Status (2026-11-19): done.** Reviewed; fixed test-first: a hostile model file can no longer build a huge list of names (each name kept once, long ones never); a settings file spelled another way (`/` or `\`, `.` or `..`) is no longer listed twice; both routes now wait at most 10 seconds in all for a slow disk and then answer with what is known, never starting a stuck read twice; a failed disk task answers 500 `blocking_task_failed` instead of an empty list; a name shared by two files finds the loaded one first; folders are read in name order; the header-memory test now proves it. The new `library` part signs up both routes (for this computer only, with the key or the sign-in cookie). `GET /admin/library` lists the settings file's models, then every version the Gateway downloaded into its models folder (each download record whose files are all there, without a cancel mark), each once, with its title, author, quant, size, files, state and error; programs holding the key get no paths (files `""`, paths in errors `<path>`, a model named by its path as a `loc:` code). `GET /admin/model-info?model=` gives a model's vision (a recorded projector), embedding, quant, native context (from its GGUF header, read with limits and remembered while the file is unchanged), size and load settings. A cut-off, random or hostile model file never crashes or holds up the Gateway: its values read as unknown. No new library. Six choices recorded in OVERNIGHT-DECISIONS.md (8 to 13), among them: `recommended_sampling` is left out, and a repo not on the computer is "not found" for now.
- **5.2 Load and unload.**
  - `POST /admin/load-model`, `POST /admin/unload-model` and `GET /admin/load-progress`.
  - Loading a model unloads the one before it. The spec's default is one loaded model at a time.
  - A model found in the models folder loads with 32,768 tokens and half-size (8-bit) conversation memory, or its own maximum when that is smaller (your answer to question 1, over S-11.4's 8,192).
  - **Status (2026-11-19): done.** Reviewed; fixed test-first: a load from the page and the start-up profile can no longer both start the same model (checking and beginning a load is one step); the order is now the spec's (room is made, then the file is looked for; checking first is on LATER.md as an idea for you); `was_loaded` is true when a half-started model server is stopped; a model reads `loading` while room is made for it, so an unload then cancels it and a chat is told it is loading; a load whose caller goes away keeps going (now tested); the loaded bytes never go back; a model whose header was slow to read gets 60 s more at load time, and one whose maximum stays unknown loads with the model server's own context. The `llama` part signs up three routes (for holders of the key or the sign-in cookie): `POST /admin/load-model` loads a model named by its name, location code or public name; a model already loaded is answered at once; otherwise, one decision at a time, the other loaded model is unloaded to make room (one model at a time, the spec's default; a model answering a chat is never unloaded, and the load is then refused with 503 `model_busy`), its files are downloaded first when missing (the Gateway's own Hugging Face token only for the sign-in cookie), and the answer comes when it is ready, naming the models unloaded. `POST /admin/unload-model` stops a model's server, or cancels its load; it is refused with 409 while the model answers a chat, unless `force`. `GET /admin/load-progress` gives a model's phase, bytes loaded, total and fraction, and the progress line says `Starting <name> <p>%`; the bytes loaded are an estimate from the model server's memory on this computer (what goes to the graphics card is not seen), the fraction never goes above 1 or back during a load, and is 1 once ready. Workshop's model list shows only ready models, so a model leaves it when unloaded and comes back when loaded. A downloaded model loads with 32,768 tokens or its own smaller maximum, at 8 bits. Programs holding the key get a model named by its location as its location code in all three answers, and paths in load-progress's error replaced with `<path>` (S-3.9, S-3.10). Eight choices recorded in OVERNIGHT-DECISIONS.md (14 to 21), among them: a load keeps going when its caller goes away (Workshop's panel stops waiting after 30 s). No new library (one more `windows-sys` feature, `Win32_System_ProcessStatus`, to read a model server's memory).
  - **Real-model run (2026-11-19):** build `b12503` and `Qwen3-1.7B-Q4_K_M.gguf` (both matched their published digests), in a temporary folder deleted afterwards. All 9 real-model tests passed, one at a time, in about 71 s, among them the new one: the model unloads (it leaves the model list), then loads again in about 4 s while its estimated loaded bytes grow (to about 2.1 GB, above the 1.28 GB file: the estimate counts more than the file), and comes back in the list at 8,192 tokens. After the review's fixes, all 9 passed again in about 68 s, alone, with the files downloaded again and checked, the folder deleted afterwards.
- **5.3 The Local screen.**
  - The list with its All, Downloaded and Available filters.
  - The details panel with its fit badge.
  - Load and Unload with progress.
  - **Status (2026-11-19): done.** Reviewed; fixed test-first: a model loaded before no longer shows "Loading… 100%" then 0% (a percentage only while downloading or loading, 100 % only when ready, never going back); a load whose answer Workshop stopped waiting for (30 s) is followed by its progress to the end, without a false "Can't reach"; after a load or unload the page waits at most 10 s for the list, then its buttons work again (the calls themselves keep no time limit, S-20.4); a failing model-info leaves the tags out with no notice, and a model not downloaded shows "0.0 GB" and the badge the rule gives, both as S-20.10 is written (the conductor's decision; the other readings are on LATER.md as ideas for you); the panel updates its words in place, so a click is never lost; a progress refusal is shown once; "Unload" during a load cancels it (S-10.9); the pills and the badge share one `/admin/system` call every 15 s. The Local screen lists the models from `GET /admin/library` (asked every 5 s while showing, redrawn only when the answer changed) with the All, Downloaded and Available filters and the count; each row shows the page's own mark, the title (cut at 30 characters, whole on hover), the author, "● Loaded" and "Loading…" or "Downloading…". The selected model's panel shows its title, author, "Vision" and "<n>k context" (asked once per selection), its quant, size in GB and the fit badge from the pills' memory figures, then "Load", "✓ Loaded" or "Loading… n%", "Unload" while loaded, "File not found" or a failed model's error. Load and Unload send only the model's name; while loading, progress is asked every 0.7 s; afterwards the list and the pills ask again, and "Unloaded <names> to make room." is shown when the Gateway made room. Built the new way (OVERNIGHT-DECISIONS.md 2 to 5, 22 to 30): shared state in `web/src/services/`, every timer and watcher stops when the screen closes, the logic tested beside its code by Node's test runner (70 Node tests in all), and `cargo xtask web-check` now enforces the import direction and the tests beside the code. A loaded model may read "Partial offload": the free graphics memory it is compared against is already partly its own (the spec's rule, kept). Not yet: publishers' pictures, "↓ Download" and "Remove from disk" (sprints 6 and 7). **The browser tests for this screen are written (`web/tests/local.spec.ts`, both modes) but not run**, as the browser tests are switched off; the existing browser tests were adjusted for the list's new calls. No new library.
- **Try it:**
  - Qwen3-4B is listed as loaded.
  - Unload it: it leaves Workshop's model picker.
  - Load it: the page shows "Loading… n %", and it comes back in the picker.

**Sprint 6: Find and download**

- **6.1 Hugging Face through the Gateway.**
  - Search.
  - A model's page.
  - (Its description, the README, is left for after MVP 2.)
  - Its list of quantizations, with sizes and what is already downloaded.
  - **Status (2026-11-19): done.** Reviewed: no clear bugs; fixed test-first to follow the spec: every version gets its row (no cut at 256 labels); the version list keeps only S-17.3's limits (15 s to connect, 60 s per read), search and model pages the spec's 30 s; any projector on the computer counts as nothing left to fetch; `limit` is checked strictly; answers are always JSON with `nosniff` and the browser protections; one shared HTTP client; a token never shows in debug output; the size limits are safety nets that fail with the spec's error (OVERNIGHT-DECISIONS.md 31, 32 and 36 for you to confirm). The new `hf` part signs up three routes (this computer only, key or sign-in cookie): `GET /admin/hf/search` checks its fields (each once, within its set) and passes Hugging Face's answer back unchanged; `GET /admin/hf/model/{owner}/{name}` passes back the model page with its files' sizes (`?blobs=true`); `GET /admin/hf/model/{owner}/{name}/versions` lists the repo's versions (quant labels and the preferred one read from file names, helper files left out, the projector chosen), largest first, with their sizes and what the models folder already holds (downloaded, partly downloaded and what is left, an unfinished download that can resume, an update). Each call uses the caller's own `X-Runvil-HF-Token`, else the owner's token for the page's cookie only (never for programs holding the key), sent only to the Hugging Face address and never logged. Search and model pages get 30 seconds in all; answers are read with size limits far above real ones, so a silent, huge or broken answer is an error answer, never a stuck Gateway. Bad owners and names (encoded `/` or `\`, `..`) are refused before anything is sent; the cookie counts only from the page itself (tested on all three routes). The fake Hugging Face gained the search, model pages and publishers' pictures (404). Not yet: the README route (after MVP 2), the Hugging Face cache, helper files' sizes and the list read from the disk when Hugging Face cannot be reached. No new library. Six choices recorded in OVERNIGHT-DECISIONS.md (31 to 36).
- **6.2 The download manager.**
  - Start, list and cancel downloads.
  - Checksums, resuming and the free-space check.
  - A finished download becomes a model on the Local list. The vision file comes too when the repo has one.
  - **Status (2026-11-20): done.** Reviewed; fixed test-first: a cancel during the last file's checksum no longer places the file and writes the record (a job has a commit point, past which a cancel is too late and the job ends done with no mark); a cancelled job holds its repo against loads until its thread has stopped; the stop now closes new connections first, then cancels downloads, and refuses new ones (503 `gateway_stopping`); the models folder named as `target_dir` is an ordinary download (S-18.22 step 8), other folders stay refused, for you to decide (entry 37); a `.part` file longer than listed counts as nothing in the free-space check; a job whose thread panics ends failed and lets go of its files; the token never shows in debug output. The new `downloads` part (the job manager) signs up three routes (this computer only, key or sign-in cookie, the cookie only from the page itself): `POST /admin/downloads` starts a download of one version (`{"source": "org/repo:QUANT"}`) and answers 202 with the job, or 200 with the running job of the same source; `GET /admin/downloads` lists the running jobs, the 50 newest finished ones and a row for each load fetching files, with bytes, fraction, speed and time left worked out only when asked (the job's thread only sets two counters); `DELETE /admin/downloads/{id}` cancels a job at once. Each job runs on its own thread, reusing the first-run download's parts: the file list, the version's files and the projector (`mmproj` true, false or left out), a free-space check before anything is fetched, then the missing files with resuming and checksums, then the record (now naming the projector). A finished download is a model on `GET /admin/library`, with "Vision" when it brought a projector; a failed checksum leaves nothing; a cancel keeps the unfinished file and writes the mark `.runvil-<QUANT>.cancelled`, and starting again resumes it; stopping the Gateway marks running downloads (up to 5 s). A download of a repo one of whose models loads is refused (409), and a load of a version a download writes fails (502). The record and the mark are written through a new file and a rename (WHAT-TO-STEAL-CHECK.md item 2). Bad bodies, hostile Hugging Face answers and huge sizes give error answers or failed jobs, never a crash. Not yet: a chosen folder (`target_dir` refused), helper files, downloads in the progress line. No new library. Ten choices recorded in OVERNIGHT-DECISIONS.md (37 to 46).
- **6.3 Discover.**
  - The search screen with sort, type chips and "Fits my machine".
  - A model's quantization table with "Recommended" and the Download buttons.
  - Download progress in the table and in the title bar.
  - **Status (2026-11-20): done.** Reviewed; fixed test-first: the browser test's hostile repo name had a second `/` and was never listed, so its text check did not run (now one name, and a unit test reads such names); a new search, or turning "Fits my machine" off, stops the size checks at once; rapid chip and sort clicks make one search and stop the one before; a running download is followed on every screen, in both modes, so its notice appears wherever you are, once, never again on reopening; "Recommended" falls back to the card's total memory when its free memory is unknown (S-20.17); ✕ is pressed once; pictures are kept across redraws and a failed one is not asked again; owners or names of only dots are refused. The Local screen has "＋ Add a model", which opens Discover ("Add a model" in the title bar, with "← Back" to Local; no rail entry of its own, as S-20.7 has it). Discover searches Hugging Face through the Gateway at once and 0.3 s after typing, with the format box (only GGUF), the sort menu, the type chips (one search per tag, merged) and "Fits my machine" (sizes guessed from the name, then read from each model page, six at a time); a pasted link or `owner/name` opens that repo. Each result shows the publisher's picture from Hugging Face (the page's own mark when it fails, as the test fakes' 404 pictures do), its name, owner, "✓ Downloaded", likes, downloads and date, all as text. The selected repo shows its figures and tags, then its versions smallest first with "Recommended", "<n> parts", the size, the fit badge and "↓ Download", "✓ Downloaded", "No disk space" or a progress bar with ✕. Downloads are followed every second while one runs (else every 5 s, only while the page shows), in the version's row and, in a browser, in the title bar's bar; a finished, failed or cancelled download gets a notice, and a finished one appears on the Local list. In Workshop's panel the page tells Workshop `download-started`. All the logic is tested by Node's runner (114 Node tests in all). **The browser tests for Discover are written (`web/tests/discover.spec.ts`, both modes) but not run**, as the browser tests are switched off; `answers.spec.ts` now also answers the downloads list. Not yet: "↓ Download" on Local, pictures on Local rows, the README (after MVP 2). No new library. Eight choices recorded in OVERNIGHT-DECISIONS.md (47 to 54), among them: the conformance tests now read the page's files up to 4 MiB, as `app.js` grew past the 64 KiB their client read.
- **Try it:**
  - Search "qwen3" and open a small model.
  - Download one quantization: watch the progress, cancel, start again (it resumes).
  - When it finishes, it is on the Local list. Load it, then chat with it in Workshop (it gets 32,768 tokens, your answer to question 1).

**Sprint 7: Finish**

- **7.1 Remove from disk** (your answer to question 2). The page asks first and says how much space it frees. Files another model still uses are kept.
  - **Status (2026-11-20): done.** Reviewed; fixed test-first: a link that is a model's file is only a link, so only the link is deleted and what it leads to is never touched (a junction at the end of a path is never followed); a link, or a file whose bytes another name keeps, frees nothing, and the preview and the removal agree; "Remove from disk" is greyed whenever the model is not removable (also when not downloaded, as S-20.12 says) and while a load or unload of it is pending; new outside tests for a model answering a request (409 `model_busy`), a deletion that fails (500 `model_remove_error`) and a download of the repo started by another program (409). Three new answers the spec does not have, and the reading of a `version` with spaces around it, are marked for you to decide (OVERNIGHT-DECISIONS.md 57 and 58). The file-link test cannot make a file link on this laptop (Windows without Developer Mode), so it runs only where links can be made; the junction tests run here. The `library` part signs up two routes (this computer only, key or sign-in cookie, the cookie only from the page itself): `POST /admin/library/remove` removes a version the Gateway downloaded into its models folder: its files and its download record (and their unfinished copies), keeping any file another listed model still uses, such as a shared projector (S-19.24, S-19.25); it answers `{"removed", "freed_bytes"}`. A file the settings name by its path, a model with nothing on disk, or any file leading outside the models folder (through `..`, a link or a junction) is refused with nothing deleted, checked before anything is unloaded; each file is checked again on the very file deleted. A loaded model is unloaded first (not forced; one answering a request is refused, 409 `model_busy`); no load starts while files are deleted, and a download of the same repo and a removal never run together. `POST /admin/library/remove-preview` says what a version or repo would free. On the Local screen, "Remove from disk" shows "Frees <n> GB", asks first in the panel ("Remove <title> <quant> from disk? This frees <n> GB.", Remove and Cancel), then says "Removed <title>: <n> GB freed" and asks the list and the free space again; a model it would not remove is greyed with its note. Tests in temporary folders prove nothing outside the models folder is ever deleted (path tricks, junctions, hard links into a fake Hugging Face cache, files the settings name by path). **The browser tests for Remove are written (`web/tests/remove.spec.ts`, both modes) but not run.** No new library. Five choices recorded in OVERNIGHT-DECISIONS.md (55 to 59; 57 and 58 for you to decide), among them: the start-up model, named by its Hugging Face source, is removable as the spec says (its next load downloads it again).
- **7.2 Real-world checks and review.**
  - A browser test against the real Hugging Face, with one small download (under 3 GB, into a temporary folder that is deleted afterwards).
  - The real-model suite.
  - A full review of MVP 2.
  - One plain-language summary for you.
  - **Review (2026-11-20): the full review of MVP 2 was done by a fresh helper, and its findings fixed, test first.** One clear bug: a start-up load could begin while the owner removed that model from disk, and so download or open files being deleted. Now every load, the start-up profile's included, begins under the same lock as a removal; a load that waited looks for its files only afterwards (so it downloads them again); a load of a repo being removed is refused; and removing a model still waiting for its start-up load is refused, 409 `model_busy` (OVERNIGHT-DECISIONS.md, entry 57). The browser-test switch is now a new random token for each `node test.ts --owner-approved` run, checked against a mark `test.ts` writes and removes, so `npx playwright test` and a switch left in a window never count; the real Hugging Face test needs `--real-hf` on the same line instead of a window setting. AGENTS.md and KNOWN-PROBLEMS.md say never to run any other Playwright command (`codegen`, `open` and the like). Inside tests no longer carry C- IDs (each C- ID still has its outside test); S-20.1 is named by its outside tests (partly built: the 403 from another computer); KNOWN-PROBLEMS.md lists the IDs whose only proof is browser tests not yet run. All the quick checks pass.
  - **Status (2026-11-20): checks run.** **The real-model suite ran, alone, and passed: all 8 real-model tests** (build `b12503`, digest matched; `Qwen3-1.7B-Q4_K_M.gguf`, matched Hugging Face's SHA-256; both in a temporary folder deleted and checked gone afterwards), in 74 s, **and the first run on the real network** (`RUNVIL_GATEWAY_TEST_NETWORK=1`, about 1.32 GB into the test's home) in 53 s. No model server or Gateway was left running and no test folder was left. **Written but not run:** the browser test against the real Hugging Face, `web/tests/real-hf.spec.ts` (`ggml-org/Qwen3-0.6B-GGUF`, version `Q4_0`, one file of about 429 MB; it refuses more than 1 GB or less than 5 GB free, and checks the file landed in the test's own folder, which is removed and checked gone). It is left out of every normal browser run and runs only, and alone, in a run started with `node test.ts --owner-approved --real-hf` (`web/tests/harness/switch.ts`); for it, `browser-gateway --real-hf` names the real Hugging Face in its settings and refuses to start without `RUNVIL_GATEWAY_TEST_NETWORK=1`, which `test.ts` sets for that run only. **No browser test has run** (they stay switched off). All the quick checks pass (type check, Node tests, `cargo xtask web-check`, the fast suite, clippy, fmt, doc, deny, xtask).
- **Try it:** the whole Local page in Workshop and in a browser, end to end.

## 3. New tools and libraries

The model description is out of MVP 2, so the two libraries it needed (marked and DOMPurify) are no longer in this list. They return with "Next, right after MVP 2". Licenses and versions were checked on the crates.io and npm registries on 2026-11-19. Each session pins the exact version it installs.

**Installed on this laptop**

| Tool | Version | License | Why | Status |
|---|---|---|---|---|
| Node.js | 26.13.1 | MIT | Runs TypeScript's build tools and the browser tests | Already installed. Nothing new is installed system-wide |
| npm | 11.20.0, comes with Node.js | **Artistic-2.0, not on the allowed list** | Fetches the web libraries below into the project's `web\node_modules` folder | Already installed. A tool, never part of the Gateway. **Allowed by you on 2026-11-19, as a tool only** (pnpm is not used) |
| Google Chrome | the installed one | **Google's own license, not open source** | The browser the tests drive. It runs on the same engine (Chromium) as Workshop's panel (WebView2) | Already installed; nothing downloaded. A tool, never part of the Gateway. **Allowed by you on 2026-11-19, as a tool only, instead of Edge.** Playwright drives it through its `chrome` channel; Playwright's own browser downloads are not used |
| Rust toolchain, Git | as now | MIT/Apache-2.0, GPL-2.0 (Git) | Already used for MVP 1 | Unchanged |

**Web libraries (into `web\node_modules`, about 60 MB in all)**

| Library | Version | License | Why |
|---|---|---|---|
| TypeScript, with its Windows compiler `@typescript/typescript-win32-x64` | 7.0.2 | Apache-2.0 | The page's language (R-91) and its type check |
| esbuild, with `@esbuild/win32-x64` | 0.28.2 | MIT | Turns the TypeScript into the one `app.js` the Gateway serves |
| Playwright: `@playwright/test`, `playwright`, `playwright-core` | 1.65.1 | Apache-2.0 | Runs the browser tests in both modes (R-72) |
| `@types/node`, with `undici-types` | 26.x, 8.x | MIT | Type information so the browser tests (TypeScript too) can start the Gateway |

Only TypeScript's compiled output goes into the Gateway. The page itself uses no outside library in MVP 2.

**Rust libraries (into the Gateway)**

| Library | Version | License | Why |
|---|---|---|---|
| linkme, with `linkme-impl` | 0.3 | MIT or Apache-2.0 | Each part of the Gateway signs up its own routes, collected at build time, with no list kept by hand (milestone 4.1). Its other needs (`syn`, `quote`, `proc-macro2`) are already in the project |
| hmac | 0.13 | MIT or Apache-2.0 | Makes the sign-in cookie, which proves the key without holding it (S-3.3). Its `digest` library is already in the project through `sha2` |

`cargo deny` and the new web license check verify every library, direct and indirect. A library not named here comes to you first, with its license.

## 4. The six questions and your answers

You accepted every suggestion (2026-11-19). The answers are below, after each question as it was asked. Question 1 overrides the spec's S-11.4 and question 4 overrides S-20.7. You may want those two recorded in DECISIONS.md on the spec side.

- **1:** 32,768 tokens with half-size memory for downloaded models.
- **2:** Remove from disk now.
- **3:** loading a model makes it Workshop's model; it is not kept across restarts.
- **4:** the Local page layout as suggested.
- **5:** progress on each row in Workshop's panel.
- **6:** the Runvil icon from Workshop's public code.

The questions as asked:

1. **The context of a model you download.**
   - **The problem:**
     - The spec (S-11.4) gives a model found in the models folder a context of 8,192 tokens.
     - Workshop's chat needs at least 32,768.
     - So a model you download and load from the Local page would not chat in Workshop.
   - **Suggested:** ask the spec side to give such models 32,768 tokens with half-size conversation memory, like the first-run model. A model whose own maximum is smaller would get its maximum.
   - **The catch:** a bigger model at 32,768 may not fit in 16 GB. The page would then show the model server's error.
   - The other way, a context setting per model on the page (S-20.30), is a bigger change, for later.
2. **Remove from disk: now or later?**
   - **The case for now:** it is on the Local page in both your mock and the spec, and downloads are 1 to 5 GB each.
   - **The case for later:** it was not in your list, and it adds about half a sprint (7.1). Without it, the only way to free space is deleting the whole `gateway-v2` folder.
   - **Suggested:** now.
3. **"Choose which model Workshop uses."**
   - Loading a model on the Local page makes it the model in Workshop's picker, and unloads the one before.
   - After the Gateway restarts, the start-up model (Qwen3-4B) is loaded again.
   - Making your choice survive a restart needs the Profiles screen and saving settings, which are later stages.
   - **Suggested:** this is enough for MVP 2.
4. **The separate Local page, in detail.**
   - **Suggested:**
     - The left menu item is called "Local".
     - Its screen title is "Local".
     - "＋ Add a model" on it opens Discover (`#/discover`), with "← Back" returning to Local.
     - Discover drops your mock's own Local/Remote tabs.
     - Workshop's `#/local` opens it.
   - The spec (S-20.7) still says "Model hub" with tabs.
5. **Progress inside Workshop's panel** (C-8.2 against S-20.4).
   - **Suggested:** follow the spec's finer reading.
     - In Workshop's panel, a model's own row shows its load or download progress.
     - Only the title bar's overall download bar is hidden, because Workshop shows its own.
6. **The Runvil icon.**
   - The contract (C-8.1) needs the page to serve `icons/runvil-icon.png` and a double-size copy.
   - Under the start-fresh rule I cannot take the old Gateway's.
   - **Suggested:** use the Runvil icon from Workshop's public code, which the rules allow me to read. The other choice is a plain placeholder mark until you supply one.

## Next, right after MVP 2: model descriptions

The first sprint after MVP 2 adds a model's description (its Hugging Face model card) to Discover's details:

- **The Gateway's route:** `GET /admin/hf/model/{owner}/{name}/readme` (S-17.14's second route).
- **The page:**
  - turning the Markdown into HTML (S-20.16);
  - cleaning it to the spec's allow-list before it is shown (S-3.14, R-75);
  - the sideways-scroll hint for wide tables;
  - the cleaning tests.
- **Libraries:** marked 18.2.1 (MIT) and DOMPurify 3.4.18 (MPL-2.0 or Apache-2.0, with `@types/trusted-types`, MIT), both bundled into `app.js`.
- **Time:** about 1–2 sessions.

It is the first entry in LATER.md, so it is not forgotten.

## 5. Proposed for the later list

These are not in MVP 2. They go into LATER.md:

- **Other places models are found:**
  - models already in the Hugging Face cache, LM Studio or Ollama;
  - scan folders and chosen download folders (S-19.6, S-19.10 to S-19.19, S-18.22 to S-18.25).

  MVP 2 lists only the settings file's model and what the Gateway itself downloaded.
- **Gated and private Hugging Face models.** These need the saved Hugging Face token, which comes with Secrets in stage 4. Until then they are refused, with Hugging Face's message.
- **Faster downloads (Xet, S-18.9 to S-18.11) and ModelScope.** MVP 2 downloads over plain HTTPS, as MVP 1 does.
- **The "changes not applied" bar** (S-20.21, `GET /admin/config-dirty`). MVP 2 changes no settings, so there is nothing to apply.
- **Making the chosen model survive a restart** (Profiles, S-20.22).
- **A context or other load settings per model on the page** (S-20.30).
- **The rest of the Local page's planned extras:**
  - "Show in Explorer" (S-20.34);
  - favourites (S-20.35);
  - low-disk warnings (S-20.39);
  - finer "fits" marks (S-20.40);
  - "Gated" and "Private" badges (S-20.42).
- **Other computers:** refusing the page and its routes to other computers with a 403 (C-10.4, S-3.4). MVP 2 still listens only on this computer (127.0.0.1), as MVP 1 does. The check itself is stage 3.
- **Extras from your mock that the spec leaves out:**
  - likes, downloads and age on Local rows;
  - every quantization in a local model's details;
  - parameter counts.
- **Browsers other than Chrome** (Edge, Firefox) go to QA.md, as R-87 says.
- **Web library checks:** the security advisories of the web libraries (`npm audit`), which needs the network; MVP 2 checks their licenses only.

## 6. Time

| Sprint | Sessions | Claude's hours |
|---|---|---|
| 4 The registry, then the empty page | 4–7 | 7–14 |
| 5 Your models | 3–4 | 4–8 |
| 6 Find and download (no model descriptions) | 3–5 | 5–10 |
| 7 Finish (with Remove from disk) | 2–3 | 3–6 |
| **Total** | **12–19** | **~19–38** |

**Your time, about 4 to 7 hours over 1 to 3 weeks:**

- 30 to 60 minutes of trying it in Workshop at the end of each of the 4 sprints (2 to 4 hours);
- 10 to 15 minutes per milestone summary (13 milestones, about 2 to 3 hours);
- a few short answers along the way (npm and Chrome were answered on 2026-11-19).

**What could stretch it:**

- how Workshop's panel frames the page (checked first, in 4.2);
- browser tests that fail only sometimes;
- Hugging Face's answers changing shape;
- reading graphics memory on the Arc, where graphics memory is part of the computer's memory;
- larger models not fitting in 16 GB;
- fixes after reviews.

---

## For the reviewer

### Sources

- **The spec:** REQUIREMENTS R-70 to R-85 and R-91; SPEC sections 3, 9 to 12 and 17 to 20, as listed below; COMPATIBILITY C-3.5, C-3.6 and C-8.1 to C-8.5.
- **The design:** the owner's gist, revision `a1793bd`, read by a helper. The copy was in a temporary folder, deleted afterwards.
- **npm registry metadata** for versions and licenses, on 2026-11-19.
- **Not used:** `cppalliance/runvil-gateway`, under the start-fresh rule.

### Contract and spec items in MVP 2

**Contract (C-):**

- C-8.1.
- C-8.2.
- C-8.3.
- C-8.4: the Gateway's side.
- C-8.5: the routes the Local page calls.
- C-3.5: the browser hand-off.
- C-3.6: `--print-url` and `--browser`.

**The page (S-20):**

- S-20.1 to S-20.11.
- S-20.12 and S-20.13 (Remove from disk, the owner's answer to question 2).
- S-20.15, S-20.17 and S-20.18.
- S-20.16: partly built (no README; it comes right after MVP 2).
- S-20.29.
- S-20.5: partly built (no `config-dirty`).

**Access and safety (S-3):**

- S-3.2: the page itself without a key, from this computer; partly built.
- S-3.3 and S-3.13. (S-3.14, cleaning model cards, comes right after MVP 2.)
- S-3.8, S-3.9 and S-3.10, as the panel needs them: location codes and hidden paths for key holders.

**Library, loading and hardware:**

- S-9.7, S-9.16, S-9.17.
- S-10.5, S-10.8, S-10.22.
- S-10.11: `max_loaded_models`, default 1.
- S-12.9 and S-12.10: card memory from `llama-server --list-devices`, the source the MVP's build already gives; RAM, CPU and disk through `windows-sys`.
- S-11.4: changed by the owner's answer to question 1 (32,768 tokens with 8-bit conversation memory, or the model's own maximum when smaller, for a model found in the models folder). It stays on `not-yet-built.txt` as "partly built" for the rest of S-11.4 (fitting).

**Hugging Face and downloads:**

- S-17.13, S-17.16, S-17.17, S-17.18.
- S-17.14: partly built (the model page; its `readme` route comes right after MVP 2).
- S-17.19: partly built.
- S-18.6, S-18.15 to S-18.21, S-18.29.
- S-19.7, S-19.14.
- S-19.24, S-19.25 and S-19.28.

**Requirements:** R-71 to R-74 and R-76 to R-85 (each with a test), R-72 and R-91. R-75 (model cards cleaned) comes right after MVP 2.

**Bookkeeping:**

- Every ID above comes off `not-yet-built.txt` when it is fully built.
- Partly built IDs stay on the list marked "partly built", as the sprint-1 rule says.
- Every other ID stays on the list.

### The registry (milestone 4.1; the owner's decision from Vinnie, and R-25)

**Gateway side:**

- **Where it lives.** `http::registry` owns `Route { method, pattern, access, handler }`, collected through a `linkme` distributed slice: `#[distributed_slice(ROUTES)] static X: Route = …` in each area's own `routes.rs`.
  - `handler` is one generic async signature: `fn(Arc<Gate>, Request) -> BoxFuture<Response>`.
  - The `Answer::Chat` case goes away.
- **Patterns.** Literal segments, `{name}` segments, and a final `{*rest}`. Parameters reach the handler through the request's extensions.
- **Not found and not allowed.** 404 and 405 are worked out from the slice, as `find` does today.
- **Refused paths.** S-4.16's refused llama-server paths become a second slice, filled by the `llama` area.
- **Access.** It stays a per-route declaration. It gains:
  - the page's "this computer, no key" (S-3.2, C-8.1);
  - "key or sign-in cookie" (S-3.3).
- **Checks at start.**
  - The registry is built once, at start, into a lookup table.
  - Duplicates (same method and pattern, or two patterns that overlap for one method) are a start-up error, not a panic. It is logged, and the Gateway exits non-zero.
- **Where today's routes move:**
  - `/health` → `http` itself;
  - `/v1/models` → `llama::models`;
  - `/v1/chat/completions` → `chat`;
  - `/admin/profiles` → `settings`;
  - `/admin/status` and `/admin/progress` → `progress`;
  - `/shutdown` → `startup::stop`.
  - `http/admin.rs` is removed.
- **Not changed: `Gate`, the shared state.** It is still one struct holding each area's service (progress, models, stop, chat relay). That is state, not a list of routes, so it is outside the owner's rule as written. A generic service registry would add indirection with no outside benefit, so it is not proposed. If Vinnie means that too, it is a later change.
- **Tests** (names start with `r25_`; R- IDs are outside the ID check, so this is a naming habit only):
  - every MVP 1 route is found with its method and access;
  - duplicates and overlaps are refused at build-of-table time;
  - pattern matching, 404 and 405, including S-4.16;
  - the full fast suite and the conformance suite are unchanged and pass.
- **The `xtask` architecture check (new):**
  - the `http` module (dispatcher and registry) imports no area module;
  - `distributed_slice(ROUTES)` appears only in an area's `routes.rs`;
  - no other file contains a list of route paths.

  Its own tests use small fixture trees.
- **Linker behaviour.** `linkme` works on Windows (MSVC), Linux and macOS. On Windows a slice member in an otherwise unused module can be dropped by the linker. The check "every MVP 1 route is found" guards against that, and each area's module is reached from `main` through the module tree anyway.

**Page side:**

- **Two registries in `web/src/core/registry.ts`:**
  - `registerScreen({ hash, title, menu?, modes, render })`;
  - `registerPart({ slot, modes, mount })`.

  `slot` is the place a part goes, such as `titlebar.right` or `screen.top`.
- **Built from the registries:**
  - the hash router (S-20.7: an unknown hash opens `#/local`);
  - the rail;
  - the panel bridge's `rv-context` route handling (S-20.4).
- **The entry point.** The esbuild build uses a small plugin that makes a virtual entry importing every `src/**/register.ts`. It is generated at build time and never committed. So `main.ts` imports only `core`.
- **Checks (`cargo xtask web-check`, plus a test):**
  - no file outside a part's folder imports that part;
  - every screen hash is unique, and one test fails on a duplicate;
  - each screen's and part's `modes` are respected in both browser test modes (R-72).
- **The page's files on the Gateway.** A `build.rs` in `gateway` walks `web/dist` and generates the embedded file table into `OUT_DIR`. The `web` area signs up one route, `GET /config/{*rest}`, plus `/config` and `/config/`, served from that table. There is no hand-written file list and no new library.

### Code layout (for the owner's approval)

| Place | Owns |
|---|---|
| `crates/gateway/src/http` (changed in 4.1) | The checks, the dispatcher and the registry only. Each area's routes live in that area's own `routes.rs`, signed up through the registry |
| `web/` (new) | The page's TypeScript (`src/core/` for the registries, router and bridge; one folder per screen or part under `src/screens/` and `src/parts/`, each with its `register.ts`), its HTML and CSS, `package.json` and `package-lock.json` (exact versions), `tsconfig.json` (strict), the esbuild script and the Playwright tests (`tests/`). The built `app.js`, `app.css`, `index.html` and icons go to `web/dist/` and are committed |
| `crates/gateway` new modules, each signing up its own routes | `web` (serves `web/dist`, packed into the executable by `build.rs`, plus the S-3.13 headers), `auth` (`/auth`, the cookie, `Sec-Fetch-Site`), `library` (S-9.7, S-19.7, GGUF header reading), `hf` (the `/admin/hf/*` routes), `downloads` (the job manager), `system` (S-12.10). Load and unload routes join the existing `llama` and `http` modules |
| `crates/gateway-conformance` | New outside-only `C-8` and `C-3.5`/`C-3.6` tests, and the R-73 to R-85 header and route checks |
| `crates/gateway-fakes` | The fake Hugging Face gains search, model pages (`?blobs=true`) and avatars that answer 404 (README comes after MVP 2) |
| `crates/xtask` | The registry architecture check (4.1). `web-check`: the page's registry checks, the license allow-list for every package in `package-lock.json`, `dist/` freshness, and the 500-line limit for `.ts`. The ID check also reads test titles in `web/tests/` |

**Why the built page is committed.** So that `cargo build`, `cargo nextest` and the conformance suite never need Node. Only the web checks do. A pre-push check rebuilds `web/dist` and fails if it differs from what is committed.

### Checks before every push (added to MVP 1's list)

- `npm ci` in `web` (the owner chose npm on 2026-11-19), offline from the cache after the first run.
- The TypeScript type check (`tsc --noEmit`).
- The build script, then `cargo xtask web-check`.
- The Playwright tests, with the installed Google Chrome, against the built executable started by the tests in a temporary home.

R-91 asks for the type check "in CI". There is no CI until stage 6, so it runs here, like every other check.

### Browser tests

- **Both modes (R-72):**
  - opened through `/auth` in a browser context;
  - inside a stand-in Workshop page. The stand-in is a parent page on a second loopback port that speaks the bridge and forwards to the Gateway with the key.
- **No outside requests:**
  - Every test fails on any request to a host other than the Gateway and the stand-in, except avatar pictures (S-20.29).
  - Avatars point at the fake Hugging Face.
- **Model card cleaning (R-75)** tests come with the model descriptions, right after MVP 2.
- **Test names** start with the ID, as in the Rust tests (`s20_9_…`).

### Risks

- **Workshop's panel and the page's protections.**
  - S-3.13's `frame-ancestors 'none'` and `X-Frame-Options: DENY` would block framing if Workshop relayed them unchanged. S-3.13 says Workshop serves the page under its own policy.
  - 4.2 checks Workshop's proxy (`gateway_config.rs`) before building on it.
  - If it relays them, the owner is asked.
- **Card memory on the Arc 140V.**
  - The card shares the computer's memory.
  - `--list-devices` reports 8 GB, and its "free" figure may not mean much.
  - The fit badges follow the spec's formula. QA.md gets a note.
- **Hugging Face's search answers** are passed through unchanged (S-17.13), so the page depends on their shape. The fake copies saved real answers.
- **Playwright with Chrome** depends on the installed Chrome's version. Chrome updates itself, so a test run can change between days. If Chrome cannot work for the browser tests, the session stops and tells the owner why.

## 8. After MVP 2 (overnight, 2026-11-20)

- **8.1 The owner's security fixes** (WHAT-TO-STEAL-CHECK.md sections 1 to 3).
  - **Status (2026-11-20): done.** Built, checks pass, reviewed by a fresh helper (see the commit). What the Gateway now does:
    - **Other websites.** Every route that changes something (chat, load, unload, start and cancel a download, remove from disk and its preview, `/shutdown`) refuses the sign-in cookie when the browser says the request came from another site (`cross-site` or `same-site`) or says nothing, and refuses a request with no key from another website. This was already so in the code (one check for every route); new outside tests now prove it route by route, and that nothing was started or stopped. The Gateway has no WebSocket route, so there is nothing to check there yet (the first one, live transcription, is a later stage).
    - **JSON only.** The six routes that read a body (chat, load, unload, start a download, remove from disk, the removal preview) refuse a body marked as anything other than JSON (plain text, a form, a file upload) with 415 and the usual error shape. A body with no type at all, and Workshop's `application/json` (with or without `charset`), are read as before. No route the spec gives another body type is built yet. All six routes now read their body the same way (`http/body.rs`), with the same size limit, and a client that stops sending its body for 60 seconds gets 408 (OVERNIGHT-DECISIONS.md 60, 61).
    - **Slow clients.** A client that does not finish sending a request's headers within 2 minutes is cut off; streams and long chats are not limited (an outside test proves a chat that stays quiet longer than that still gets its whole answer). The same limit closes a connection left idle 2 minutes between requests, longer than the 90 seconds Workshop's client keeps one, so the Gateway never closes a connection Workshop is about to reuse. For this the Gateway now runs hyper's HTTP/1 server itself instead of axum's ready-made loop, with upgrades still on as before, for the later live transcription WebSocket (`startup/connections.rs`; OVERNIGHT-DECISIONS.md 62). The two tests that wait out the real limit take about 2 minutes each.
    - **Safe saves.** The llama.cpp install record is now saved through a new file and a rename, like `gateway.json`, the download record and the mark, all through one shared helper (OVERNIGHT-DECISIONS.md 63). Logs are appended as before.
    - **Time limits on calls to other servers.** Checked, none missing: Hugging Face (15 s to connect, 60 s per read; search and model pages 30 s in all), GitHub (30 s, 60 s), the model server's health check (5 s, 2 s), the device list (30 s). A chat reply from a model server that stops talking still has no limit: that is S-8.5 and S-8.6, the next milestone.
    - **Workshop keeps working.** A new outside test replays Workshop's own calls (the key, its content type, no browser headers): the model list, status, profiles, the progress stream, a streamed chat, the Settings page's calls as Workshop's proxy forwards them, and its raw `POST /shutdown`.
  - New libraries: none new to the build. `hyper` and `hyper-util` (both MIT) were already inside it through axum and are now named directly.

- **8.2 Time limits on chat replies** (S-8.5, S-8.6; WHAT-TO-STEAL-CHECK.md section 3).
  - **Status (2026-11-20): done.** Built, checks pass, reviewed by a fresh helper (see the commit). What the Gateway now does:
    - **The first word.** A chat's reply must start within 20 minutes of the Gateway taking the request (`[timeouts] first_token_seconds`, 0 for no limit). If the model server has not even answered by then, the chat gets 504 "no reply within 1200 s" (code `first_token_timeout`); if a streamed chat's early stream has already started, the same error comes as its one event, then `data: [DONE]`. If the model server answered but its first words do not follow in time, a streamed chat ends with that error event, and a plain chat's answer is cut off.
    - **Stalls.** Once a reply has started, a gap of more than 2 minutes between pieces (`[timeouts] stream_stall_seconds`) ends it: a streamed chat gets the error event "the reply stalled for 120 s" (code `stream_stall_timeout`), a plain chat's answer is cut off. The Gateway's own keep-alive lines do not count as pieces, so Workshop now gets an error instead of waiting for ever. Since the owner's answer of 2026-11-21 (OVERNIGHT-DECISIONS.md 64), the stall limit runs only after the first word, so a long prompt is never cut by it, and a model server's comment line is not its first word.
    - **The model server stops.** In every case the Gateway drops its request to the model server, so it stops working on it.
    - **Slow but steady is fine.** A reply that keeps coming, however long in all, is never cut; outside tests prove it for streamed and plain chats, with 1-second limits in the test settings. Workshop's replayed calls behave as before.
    - **Prompt progress** counts as the spec says (it starts the first-word limit again and is not the first word), though the Gateway does not ask the model server for progress yet (S-8.3, later).
    - **Not yet:** the same limits for online providers and for the routes not built yet (`/v1/completions`, `/v1/messages`, `/v1/responses`); they stay on not-yet-built.txt as partly built. Nothing is written to the log when a limit ends a reply (the spec asks for nothing). OVERNIGHT-DECISIONS.md 64.
  - New libraries: none.

- **8.3 Model descriptions** (S-17.14, S-20.16, S-3.14, R-75; the first item of LATER.md).
  - **Status (2026-11-20): done.** Built, checks pass, reviewed by a fresh helper (see the commit). The browser tests are written but not run (they are switched off).** What the Gateway and the page now do:
    - **The Gateway** answers `GET /admin/hf/model/{owner}/{name}/readme` with the repo's model card from Hugging Face, as Markdown, cut at 1 MiB, using the same token rules, 30-second limit and access rules (this computer only, the key or the page's sign-in) as the other Hugging Face routes. A repo without a card gets 404 with nothing in it; Hugging Face's refusals and silence get the usual errors; bad names are refused before anything is sent (OVERNIGHT-DECISIONS.md 65). The fake Hugging Face now serves cards too.
    - **The page** shows the card as "README" under the versions in Discover's details, in a browser and in Workshop's panel: the front matter at its top removed, Markdown turned into headings, lists, tables, code, emphasis, links and pictures, and cleaned before anything is shown. Scripts, event handlers, `javascript:` and `data:` links, frames, objects, forms, styles, SVG and any look borrowed from the page are removed; links open in a new tab (in Workshop's panel they cannot open, as the spec says), and since the owner's answer of 2026-11-21 a link to the Gateway's own pages shows as plain text (OVERNIGHT-DECISIONS.md 69 b); only `https:` pictures load. A wide table or code block scrolls sideways with "Scroll sideways for more". A repo without a card, or whose card failed, shows no "README" (OVERNIGHT-DECISIONS.md 66 to 68; ideas for later on LATER.md).
    - **Proof:** inside and outside Rust tests for the route; Node tests of the cleaning against hostile cards, in jsdom (a test-only document, never in the page); browser tests for both modes, written, to run when the owner switches them back on.
  - New libraries, in the page: **marked 18.2.1** (MIT, Markdown to HTML) and **DOMPurify 3.4.18** (MPL-2.0 or Apache-2.0, the cleaning; it brings `@types/trusted-types` 2.0.7, MIT, types only). Their licenses ship inside `app.js`, in one comment at its end (OVERNIGHT-DECISIONS.md 69). For the Node tests only: **jsdom 26.1.0** (MIT) and its 38 dependencies, all MIT, ISC, BSD-2-Clause, BSD-3-Clause, Apache-2.0 or MIT-0 (the newest jsdom needs a BlueOak-1.0.0 package, so it was not used). `cargo xtask web-check` now lets Node tests, and only them, import jsdom.

## 9. Day of 2026-11-21

- **9.1 Feature 38a: docs from the code** (E-2.1, E-2.2, E-2.5; PLAN-38A.md, approved 2026-11-21).
  - **Status (2026-11-21): built, checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **A description of every route.** `GET /openapi.json` (the key or the sign-in cookie) gives an OpenAPI 3.1 document: all 27 routes, each with a name a language model can call it by (such as `load_model`), three to five sentences on what it does and what to use instead, its section, its marks (`x-applies`, `x-restart`, `x-destructive`, `x-this-computer-only`), its query fields, its request body and its answers, each with an example, plus the error envelope and the three ways to sign in. It is made from the routes themselves: a route cannot be added without its description, and body shapes come from the Rust types, so the document cannot drift from what is sent.
    - **A copy in the repository.** `docs/openapi.json` must equal what the Gateway serves, byte for byte, and every route in it must really answer; one command, `cargo xtask docs`, refreshes it and the page's types.
    - **The page's types.** `web/src/types/` is made from that copy. The page's calls now accept only documented paths, and its hardware pills read only fields the Gateway really sends, both checked by the type check before a push. The page itself is unchanged (`web/dist` is byte for byte the same).
    - **Nothing else changes for callers.** Eight answers that were built by hand are now small Rust types that send exactly the same bytes (tests compare them).
    - **Not yet** (not-yet-built.txt, partly built): the entries for `/mcp`, `/docs` and `/llms.txt`, the structured error list, `x-scope` (feature 27), the settings schema and its checks (38b), and the check against the last release's copy (no release yet). The page's other services (library, downloads, loads, Discover) still read answers with their own careful readers rather than the typed picker. OVERNIGHT-DECISIONS.md 71 to 79.
  - New libraries (the owner's OK, 2026-11-21): **schemars 1.2.3** (MIT), with schemars_derive 1.2.3 (MIT), serde_derive_internals 0.30.0, dyn-clone 1.0.20 and ref-cast 1.0.27 (each MIT OR Apache-2.0); `cargo deny check` passes.
- **9.2 Feature 4: the contract's file places and old settings files** (ROADMAP-MENU.md feature 4; large, 3 to 4 sessions, in three parts).
  - **Status (2026-11-21): parts 1 to 3 built, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **Its files are where the old Gateway's were** (part 1). It finds its settings file as Workshop expects (C-12.1): a file named with the new `--config <PATH>` option, else one named by `RUNVIL_GATEWAY_CONFIG`, else `gateway.toml` beside the program, in the working folder, or in `<home>\.runvil`. With none, it writes `<home>\.runvil\gateway.toml` (with `trust_loopback = true` now) and `gateway.state.toml` selecting the profile `default`, and never replaces either. llama.cpp lives in `<home>\.runvil\llama.cpp`, models in `<home>\.runvil\models`, model server logs beside `gateway.log` in `<home>\.runvil\logs`, saved conversations in `<home>\.runvil\runtime`; `[local] cache_dir`, `[local] model_storage_dir` and `[hf] cache_dir` move them. The separate `gateway-v2` folder is no longer used.
    - **An old `gateway.toml` keeps working** (parts 2 and 3, C-12.3). Every section and key the spec names, and every key the old Gateway's format had, is read and checked. Keys the new Gateway has no use for (dominions, `[workshop]`, `llama_backend`, a model's `vram_gb` and the like) are accepted, left in the file, and named once each in the log ("... is accepted but has no effect in this Gateway"). An outside test starts the Gateway with a file holding every old key and checks it serves, with the key it names.
    - **`${NAME}` and the `.env` file.** A text value may hold `${NAME}`, taken from the environment, or from the `.env` file beside `gateway.toml`, which the Gateway loads at start (a variable already set wins); `$$` is one `$`. The Gateway never writes `.env`.
    - **A file with mistakes says all of them at once.** Unknown keys and sections, a missing or wrong `config-version`, values of the wrong kind or out of range, profiles with bad names or naming a model twice or a model that is not a local or speech model, two models of one name, bad aliases, connections and web search settings, a `${NAME}` not set, a bad `.env` line: the start stops before serving, and `gateway.log` (and the program's output) has one line with the file's path and every problem (the old bug runvil#72 had the reason only in the log; it is still the log, which is where Workshop points, C-3.2, C-12.5). OVERNIGHT-DECISIONS.md 88 to 96.
    - **`[server] max_request_mb`** (S-2.29) sets the largest request body (default 64 MiB); a larger one gets 413.
    - **A llama.cpp folder from the old Gateway.** The Gateway uses `<home>\.runvil\llama.cpp` only when it holds its own record (`runvil-llama.json`) naming an official llama.cpp build. A folder with other files, or with a record naming another build such as the old `cuda-blackwell` (the owner's answer of 2026-11-21, OVERNIGHT-DECISIONS.md 97), is left exactly as it is: nothing is installed there by itself, and local models cannot load until llama.cpp is installed by hand (`--install-llama-cpp`, later the Settings page) or a model server is named in the settings.
    - **Not yet** (not-yet-built.txt): `GET /admin/env`; checks when an edit is staged or applied (the Settings page's saving); the checks of `extra_args`, chat templates, connection addresses, S-2.19 and S-2.20; most of the checked keys have no effect until their sections are built; the file's own profiles in Workshop's menu and the saved selection (feature 5).
  - **Before you try it on your real `.runvil`:** back up `<home>\.runvil` (SWAP-IN-NEW-GATEWAY.cmd offers this; it leaves out the models). What would change there: the new Gateway reads your old `gateway.toml` and `.env` and never rewrites them; if your file has a mistake or a key the spec does not know, it stops at start and `logs\gateway.log` says exactly what (nothing else is touched). It writes `gateway.state.toml` only on a first run with no `gateway.toml`; it writes its own logs in `logs` (rotating `gateway.log` as the old one did), its own `runtime` folder, and model downloads in `models\<org>\<repo>`. If your `llama.cpp` folder holds the old Gateway's build, it is left alone and not used, so local models will not load until you install llama.cpp (`runvil-gateway --install-llama-cpp`), which replaces that folder: keep your backup. Your old `gateway-v2` folder, if any, is left alone and may be deleted by hand.
- **9.3 Feature 5: profiles and switching them** (ROADMAP-MENU.md feature 5; C-7.1 to C-7.3, C-12.2, C-3.8, S-1.2, S-10.26).
  - **Status (2026-11-21): built, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **Workshop's profile menu shows your real profiles.** `GET /admin/profiles` lists every `[[profile]]` in your `gateway.toml`, in the file's order (no longer always `default`).
    - **Switching works and is remembered.** Choosing a profile in Workshop saves it in `gateway.state.toml` beside `gateway.toml` (choosing "No profile" deletes that file) and answers whether a restart is needed. Nothing loads or unloads at once; Workshop then restarts the Gateway, which comes back with the chosen profile and loads only its models. A Gateway that was killed and relaunched by Workshop also comes back with the saved profile.
    - **`/admin/status` names the running profile**, or `null` when none is chosen.
    - **The profile at start** comes from `--profile <NAME>` (new on the command line), then the `RUNVIL_PROFILE` variable, then `gateway.state.toml`; neither the option nor the variable changes the saved file. If the option or the variable names a profile your settings do not have, the Gateway does not start and `gateway.log` says which profiles exist. If the saved file names one that no longer exists (or cannot be read), the log has a warning and the Gateway starts with no profile.
    - **The old bug runvil-gateway#30 is tested:** choosing a profile the running settings do not have (for example one added but not yet applied) is refused with a message listing the real ones, the saved choice is untouched, and it is still there after a restart.
    - **Not yet** (not-yet-built.txt): speech models in a profile (S-23), the Settings page's Profiles screen (S-20.22) and editing profiles (S-2.7 to S-2.9). OVERNIGHT-DECISIONS.md 99 to 106.
  - **How to try it in Workshop:** in your `gateway.toml`, add a second profile, for example `[[profile]]` with `name = "empty"` and `models = []`, then start Workshop. Its profile menu shows `default` and `empty`. Pick `empty`: Workshop restarts the Gateway, the menu shows `empty`, and no model loads. Quit and start Workshop again: it is still `empty`. Pick `default` to go back. (Back up `<home>\.runvil` first, as for feature 4: switching writes or deletes `gateway.state.toml` there.)
- **9.4 Feature 6: tray, Launch at Login, installer and command line** (ROADMAP-MENU.md feature 6; C-3.6, C-3.9 to C-3.11, S-1.24, S-1.26, S-1.27; in three parts).
  - **Status (2026-11-21): part 1 (command line and clean stop) built, all checks pass.** What the Gateway now does:
    - **`runvil-gateway diagnostics`** prints a short report for looking into a Gateway that will not start, without starting one: where its folder is, which settings file it would use, where its log and the five older logs are, where `gateway.json` is (each with whether it is there), whether a Gateway is running now, and the version. It never prints the key, never reads the settings, never touches the log. `--config <file>` may be added to ask about another settings file.
    - **`--no-tray`** is accepted (the tray itself comes in part 2): the Gateway serves without one, and Ctrl+C stops it cleanly.
    - **Closing the console window** now stops the Gateway cleanly too, as Ctrl+C does, and `gateway.json` is removed. One limit: Windows ends the program about 5 seconds after the window closes, and the spec removes `gateway.json` last (after open chats get up to 10 seconds and downloads are cancelled), so if a chat or download is running then, `gateway.json` may be left behind. That is harmless: Workshop, and the next Gateway, treat it as stale and delete it (C-1.4).
    - **`runvil-gateway help`** is refused as an unknown argument, since the contract has `--help` but no `help` command.
    - **The old bug runvil-gateway#2 is tested:** with no home folder, `--help`, `--version` and `diagnostics` still work (the places that need the home folder show as `null`); only serving refuses, saying why.
    - **Not yet:** Launch at Login and the installer's speech choice (part 3); the Settings page's stop button (S-1.26), which needs a sketch and your OK first. OVERNIGHT-DECISIONS.md 107 to 112.
  - **How to try part 1 by hand** (after `cargo build --release` and SWAP-IN-NEW-GATEWAY.cmd, or straight from `target\release`): in a Command Prompt run `runvil-gateway.exe diagnostics`; you should see the report, with `"running": true` while Workshop's Gateway runs. Then quit Workshop, run `runvil-gateway.exe --no-tray` in a Command Prompt, wait for `serving on`, and, while nothing is chatting or downloading, close the window with its X: `<home>\.runvil\run\gateway.json` should be gone afterwards.
  - **Status (2026-11-21): part 2 (the tray) built, all checks pass.** What the Gateway now does:
    - **A tray icon** (the Runvil icon, bottom right) when started with no arguments, as Workshop starts it, or with `--browser` or `--login`; not with `--no-tray` or `--print-url`, which serve without one. Its menu is the one in the sketch you approved: the status line (`Starting` while its start-up work runs, `Running - ready` when nothing is busy, `Running - <the same progress text as Workshop's status bar>` while busy, `Error - serving stopped` if serving ever stops by itself; the icon then stays, with Settings greyed, until you choose Quit, your answer B), **Workshop**, **Settings**, **Launch at Login**, **Quit**.
    - **Workshop** starts `runvil-workshop.exe` from the Gateway's own folder; it is greyed out when that file is not there. **Settings** opens the Settings page in your browser, already signed in. **Quit** stops the Gateway cleanly, exactly as Workshop's Quit everything does; the icon goes at once.
    - **Workshop and the browser stay open after the Gateway stops:** they are started apart from it (the browser through Windows' `rundll32.exe url.dll,FileProtocolHandler`, decision 128), for `--browser` and a second launch too.
    - **Launch at Login is shown greyed out** until part 3 builds it.
    - **Not yet:** Launch at Login and the installer's speech choice (part 3); the Settings page's stop button. New library: `tray-icon` 0.26.1 with its menu library `muda` 0.21.2 (both MIT or Apache-2.0). OVERNIGHT-DECISIONS.md 113 to 119; ideas for you on LATER.md.
  - **How to try part 2 by hand** (after `cargo build --release`, with Workshop quit: SWAP-IN-NEW-GATEWAY.cmd, then start Workshop): (1) the Runvil icon appears at the bottom right (it may be in the hidden icons behind the ^ arrow); right-click it: the menu reads, top to bottom, a greyed status line, Workshop, Settings, a line, Launch at Login (greyed), a line, Quit. (2) The status line says `Running - ready` (or `Running - Downloading ...` / `Running - Starting ...` while Workshop downloads or loads a model). (3) Choose Settings: the Settings page opens in your browser, signed in. (4) Close Workshop with its window's X, not Quit everything: the icon stays; choose Workshop from the menu: Workshop opens again. (5) Choose Quit: the icon goes, and within a few seconds Task Manager shows no `runvil-gateway.exe`; your browser and Workshop stay open (Workshop may start the Gateway again by itself, C-3.8, and the icon comes back). (6) Optional: run `runvil-gateway.exe --no-tray` from `target\release` in a Command Prompt with Workshop quit: no icon appears; close the window to stop it.
  - **Status (2026-11-21): part 3 (Launch at Login and the installer's speech choice) built, all checks pass.** What the Gateway now does:
    - **Launch at Login works.** The tray's item is no longer greyed: it is ticked when Windows has the Gateway's login entry (the value `RunvilGateway` in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`). Choosing it writes that entry, `"<path of this runvil-gateway.exe>" --login`, or removes it if it is there. At your next sign-in Windows then starts the Gateway with `--login`: tray icon, no browser. An entry left by an older Gateway counts as ticked; unticking removes it, as Workshop's uninstaller does.
    - **The installer's "Speech to Text" choice.** When the Gateway writes its first `gateway.toml` (only when none exists), it looks at `HKCU\Software\Runvil\Runvil` value `InstallSTT`. Absent (speech ticked, or no installer): the file gets the two recommended speech models, `whisper-base-en` and `whisper-small-en`, with the spec's download links and checksums, and profile `default` names the local model and both of them. DWORD 0 (speech unticked): no speech models. It never looks again after that first file.
    - **Your answer A** (2026-11-21; OVERNIGHT-DECISIONS.md 120): with speech declined, profile `default` keeps the Qwen model (it loads at start as usual) and only the speech models are left out.
    - **Tests never touch the real registry:** test builds use a stand-in kept in memory (the owner's rule). Only the release build you run uses the real entries.
    - **Not yet:** loading the speech models (S-23.5, a later stage; for now they are listed in the file and passed over at start); Launch at Login on Linux and macOS (stage 6); the Settings page's stop button. New library: `windows-registry` 0.6.1 (MIT or Apache-2.0, Microsoft's), already built into the Gateway through another library, so nothing new is compiled. OVERNIGHT-DECISIONS.md 120 to 125.
  - **How to try part 3 by hand** (after `cargo build --release`, with Workshop quit: SWAP-IN-NEW-GATEWAY.cmd, then start Workshop):
    - **Launch at Login.** (1) Right-click the Runvil tray icon: Launch at Login is no longer greyed, and unticked (unless an older Gateway left its entry). Note whether it starts ticked, and leave it that way when you finish. (2) Choose it. Open Windows Settings > Apps > Startup: "runvil-gateway" (or "Runvil Gateway") is now listed and switched on. (3) Optional, only if you are happy to: sign out of Windows and back in with your usual sign-in (nothing here changes it): the Runvil icon appears by itself and no browser opens. (4) Right-click the icon again: Launch at Login is ticked. Choose it again: it is unticked, and after reopening Settings > Apps > Startup the entry is gone. (5) If you switch back to Workshop's own Gateway later (SWITCH-BACK-GATEWAY.cmd), untick it first if you do not want it; the entry starts whichever `runvil-gateway.exe` is in Workshop's folder.
    - **The speech choice** only matters on a true first run, when no `gateway.toml` exists. **Do not delete your own `<home>\.runvil\gateway.toml` to try it.** To try it safely, quit Workshop, then use a throwaway home folder in one Command Prompt window: `set USERPROFILE=%TEMP%\runvil-speech-try`, then clear the variables that could point elsewhere: `set HF_HOME=`, `set HF_HUB_CACHE=`, `set RUNVIL_GATEWAY_CONFIG=`, `set RUNVIL_PROFILE=` (each with nothing after the `=`), then `mkdir "%USERPROFILE%"`, then `cd /d` to this repo's `target\release` and run `runvil-gateway.exe --no-tray`. As soon as the window shows `wrote the first-run settings file`, press Ctrl+C (otherwise it starts downloading llama.cpp and the model into that throwaway folder). Open `%TEMP%\runvil-speech-try\.runvil\gateway.toml`: if you ticked Speech to Text when installing Workshop, it has two `[[stt_model]]` entries and `models = ["Qwen/Qwen3-4B-GGUF:Q4_K_M", "whisper-base-en", "whisper-small-en"]`; if you unticked it, no `[[stt_model]]` and `models = ["Qwen/Qwen3-4B-GGUF:Q4_K_M"]`. (`reg query HKCU\Software\Runvil\Runvil /v InstallSTT` shows which you chose: "unable to find" means ticked, `0x0` means unticked; it only reads.) Close the window, then delete the throwaway folder: `rmdir /s /q "%TEMP%\runvil-speech-try"`.
  - **Status (2026-11-21): your three answers applied, all checks pass.** What the Gateway now does:
    - **If serving ever stops by itself** (only a bug could cause it), the tray icon stays with `Error - serving stopped` until you choose Quit, instead of going after 3 seconds (your answer B). At once, downloads are cancelled and model servers stopped, so nothing holds memory or keeps downloading. Meanwhile Settings is greyed (its page is no longer served), the Workshop item and Launch at Login work as usual, but Workshop itself cannot connect, and a new Gateway cannot start until you Quit. Quit, Ctrl+C or closing the console finish the stop; if the icon itself has failed, the Gateway exits by itself instead of waiting unseen. Without a tray (`--no-tray`, `--print-url`, and every test build) it still exits at once, as before. Every other way to stop is unchanged.
    - **With speech declined at install**, profile `default` keeps the Qwen model and drops only the speech models (your answer A).
    - **Ctrl+C now has an outside test** (your answer A): a small test helper sends Ctrl+C only to the test's own Gateway, which runs in a console and process group of their own, so it can never reach your console or any other program. That helper is the only place in the test code allowed `unsafe` code. OVERNIGHT-DECISIONS.md 116, 120, 126, 127.
  - **How to try the answers by hand:** the error state cannot be caused by hand (only a bug stops serving by itself); the tests check it. The speech answer: as in "The speech choice" above, with speech unticked the file now has `models = ["Qwen/Qwen3-4B-GGUF:Q4_K_M"]`. Ctrl+C: nothing new to try; it works as before.

## 10. Sprint 9 (started 2026-11-21 afternoon)

- **10.1 Cross-site blocking for every request** (S-3.18; DECISIONS.md D-108, D-124; SPEC-UPDATE-2026-11-21.md section 1).
  - **Status (2026-11-21): built, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **A web page from another site can no longer use the Gateway, even with the key.** Before, only requests without a key were checked. Now every request a browser marks with another site's address (the `Origin` header) is refused before anything runs, whether it carries the key, the sign-in cookie or nothing: 403 with the code `origin_not_allowed` and the message `Requests from <that site> are not allowed.` This holds on every route: chat, model lists, loading, downloads, removing from disk, `/shutdown`, the page and the sign-in link.
    - **Nothing changes for Workshop, the Harness client or curl.** They send no `Origin` (checked in Workshop's public code: its proxy sends only the key, the path and the body), so they are untouched. The Settings page in your browser keeps working: its own calls carry its own address. In Workshop's panel the page talks only to Workshop, which calls the Gateway itself.
    - **Earlier answers stay first:** a wrong address in `Host` and another computer still get the bare 403, an unknown path 404, a wrong method 405.
    - **Not yet** (not-yet-built.txt, partly built): letting chosen websites in (the allow-list, S-3.19) and the public address (S-3.21); until then the message does not mention the allow-list (D-124). OVERNIGHT-DECISIONS.md 129 to 132.
  - **How to try it by hand:** nothing to try in Workshop (it should simply work as before). In a Command Prompt, with the Gateway running: `curl -i -H "Origin: http://evil.example" http://127.0.0.1:<port>/health` answers 403 with that message; the same without `-H ...` answers 200.
- **10.2 The spec update's other changes** (SPEC-UPDATE-2026-11-21.md section 1: S-1.1, S-5.13, S-8.8, S-3.14, S-11.4, C-5.3, R-93, S-21.28, S-21.29).
  - **Status (2026-11-21): built, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **A second launch leaves the running Gateway's log alone.** The "only one Gateway" lock is taken before the log is touched (D-105). A launch that finds another Gateway running writes its few lines to the console's error stream only, never into that Gateway's `gateway.log`; a failure before logging starts (for example the run folder cannot be made) goes there too. A launch that waited and then takes over now starts a fresh log, rotated like any start. Workshop's second-launch hand-off works as before.
    - **Several tool calls per reply.** When an app sends tools, the model server is now asked to allow several tool calls in one reply, unless the app says `parallel_tool_calls: false` (D-116).
    - **A 401 or 403 from the model server in the middle of a stream** now comes back as an `authentication_error`, as a plain answer already did (D-112).
    - **Model descriptions:** a link to a heading inside the description (`#usage`) is a link again; links back to the Gateway's own pages, and to this computer, stay plain text (D-113).
    - **Models under 32,768 tokens:** a downloaded model whose own limit is smaller still loads with its own limit, and the load's answer and its Local list row now carry the note "This model's own limit is <N> tokens, below the 32,768 that Workshop's chat needs, so Workshop's chat may not accept it." (D-122). **Not on the page yet:** showing that note under the row is a new piece of text the mock does not have, so it waits for your OK on a sketch.
    - **Keys in the log:** quoted secrets after every listed name are hidden (`api-key="…"` and `apikey='…'` were missed before), and the tests now name S-21.28 and S-21.29.
    - **Old-bug tests** now give each GitHub issue's full address (R-93).
    - **Not yet:** S-23.10 (speech, not built); the "does not fit at 32,768" messages (S-12.36, S-12.38) come with fitting. OVERNIGHT-DECISIONS.md 133 to 138.
  - **Questions for you:** (1) a link to a heading in a description has nowhere to jump to (the cleaning removes the headings' names), and clicking it moves the page to the Local screen, because unknown page addresses go there (S-20.7). Keep the links, or show them as plain text? (2) A downloaded model whose file header cannot be read loads with the model server's own size; S-11.4 read literally says 32,768. **The owner's answers (2026-11-21), to build next sprint:** (1) the links jump inside the description, as the spec says (D-113); (2) follow the spec: 32,768. The Local page's "under 32,768 tokens" note (S-20.10) waits for feature 36.
  - **How to try it by hand:** with the Gateway running, start `runvil-gateway.exe` a second time from a Command Prompt: the page opens as before, and `%USERPROFILE%\.runvil\logs\gateway.log` gains no new lines from it.
- **10.3 dotenvy and R-7's libraries** (SPEC-UPDATE-2026-11-21.md section 4; REQUIREMENTS.md R-7).
  - **Status (2026-11-21): built, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **`.env` is read with dotenvy 0.15.7** (MIT), as R-7 says and as you answered. Still: only the `.env` beside the settings file, loaded before anything else starts; a variable already set wins; a byte-order mark is fine; a bad line still stops the start with `.env (<path>) line <n>: expected NAME=value`. **Different now:** `KEY=value # note` gives `value`; `$NAME` and `${NAME}` inside a value are filled in (not inside `'...'`); `\"`, `\`, `\$`, `\n` work, and any other backslash is refused, so a Windows path must be in single quotes (`HF_HOME='C:\Users\me\hf'`); `KEY=two words` without quotes is refused; a quoted value may span lines. OVERNIGHT-DECISIONS.md 88 and 139.
    - **The command line** is written with clap's `derive` (R-7). Nothing you see changed: every option, help text, message and exit code is the same (checked against the old definition, then that check removed). 140.
    - **Numbers in requests** are now read exactly (`serde_json`'s `float_roundtrip`, R-7): before, about 3 in 10 numbers with very large or small exponents changed in their last digit on the way to the model server. No answer the Gateway gives changed. 141.
    - **The computer's proxy settings** (R-7's `system-proxy`): downloads from GitHub and Hugging Face in a release build follow `HTTPS_PROXY` and the like, else Windows' Internet settings; certificates are checked by Windows (already so). Test builds never use a proxy, so tests never read your proxy settings (R-42); a new test proves it. 143.
    - **Not added:** `tower` (R-7, "for middleware"): the Gateway has no middleware yet, so it is on the "later" list. 142.
  - **Question for you:** a release build sends requests for a Hugging Face address on this computer (a local mirror) through a configured proxy unless the proxy's exceptions list it; reqwest does not skip this computer by itself. On the "later" list unless you want it now. **The owner's answer (2026-11-21), to build next sprint:** never send this computer's addresses through a proxy.
  - **How to try it by hand:** nothing to try in Workshop; it should work as before. If your own `%USERPROFILE%\.runvil\.env` has a value with a space, a backslash or a `$` that is not in single quotes, put it in single quotes before your next start: otherwise the Gateway refuses the line (space, backslash) or fills in a variable (`$`).
- **10.4 Feature 7: who may connect, this computer and other computers** (ROADMAP-MENU.md feature 7; C-10.2, C-10.4, C-1.5, C-1.6, C-8.1; S-3.2 to S-3.6, S-2.28, S-20.1; old bug https://github.com/cppalliance/runvil-gateway/issues/26).
  - **Status (2026-11-21): built, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **Programs on this computer need no key for chat and the model list.** A program on this computer that sends no key may chat with local models (`/v1/chat/completions`, exact model names only, nothing downloaded) and read `/v1/models`, as it already could load the page. Workshop and the Harness client keep sending the key, so nothing changes for them; the Harness client's own keyless mode now works. The other routes the spec lists (web search, other chat shapes, `/v1/models/<id>` and so on) get the same rule when they are built.
    - **Everything else still needs the key**, now with clear words: "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray." A browser on another site, or another computer, is told why the key is needed. A web page from another site is still blocked first (10.1).
    - **`trust_loopback = false`** in `gateway.toml` (by hand) now works: then every route except `/health` and the sign-in link needs the key or the sign-in cookie, the page included.
    - **Other computers:** routes that read secrets, write files or start programs (the page, `/shutdown`, the library, downloads, Hugging Face, `/admin/system` and the rest the spec lists) answer another computer with a bare 403 before the key is looked at; chat, the model list, loading and status work from another computer with the key. This was mostly so already; a test now checks every route against the spec's list.
    - **A fixed address:** `bind = "127.0.0.1:8090"` (any port) in `gateway.toml` keeps that address at every start, so a program given the address and the key can reach it without the discovery file (C-1.6).
    - **Home network (optional):** `lan_access = true` (and `lan_port`, default 8090) under `[server]` makes the Gateway also listen on every IPv4 address of this computer from the next start. Phones and other computers then need the key, cannot use the this-computer-only routes, and the name check does not apply to them. The main listener and `gateway.json` do not change. If the port is taken, the log says so and the Gateway goes on serving this computer.
    - **Old bug #26:** a test asks every route without the key, as a program and as the page would: only the routes above answer, and no answer contains the key or the saved Hugging Face token.
    - **Not yet** (not-yet-built.txt): switching home-network access on or off without a restart and the list of addresses (they come with the settings routes); IPv6 for the home network ("later" list); outside tests from another computer (they would make Windows ask about its firewall, so those checks are tested inside the code). OVERNIGHT-DECISIONS.md 144 to 148.
  - **How to try it by hand:** with the Gateway running, in a Command Prompt: `curl http://127.0.0.1:<port>/v1/models` (no key) lists the models; `curl -i http://127.0.0.1:<port>/admin/status` answers 401 with the new message. For the home network, add `lan_access = true` under `[server]` in `%USERPROFILE%\.runvil\gateway.toml` and restart: Windows will ask whether to let the Gateway through its firewall (your choice; nothing in the tests does this). Then from a phone on the same Wi-Fi, `http://<this computer's address>:8090/health` answers. Remove the line to switch it off.
- **10.5 Feature 8: model servers: records, leftovers and restarts** (ROADMAP-MENU.md feature 8; S-1.13 to S-1.15, S-1.17 to S-1.20, S-1.11; WHAT-TO-STEAL item 2).
  - **Status (2026-11-21): built in three parts, all checks pass; waiting for the fresh helper's review.** What the Gateway now does:
    - **It keeps a list of the model servers it starts** in `<home>\.runvil\run\gateway.children.json`: for each, its own process number and start time, the model server's, and the program's path. A model server is added the moment it starts and removed when the Gateway stops it (unload, making room, a failed load, a restart, quitting) or notices it died. The file is always written whole and renamed into place, so it is never half written; a damaged file counts as empty.
    - **After a crash, the next start cleans up.** If an earlier Gateway died and left model servers running, the next start stops them, but only a process that is provably the one on the list: the same process number, the same start time (to the second, never "unknown") and the same program. A process that merely reuses the number, or another program, is never touched; entries of another Gateway that is still running are left alone. The log says how many were stopped. (On Windows the model servers normally end with the Gateway anyway; this is the safety net.)
    - **A model server that crashes is started again by the next request.** A chat naming a model whose server died loads it again (same rules as any load, making room included) and is then answered by the new one. If the restart fails, the chat gets the load's error and the model shows `failed`. If the chat is cancelled while the model is restarting, the restart is abandoned and the model goes back to not loaded.
    - **One retry.** A chat that could not even connect to its model server is sent once more (after the same crash check); one whose connection broke after it was sent is never sent twice.
    - **Not yet** (not-yet-built.txt): showing the restart count in `/admin/status` (it is counted; `local_models` is feature 11); loads started by requests (`load_on_request`) and requests waiting for a load; a test for the connect retry itself; removing leftover processor-only copies (S-1.16, feature 9). OVERNIGHT-DECISIONS.md 149 to 156. After the fresh review (decisions 157 to 160): a cancelled restart always ends (back to not loaded), only the chat that began a restart can cancel it, a model server that will not exit stays on the list for the next start, and a list file another program holds for a moment no longer loses entries. The record and the clean-up work on Windows only for now.
  - **How to try it by hand:** load a model, then end its `llama-server.exe` in Task Manager: the model disappears from `/v1/models`; the next chat to it takes a moment longer (the model loads again) and is answered. `%USERPROFILE%\.runvil\run\gateway.children.json` lists the running model server while the Gateway runs.
