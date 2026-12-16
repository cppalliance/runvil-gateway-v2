# Later

Things left for later stages (CLAUDE.md: anything extra goes here, not into
the code).

- **An idea for the owner from feature 6, part 2 (the tray)** (the spec says
  nothing of it; OVERNIGHT-DECISIONS.md 117): look for Workshop beside the
  Gateway each time the menu opens, not only when the icon appears.
- **An idea for the owner: check a model's file before unloading the one
  before it** (milestone 5.2's review; OVERNIGHT-DECISIONS.md 15). The
  load route follows S-10.5's order: it makes room, then looks for the
  file, so loading a model whose file is missing unloads Workshop's model
  for nothing. Checking first would keep it loaded, as D-83 already chose
  for adapters. A spec question.
- **Ideas for the owner from milestone 5.3's review** (the code follows
  the spec as written, S-20.10; the spec side may want these):
  - a model that is not downloaded shows "0.0 GB" and the badge for size
    0 ("Fits GPU"); hiding its size and badge would say more;
  - a failed `GET /admin/model-info` shows nothing; a red notice would
    say why the tags are missing.
- **Ideas for the owner from milestone 8.3 (model descriptions)** (the
  spec says nothing of these; OVERNIGHT-DECISIONS.md 65 to 68):
  - a model card that fails to load (not a 404) is left out quietly, as a
    failed `GET /admin/model-info` is; a note could say why it is missing;
  - nothing shows while the card is asked; a "Loading README…" line
    could;
  - links in the card cannot open inside Workshop's panel (its frame
    allows no new tabs, S-20.16); the page could say so, or show the
    address to copy.
- **Left out of MVP 2 (PLAN-MVP2.md section 5), for later stages:**
  - models already in the Hugging Face cache, LM Studio or Ollama, scan
    folders and chosen download folders (S-19.6, S-19.10 to S-19.19,
    S-18.22 to S-18.25);
  - gated and private Hugging Face models (need the saved token, stage 4);
  - Xet downloads (S-18.9 to S-18.11) and ModelScope;
  - the "changes not applied" bar (S-20.21, `GET /admin/config-dirty`);
  - keeping the chosen model across a restart (Profiles, S-20.22);
  - load settings per model on the page (S-20.30);
  - "Show in Explorer", favourites, low-disk warnings, finer "fits" marks,
    "Gated" and "Private" badges (S-20.34, S-20.35, S-20.39, S-20.40,
    S-20.42);
  - the 403 for other computers on the page and its routes (C-10.4,
    S-3.4; stage 3);
  - the mock's extras the spec leaves out: likes, downloads and age on
    Local rows, every quantization in a local model's details, parameter
    counts;
  - browsers other than Chrome (QA.md, R-87);
  - security advisories of the web libraries (`npm audit`).

- **The test safeguard on Linux and macOS** (fix before stage 6, other
  platforms). There, the safeguard's real-home lookup reads `$HOME`, which
  tests replace, so it cannot tell the real `~/.runvil` apart. And it works
  out `..` from the text alone, which is right on Windows but wrong where
  `link/..` climbs out of a linked folder.
- **More of the fake outside services** (`gateway-fakes`, add with the stage
  that needs each; R-46 lists the full set). The MVP's fakes leave out:
  - fake llama-server: `/v1/completions`, `/v1/embeddings`, `/rerank`,
    `/tokenize`, `/detokenize`, `/metrics` and `/slots` (speed readings,
    S-21.25, and saving conversations, S-10.18); refusing an unknown option
    at start (S-11.17); vision (`--mmproj`, `modalities`); several models at
    once in one state folder (start numbers are counted from one shared
    record);
  - fake Hugging Face: the token-refused path (`Invalid credentials in
    Authorization header`, S-17.6); Xet (`X-Xet-Hash`, S-18.9 to S-18.11);
    search and model pages (S-17.13, S-17.14); fake ModelScope (S-17.3,
    S-18.8);
  - fake GitHub: `releases/latest` and release notes (S-13.28); `.tar.gz`
    builds (S-13.12); a ready-made rate-limit rule (tests write one with
    `Rule` today, S-13.9);
  - a way to hold a build folder "in use", so S-13.14's retries on "access
    denied" get a test (the `--version` time limit is tested with a system
    program that does not answer), and the same for a downloaded model file,
    whose rename from `.part` into place retries the same way (milestone
    2.2);
  - fake online providers and a fake search provider (R-46, stage 3).
- **Launches, the log and stopping** (left from milestone 1.2):
  - (done in sprint 9, 2026-11-21, with S-1.1's new order, D-105: a
    launch that wins after waiting now rotates, and a losing launch never
    opens `gateway.log`.)

- **The llama.cpp install** (left from milestone 2.1's review):
  - (dropped by the owner, 2026-11-22, decision 346: there is no pinned
    build any more, so no pinned digest to check.)
  - after a checksum retry the `downloading: N%` log lines repeat from 0;
  - (feature 9a review) GitHub release-list pages have no size cap or
    overall time limit beyond 30 s to connect and 60 s of silence
    (decision 180); no lock between `--install-llama-cpp` and a running
    Gateway (decision 172), so two installs at once can still meet in the
    repair step (decision 182); options given with `--install-llama-cpp`
    that it ignores, such as `diagnostics` (decision 184); right after start
    the update check answers `source: "none"` until the start-up look ends
    (decision 190).

- **The model download** (left from milestone 2.2):
  - the SHA-256 is worked out in a second read of the finished file (S-18.5
    says "read in full"); working it out while the bytes arrive would save
    reading 2.5 GB again, but a resumed `.part` file would then need its
    first part read anyway;
  - the download is not logged as it goes (no `downloading: N%` lines),
    only its start-up line, retries and the end;
  - the test frame's first-run exception (`GatewayCommand::first_run`)
    relies on the Gateway downloading nothing when it finds no model server
    program; a stronger guard would be a way to name the Hugging Face
    address outside the settings file, which the spec does not have.

- **Starting offline** (the owner's answer, 2026-11-19): a start-up load
  whose model is already downloaded still asks Hugging Face for the file
  list, so with no network it fails. Using the files already on the
  computer (S-18.7) waits for a later stage.
- **Running on the processor** (the owner's answer, 2026-11-19): no
  settings key for it; the command-line version (S-13) only if Vulkan
  misbehaves.

- **Model servers** (left from milestone 2.3):
  - the start-up options read from the build's `--help` (S-11.8, S-11.11,
    S-11.13) are built (milestone 3.2), and the memory formats
    `cache_type_k` and `cache_type_v` (S-11.8, the owner's decision of
    2026-11-19), but not their `extra_args` exceptions, `flash_attention`
    or `GET /admin/llama/options` (S-11.14). The MVP still passes `--fit on`
    without reading the help, which the pinned build b12503 has;
  - the model's `extra_args` and `env` keys (S-1.7, S-11.3, S-11.23) and the
    other load settings of S-11.1;
  - the resident memory counting as load progress and published as the
    loaded bytes (S-1.11, S-10.22), and the `Starting <name> <p>%` text
    (S-10.23);
  - a `[[local_model]]` whose `source` is a link (S-18.37) is skipped at
    start-up without a log line;

- **The chat route** (left from milestone 3.1):
  - prompt progress (S-8.3, `return_progress`); the early stream's
    `: queued` and `: admitted` comments and request id (S-8.2, S-8.12,
    S-8.17), and the early stream on the other model routes;
  - the first-word and stall time limits (S-8.5, S-8.6) on the routes and
    online providers not built yet (built for local chats in milestone
    8.2), waiting for a
    request slot (S-8.12), request ids (S-8.17), cancelling (S-8.21), and
    the `gateway_stopping` error event when the stop sequence's 10 seconds
    run out (S-8.7): today the connection is simply dropped;
  - the request checks of section 5 (S-5.1 to S-5.12, S-6.12: a bad
    `reasoning_effort` or `thinking` is ignored, not refused), the default
    reply length (S-5.14: `max_completion_tokens` is left out), a fixed
    seed's `cache_prompt: false` (S-5.15), prefill (S-5.22:
    `continue_final_message` is never sent), the sampling fill-in of section
    6, tool-call repair (section 7) and the thinking split (S-6.16, S-6.17);
  - model names beyond the exact name (aliases, letter case, S-9.10 to
    S-9.15) and `[local] load_on_request` (S-10.2, S-10.3) (`[server]
    max_request_mb` is now read, feature 4);
  - the security headers on every reply (S-3.20), and the keyless local
    callers of C-10.2 (the chat route needs the key);
  - reqwest adds `Accept: */*` to every request to a model server, though
    S-4.2 names only `Authorization` and `Content-Type`; harmless for now;
  - a model server answering with a redirect or another 3xx status passes
    it on as a `server_error` with `upstream_error` (S-4.18 names only 4xx
    and 5xx).

- **The model-server options and the Harness tests** (left from milestone
  3.2):
  - when the `llama-slots` folder cannot be created, `--slot-save-path` is
    left out with a warning and the load goes on (S-11.11 says only that
    the folder is created before the start);
  - a help that runs and prints something counts as read whatever its exit
    code; one that prints nothing, cannot be started or passes 10 seconds
    counts as unread (S-11.14's `probe_ok` names those three cases);
  - `cargo xtask harness-tests` builds the Harness client's tests with this
    workspace's toolchain (1.100.0), not the checkout's own pin (1.99), so
    that running it installs no toolchain (the owner's choice, 2026-11-19);
  - a help read that failed (say a slow first `--help` while the antivirus
    scans a new program) is not tried again until the program file changes
    or the Gateway restarts, since S-11.13 reads it "once per program
    file"; a retry stays here for later (the owner, 2026-11-28: keep the
    spec as it is now);
  - the Harness client suite sends no `tools` through the real client:
    its tool list (`ToolSchema`) has no public constructor in the client's
    API (only in the internal `runvil-model-client` crate, or through a
    whole Engine run); the Gateway's handling of `tools` is checked with
    raw requests (C-4.1).
- **Found with the real model and the real network** (milestone 3.3):
  - model-server logs `llama-<name>-<port>.log` pile up in
    `gateway-v2\logs`, one per start, with no clean-up;
  - `/admin/status` `loading_models` leaves out a start-up model that is
    waiting for llama.cpp to install (Workshop does not read the field);
  - a llama-server named by `RUNVIL_LLAMA_SERVER` or found on `PATH` is
    used instead of installing the pinned build (S-13.1's order, as
    designed);
  - on every start the progress summary says `Downloading <name>` and
    `0%` while the repo's file list is read again (S-18.2), even when every
    file is already there and nothing is fetched; S-18.35 speaks only of a
    download that runs (question for the owner, 2026-11-19).
- **The sign-in cookie** (from milestone 4.3's review; for the spec side
  to consider, S-3.3): browsers do not keep cookies apart by port, so
  every server on `127.0.0.1` the browser visits receives
  `runvil-gateway-session`, and a program on this computer that gets it
  could replay it with a forged `Sec-Fetch-Site: none`. This comes from
  S-3.3's design (a cookie with `Path=/` and no port), not from the code.

## Partly built IDs

Spec IDs the MVP builds only in part are listed in `not-yet-built.txt`, each
on a `partly built:` line that says what is missing, so the ID check keeps
them in view. A line comes off only when its ID is fully built (the owner's
rule, 2026-11-18).

## Keys written by hand

The spec is silent; decide later:

- a very short key is hidden from the log by its exact value wherever it
  appears, so ordinary words in log lines can come out garbled;
- a key with spaces around it never matches, because the key a caller
  sends with `Bearer` is trimmed.

## Proxies (sprint 9, 10.3)

The spec is silent; decide later (OVERNIGHT-DECISIONS.md 143).

- **Built (milestone 13.7, the owner's answer of 2026-11-21, OVERNIGHT-DECISIONS.md 163):**
  this computer's addresses (a local mirror in `[hf] base_url`) always go
  direct, even when the environment or Windows' Internet settings name a
  proxy.
- a name that only looks up to a loopback address (through DNS or the
  hosts file) still goes through a configured proxy: only `localhost`,
  names ending `.localhost` and loopback addresses written out go direct
  (the conductor's choice in the 13.7 review).
- `tower` (spec R-7, "for middleware") is added when something built needs
  middleware (OVERNIGHT-DECISIONS.md 142).

## Home-network access (sprint 9, feature 7)

- Listening on this computer's IPv6 addresses too: the home-network
  listener takes every IPv4 address only (OVERNIGHT-DECISIONS.md 145).

- No overall time limit on reading one GitHub release (install, update and
  switch): each read has GitHub's 30 s connect and 60 s per-read limits, so
  a server sending a byte a minute could keep the llama.cpp job running.
  The spec gives no overall figure (sprint 11, 9e review).

- Windows sign-out: the Gateway is ended without its clean stop (12.10
  review); the spec says nothing (decision 349).

- The checksum read after any finished download (Hugging Face too) does not
  notice an unload until it ends; a web-link copy check does (12.11 review).

- Discover could warn before a download when a model's own context is under
  Workshop's 32,768 tokens (runvil#171; the owner, 2026-11-22: later, not now).

- Saved keys and the secret key are not wiped from memory after use (would
  need a new library such as zeroize; 12.16 review).
- The log hides a saved key by its exact text, so a very short key ("test")
  also blanks matching words; it never leaks a key (12.16 review).

- **A box on the Remote page to type a model's context size** when the
  provider and the model sheet give none (S-16.32 allows one; the owner,
  2026-11-23: later; decision 408).
- **A screen for named keys** (feature 27; the spec has routes but no screen;
  the owner, 2026-11-23: later).
- **A screen for the request monitor** (feature 28; the spec has routes but no
  screen; the owner, 2026-11-23: later).
- **A dry run can test guesses at a variable's value** (14.2 re-check):
  messages put a variable's name back wherever its value appears, so an
  alias named after a guess shows the name when the guess is right, and a
  very short value or ordinary word is replaced across all messages. Low risk
  for long keys; a value trimmed or escaped before it is quoted isn't caught
  (decision 411).
- **A size cap for the Gateway's own log at a chatty log level** (14.4
  review): a program with the Gateway's key can set `log_level = "trace"`,
  which stays across restarts with no size limit during a run, or `error`,
  which hides warnings. The spec allows both (decision 415).
- **A misleading list after a wrong-shape hand edit** (14.6 review): if
  `[alias]`, `[profile]` or `[local_model]` is hand-edited into a single
  table, the admin list shows every running entry as `pending: "removed"`,
  though applying is refused and nothing is written wrong. Also moving local
  model entries onto the shared engine for named lists (decision 419).
- **A second `<...>` inside a `Link` parameter** (14.9 re-check): the relay
  rewrites only the first `<...>` in each `Link` part; only Hugging Face or a
  mirror could send a second one, never a caller.
- **Wording when a program's own Hugging Face token is refused** (14.11
  review): the spec's lines (S-17.6, S-17.7) say "the saved token" and
  "update or clear it in Settings", which could mislead a program that sent
  its own token with a load; kept as the spec says (decision 429).
- **A separate code area for online providers** (29a-1 plan, decision 435;
  answered by the owner, 2026-11-24: keep the layout as it is): the online code now sits in `chat` and
  `settings`; a top-level `online` area (connections, sending to
  providers, provider errors, the cloud sheet, the endpoint routes) would
  keep it together. Moving it needs the owner's OK.

## Typing in a model by name (the owner, 2026-11-26)

- **Adding a model by typing its name and context size**, for a provider
  whose list in the cloud sheet is empty (today Groq and 7 others,
  REPORT-TO-OTHERS.md row 4) and for custom endpoints (a local server or
  a proxy, feature 30). S-16.32 lets the owner give a context size, but
  S-20.20 gives the page no box for it (decision 408). A spec question:
  SPEC-QUESTIONS.md row 47.

## From the owner's answers of 2026-11-26 (decision 512)

- **Empty text parts in an Anthropic chat:** a user message whose content
  is a list holding only empty text parts is still sent (Anthropic refuses
  it); leave those parts out too, as a user's empty message already is
  (decision 477).
- **Download links on Settings > API:** links to download the OpenAPI file
  and the settings schema (the approved sketch's extra, not in the spec).

## From the 16.47 review

- **The folder window and the keyboard:** Escape to close "Choose a folder", and focus kept inside the window while it is open (not in the approved sketch).

## From the 16.31 review

- **The installer's .runvil copy:** check free space before copying (needs a second small unsafe call, `GetDiskFreeSpaceExW`), and show progress while it copies. Today a full drive makes the copy fail, the swap stops and nothing changes.

## From the Logs sketch (decision 538)

- **Filtering a log** by level or words (the spec doesn't ask for it).
- **Finding a request by its monitor id** (the `X-Runvil-Monitor-Id` a reply carries, S-21.24).
- **Loads, unloads and downloads as rows of the request monitor** (S-21.27, on not-yet-built.txt as planned later).
- **Saving one log alone** (Export logs saves all of them in one ZIP).
- **Copying a line** of a log.
- (A clean-up of old model server logs is already on this list, under S-1.12 and D-97.)

## Model folders: the "Slow" limit (the owner, 2026-11-27)

- If network drives often show "Slow" on the Model folders screen, raise the per-folder limit from 5 to 10 seconds (decision 531 set 5).

## The public address (milestones 18.5 and 18.6, review)

- **Check `cloudflared`'s Windows signature** before running it, besides
  the published checksum it is checked against now.
- (Moved up by the owner, 2026-11-28, decision 620: slowing down repeated
  wrong-key tries through the public address is now milestone 18.8, and the
  public address stays unavailable until it is built.)

## Load settings on the load route (milestone 19.7, review)

- **Clearing a remembered chat template with a call:** today a load route
  call with a blank `chat_template` counts as not giving one (S-11.18:
  blank means not set), so it can't clear a template an earlier call left
  behind; removing the model's entry (S-10.27) or restarting the Gateway
  does. A blank value that clears it could be added later.

## The model server's own routes (milestone 19.10)

- **Try it on `/detokenize`:** the API page's key guard takes its `tokens`
  field for a key, so Try it there refuses any real body (recorded in
  `web/tests/typed-keys-guard.test.ts`). Later: let the guard accept
  `tokens` on that route, or give `/detokenize` no Try it button.
- **A small bug seen in milestone 20.11 (sprint 20): a wrong value for a
  required key also says the key is missing.** For example an
  `[[stt_model]]` with an unknown `role` gets the right problem plus a
  second, misleading "role is missing" (the settings check drops the bad
  key, then finds it missing). It affects every required key in every list,
  so the fix belongs in the shared settings check; the outside test
  `e1_13_...` in `config/stt_models.rs` tolerates the second line today and
  changes with the fix.
- **Seen in the real-speech check (milestone 20.13, sprint 20): a
  vocabulary word can leak into the fast text.** With 300 made-up
  vocabulary terms, two fast (interim) texts briefly contained one of them
  ("Runvil053"), which nobody said; the accurate text did not. Vinnie's
  guard against invented text did not catch it. Real names may behave
  differently; worth a look if owners see it, and a spec question if the
  guard should cover vocabulary words.
- **Left out of Vinnie's voice code (sprint 20), worth keeping in mind:**
  whole-file transcription (`POST /v1/audio/transcriptions`, C-15.4,
  feature 42); his quality scores and hour-long and LibriSpeech runs; his
  Miri safety runs (no CI for the MVP); and the 2-second `audio_queue_lag`
  measure the spec asks for (SPEC-QUESTIONS row 76).
- **From sprint 21 (Gemini, PLAN-29a-3.md):** Gemini's thinking switch and
  effort (with feature 30, S-16.51); embeddings through Google's own format,
  if wanted (S-16.4 refuses them on a connection in Google's format today).
- **From 22.1 (swap installer, decision 634):** Workshop's uninstaller leaves
  `Switch-Runvil-Gateway.exe` and the backup `runvil-gateway.exe.original`
  behind in the Runvil folder.
- **The swap installer itself (the owner, 2026-11-30):** the owner prefers
  the two double-click files (SWAP-IN-NEW-GATEWAY.cmd, SWITCH-BACK-GATEWAY.cmd)
  and the share kit (`cargo xtask share-kit`, 22.3). `Swap-In-New-Gateway.exe`,
  the kept `Switch-Runvil-Gateway.exe` and `cargo xtask swap-installer` wait
  here; their code and tests stay in the repo (crates/swap-installer, xtask),
  nothing deleted. Also waiting with it: a Start-menu entry for the switcher.
- **The Google Drive zip for GET-NEW-GATEWAY.cmd (the owner, 2026-12-03:
  revisit later).** The zip on Drive is still the 2026-11-30 one (checked by
  download: SHA-256 40d7ddf6...), so GET-NEW-GATEWAY.cmd installs the old
  build with the stuck "Gateway activity" bar. The conductor cannot replace
  a Drive file: the Drive connection refuses uploads over about 7 MB and
  the zip is about 8 MB, and Claude in Chrome was not connected. Options
  found: the owner replaces the file once per build (Upload, "Replace
  existing file", same link); or Claude in Chrome connected once, then the
  conductor replaces it; a split download was considered and dropped (new
  links every build). Until then the owner uses SWAP-IN-NEW-GATEWAY.cmd.

- Embedding helper's resolve route (`GET /admin/embedding-model/resolve`, S-15.41) asks Hugging Face with no token for now, so a private or gated repo answers "not found". Add the caller's own token as the load and download routes do (S-3.8, S-18.13). Noted in 24.10's review fixes.
- Verifying a chosen embedding model (`PUT /admin/config`, S-15.39 step 2) also asks Hugging Face with no token, so a private or gated repo is refused unless `force` is sent; use the caller's own token as above. Only `PUT /admin/config` verifies; the section and resource routes do not (S-15.39 names the staging request's `force`). Noted in 24.11's review fixes.
- **Tidying the repo (the owner, 2026-12-03: not yet).** Move the 65
  planning documents from the top level into one folder (needs the owner's
  OK as a new top-level area), and replace sprint/milestone history in code
  comments (about 93 files, e.g. "the 13.3 review") with spec IDs or
  KNOWN-PROBLEMS entries, with a check against new ones.
