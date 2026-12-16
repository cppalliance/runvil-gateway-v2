# Decisions made overnight (2026-11-19 to 11-20)

The owner asked: when a decision is within the spec and easy to change
later, take the recommendation, write it here, and keep going. Each entry
says what was decided, why, and how to undo it.

**The owner's answers (2026-11-20):** the owner accepts the choices in
entries 57, 37, 55, and 31, 32 and 36 as they stand. Every other entry
marked for the owner (for example 58) is still open.

## Chrome (step 0)

1. **The alarm may go off even when Chrome made no failed sign-in.** The
   Security log can't be read without an administrator, so the alarm
   watches Chrome's profile file and trips on any doubt. A false alarm
   only stops the browser tests; your look at the Security log decides.
   *Undo:* none needed.

## Page work in sprints 5 to 7 (from WHAT-TO-STEAL-CHECK.md, item 6)

You asked for new page work to follow the front-end lessons from the
start. Existing code is not moved. For the new work only:

2. **Shared state lives in `web/src/services/`** (for example the model
   list and the downloads), one store per subject. Imports go one way:
   `core` (base) ← `services` ← `screens` and `parts` (ui). `cargo xtask
   web-check` enforces the direction. *Undo:* move the folder into `core`.
3. **Listeners clean up after themselves.** Timers and watchers return a
   "stop" that the screen calls when it closes. *Undo:* none needed.
4. **Each part's styling sits next to its code.** *Undo:* merge the files.
5. **Tests sit next to the code** (`name.test.ts` beside `name.ts`) for the
   page's logic (filters, fit badge, progress), run by Node's own test
   runner with no browser. The check allows a test to import the file
   beside it. This matters now because the browser tests are off: without
   it, the new screens' logic would have no test at all tonight.
   *Undo:* move the tests into `web/tests`.

## Server (sprints 5 to 7)

6. **The approved code layout is followed as written** (PLAN-MVP2.md,
   "Code layout"): load and unload join the existing `llama` and `http`
   parts; the download manager is the new `downloads` part, reusing the
   existing first-run `download` code rather than copying it.
7. **From WHAT-TO-STEAL-CHECK.md, built along the way because the spec
   already asks for them:** settings and download records saved through a
   temporary file then a rename (6.2); a 30-second limit on calls to
   Hugging Face (6.1); bad model files never crash the Gateway (5.1).
   "JSON-only bodies" and time limits on the chat relay are left for you
   (they touch the spec); generated TypeScript types go on the later list.

## The list (milestone 5.1)

8. **A model's details leave out `recommended_sampling`.** The spec
   (S-9.17) asks for it, but it needs the tables of recommended settings
   per model family (S-6.3 to S-6.5), which are not in MVP 2, and the page
   does not use it. *Undo:* add it when those tables are built.
9. **A Hugging Face repo that is not on the computer gets "not found".**
   Asking `GET /admin/model-info` about a repo you have not downloaded
   (S-9.18) is planned in the spec but not in MVP 2; until it is built,
   such a name is answered like any unknown name (404 `model_not_found`).
   The page only asks about models on its list. *Undo:* build S-9.18.
10. **A downloaded model's details say it loads with 32,768 tokens**, or
    its own maximum when smaller (your answer to question 1). The other
    load settings (graphics layers, parallel, extra options, cards) are
    shown as not set, because the MVP passes none. *Undo:* none needed.
11. **A settings model named by a file path** shows `GGUF` as its quant
    (reading quant labels from file names, S-9.14, is not built), "path"
    as its location (or "gateway" when the file is in the models folder),
    and cannot be removed from disk (S-19.43 is later). A model given by
    a web link is listed as not downloaded. *Undo:* none needed; these
    follow the spec once S-9.14 and S-19.43 are built.
12. **Hiding paths from programs holding the key** (S-3.10) and the
    location codes (S-3.11) are in the new `library` part
    (`library/hide.rs`), the only part that needs them now. When 5.2's
    status and load-progress routes need them too, they will use them
    from there. *Undo:* move the file to a shared place.
13. **Bad model files and slow disks are read with limits**: at most 64
    MiB of a file's header; both routes wait at most 10 seconds in all for
    the disk (a stuck read is never started twice), then answer with what
    is known (the last list read, or the settings' models; details without
    the header's values). Disk work that fails answers 500
    `blocking_task_failed`, never an empty list (the error the spec gives
    `/v1/models`, S-9.1). A cut-off, random or hostile file
    reads as "unknown", never a crash (WHAT-TO-STEAL-CHECK.md, item 7).
    *Undo:* change the two numbers in `library/gguf.rs` and `library.rs`.

## Load and unload (milestone 5.2)

14. **A load keeps going when its caller goes away.** Workshop's panel
    stops waiting for an answer after 30 seconds (C-8.4), and a big model
    can take longer to load. So a `POST /admin/load-model` whose caller
    goes away does not stop the load; the page follows it with
    `GET /admin/load-progress`. S-1.19 ("a load abandoned by its caller")
    is read as covering requests on the model routes. *Undo:* stop the
    load when its caller goes.
15. **A missing model file is found in S-10.5's order** (the review's
    finding; the spec wins, the conductor's decision): room is made first,
    then the file is looked for. So loading a model whose file is missing
    unloads the model before it and then answers 400 `model_file_missing`.
    Checking the file first, so Workshop's model stays loaded, is on
    LATER.md as an idea for you. *Undo:* none needed.
16. **`[local] max_loaded_models` is not read yet**: its default, 1,
    applies (one model at a time, as the plan says). The settings file
    reader is at its size limit; the key comes with the settings work.
    *Undo:* read the key.
17. **The load answer** gives `status`, `model`, `evicted`, `context` and
    `max_context` (always `null`: the MVP makes no fitting plan, S-12);
    `recommended_sampling` is left out as in decision 8. The unload
    answer's `was_loaded` is true whenever a running model server was
    stopped, a half-started one whose load was cancelled included (S-10.8).
    *Undo:* none needed.
18. **Small readings:** `GET /admin/load-progress` with no `model` and no
    model known at all answers the same 400 as with several; a model given
    by a web link cannot be loaded yet (502 `model_load_failed`, and it
    shows as failed); the three routes take the key from other computers
    too (S-3.4; the MVP still listens only on this computer). *Undo:* none
    needed.
19. **`force` cuts a reply by stopping its model server**; the
    `model_unloaded` event of S-8.7 comes later. A vision model's picture
    part counts toward the bytes to load (S-10.22) but is not given to the
    model server yet (S-14 is later), so it loads without vision. *Undo:*
    none needed; both follow the spec once built.
20. **A downloaded model whose header cannot be read** (its own maximum
    context unknown) loads with no context set, so the model server uses
    the model's own; it is never given more than the model has, but the
    memory used may be larger than at 32,768 tokens. At load time the
    header gets 60 seconds to be read (the list's 10 seconds are too short
    for a slow disk); `GET /admin/model-info` then shows `context` as
    `null`. *Undo:* choose a fixed context for the unknown case.
21. **The loaded bytes are an estimate.** They come from the model
    server's resident memory (its working set on Windows), which leaves
    out what goes to the graphics card and may go above the file's size;
    the fraction is capped at 1, never goes back during a load, and is 1
    once the model is ready. *Undo:* none needed.

## The Local screen (milestone 5.3)

22. **Rows show the page's own mark** (the Runvil icon) for every model.
    Publishers' pictures (S-20.29) load from Hugging Face's site and need
    the fake Hugging Face's pictures in the browser tests; they come with
    Discover (sprint 6). S-20.9 stays "partly built" for them.
    *Undo:* show the picture for a row with a `repo`.
23. **A model that is not downloaded follows the spec as written**
    (S-20.10; the conductor's decision after review, the spec wins): the
    list gives its size as 0, so it shows "0.0 GB" and the badge the rule
    gives for 0 ("Fits GPU" on a computer with a card). No button yet:
    "↓ Download" comes with downloads (S-20.18, sprint 6), "Remove from
    disk" with milestone 7.1. Without a `repo` it says "File not found".
    Hiding the size and badge for such a model is on LATER.md as an idea
    for you. *Undo:* none needed.
24. **The fit badge never guesses a figure.** Sizes and memory are
    compared in bytes, "below" meaning strictly below. Before the first
    `/admin/system` answer, or when a figure the rule must compare is
    missing (the card's free or total memory, the computer's free memory),
    no badge is shown; with no card at all, only "CPU only" or "Too large".
    The memory comes from the very answers the pills show: one source
    (`core/hardware.ts`), one timer and one call every 15 s.
    *Undo:* none needed.
25. **Small wordings:** sizes in GB (10⁹ bytes) with one decimal below
    100 GB; "<n>k context" with k = 1,024 tokens, rounded (at least 1k);
    load percentages are whole, rounded down, shown only while downloading
    or loading, 100 % only once the progress says ready (a model loaded
    before keeps 1.0 until its new load starts, S-10.22), and never lower
    than the last one shown in the same phase; the count reads "1 model"
    or "<n> models" once the list has answered; "Unloaded <a>, <b> to make
    room." is a green notice. While a load runs, its button shows the
    progress and cannot be pressed, and "Unload" cancels the load
    (S-10.9; also for a load the page did not start). A load the page did
    not start reads "Loading…" with no percentage. While an unload or a
    cancel is sent, its buttons cannot be pressed (no new wording). A
    progress refusal is shown once per load, not at every ask.
    *Undo:* change the text in `screens/local/details.ts` or `list.ts`.
26. **A failed `GET /admin/model-info` follows the spec as written**
    (S-20.10; the conductor's decision after review, the spec wins): the
    tags are left out and nothing else changes, so no notice is shown.
    Showing the refusal as a notice is on LATER.md as an idea for you.
    *Undo:* none needed.
27. **The first row is selected** when none is, as the design does; a
    selection stays while its row is listed (also across a filter
    change), else the first row shown is selected. *Undo:* none needed.
28. **A load is followed until it ends, not only until its answer.**
    Workshop's panel stops waiting for an answer after 30 s (C-8.4) while
    the load goes on (entry 14). An answer that never came from the
    Gateway (no answer, or 500 and above without the Gateway's error
    envelope) is not shown as an error: the page goes on asking the
    progress until it says ready, or failed or unloaded after the load
    began (a failure's error is then shown in red). The progress is asked
    only while the Local screen is open and showing; coming back during a
    load starts it again. *Undo:* none needed.
29. **How entries 2 to 5 were built.** `core/store.ts` is a small helper
    the services' stores use (a value, its watchers, and work that runs
    only while watched); the stores are `services/library.ts`,
    `services/system.ts` (the memory for the badge) and
    `services/loads.ts`. `every()` and `watch()` now return a stop, and
    the timers of one route can ask again at once (`askAgain`), used after
    a load or unload for the list and the pills (S-20.8, S-20.11).
    `core/hardware.ts` is the one `/admin/system` source the pills and the
    badge's memory watch. `api.ts` gained a quiet call (`send`, then
    `report` or `jsonOf`) for calls whose refusal is shown once or not at
    all. `cargo
    xtask web-check` now refuses `core` importing `services` (`services`
    and `core` reaching into a screen or part was already refused). A test
    beside a page file (`name.test.ts` beside `name.ts` in `web/src`)
    imports only `node:` modules and that one file, and no file imports a
    test; so each screen's logic takes what it needs as arguments.
    `core/bridge.ts` and `core/router.ts` now use plain fields instead of
    constructor parameter properties (no change in behaviour), because
    the Node tests' type check reaches them and accepts only erasable
    syntax. The 4.4 "Local" chip above the list gave way to the design's
    All, Downloaded and Available filters. *Undo:* move the tests into
    `web/tests` and the stores into `core`.
30. **The page waits at most 10 s for the list after a load or unload**,
    then its buttons work again whatever the list does. The calls
    themselves keep no time limit of the page's own: S-20.4 says the page
    sets none (Workshop bounds its wait, C-8.4), and WHAT-TO-STEAL-CHECK.md
    item 3 left that out for the same reason; a lost reply never stops
    the next ask (entry 3's timers). *Undo:* change `REFRESH_WAIT_MS` in
    `services/loads.ts`.

## Hugging Face through the Gateway (milestone 6.1)

31. **Time limits: the spec's figures only.** *Spec:* a search and a model
    page have 30 seconds in all (S-17.13, S-17.14; a body that stalls hits
    it too, answering 502 `upstream_transport`); the version list's file
    list has 15 seconds to connect and 60 seconds for each read, with no
    limit in all (S-17.3; S-17.17 names no other), and a read that stalls
    answers 502 `model_lookup_failed`. Every call shares one HTTP client.
    *Not added:* any limit of the Gateway's own (the 30 seconds in all on
    the version list, first built, was removed after review). *Undo:* none
    needed.
32. **Safety nets against hostile answers** (not in the spec; for you to
    confirm). Each is far above any real answer, and when hit the call
    fails with the spec's own error answer, never a shortened list: a
    search or model page larger than 32 MiB, or a success that is not
    JSON, answers 502 `upstream_protocol` (the contract's code for a
    broken answer, C-11.2; the spec passes back "Hugging Face's JSON
    body"); a file-list page larger than 16 MiB, a list of more than
    100,000 entries (files and folders), a page that is not JSON, or a list
    with more than 10,000 GGUF model files (the largest real repos have a
    few hundred) answers 502 `model_lookup_failed` with the reason. Only
    8 KiB of a refusal is read, for its 2,000-character message. Every
    version within these gets its row (S-17.17); the version list puts the
    file names in lower case once, so even 10,000 files are worked through
    in seconds. *Undo:* change the numbers in `hf/upstream.rs`,
    `download/list.rs` and `hf/versions.rs`.
33. **Wordings the spec leaves open:** a refusal is "Hugging Face answered
    <status>: <up to 2,000 characters of its answer>" (just the status when
    it sent nothing); no answer is 502 `upstream_transport`, "Hugging Face
    could not be reached: <reason>" or "Hugging Face did not answer within
    30 seconds"; a status that is neither success, 4xx nor 5xx is 502
    `upstream_protocol`. Hugging Face's own 401 (for example a missing
    repo's page) keeps its status as the spec says, so the page must tell
    it from the Gateway's own 401 by its code `upstream_client_error`.
    *Undo:* change the texts in `hf/upstream.rs`.
34. **The version list reads Hugging Face's refusal the way its own client
    does** (S-17.17 says so): `RevisionNotFound` and `EntryNotFound` first,
    then `GatedRepo` (403 `model_access_denied`), then `RepoNotFound` or a
    401 not about bad credentials (404 `model_not_found`), then 403.
    **For you:** read in the spec's written order, a gated repo (Hugging
    Face answers it 401 with `GatedRepo`) would be 404 "not found"; this
    reading makes it 403, as Hugging Face's client does. You may want the
    order written into S-17.17. *Undo:* reorder `list_refused` in
    `hf/routes.rs`.

    **The owner's answer (2026-11-21):** keep as built. The order may be
    proposed to the spec side for S-17.17.
35. **Small readings for the version list:** the preferred version's
    "first member" is the first in listing order; a quant label starts
    after `-`, `_`, `.`, `/`, `\` or a space and ends before `-`, `.`, `/`
    or `\`; a helper file "sits in" the folder `mtp` or `dspark` when that
    is its own folder; for `remaining_bytes` the projector counts 0 when
    any projector of the repo is on the computer, whatever its size
    (S-17.19 as written; corrected after review); a chosen projector with
    no copy at all makes `has_update` true for a downloaded version
    (S-17.21 read as written); a download mark makes a version partly
    downloaded (marks are written from 6.2 on). The disk is waited for 10
    seconds, as the library does, then 500 `blocking_task_failed`. The
    helper-file rule (S-15.29) now applies to downloads and the library
    too, as the spec says. *Undo:* none needed.
36. **Small readings for the search:** `limit` must be written as a whole
    number from 1 to 100, digits only (no sign, no leading zero: `+5` and
    `005` are refused); a field whose value is not text once decoded is
    "outside its set" (400 `unsupported <name> value`), a field name that
    is not text is ignored, and Hugging Face gets the fields in a fixed
    order. The search, model and version routes check their query or names
    before the token header. The search and model answers pass back
    Hugging Face's own `Content-Type`, as S-17.13 and S-17.14 say; the
    Gateway adds `X-Content-Type-Options: nosniff` and S-3.13's other
    browser protections, so a browser never reads the answer as anything
    but what Hugging Face said it is. *Undo:* none needed.

## The download manager (milestone 6.2)

37. **For you to decide: a chosen download folder is refused until it is
    built.** S-18.22 to S-18.25 are on the later list (PLAN-MVP2.md
    section 5), and the page never sends `target_dir` (S-20.18). S-18.22
    says: "`target_dir` not sent, null or only spaces means the models
    folder", and step 8: "The models folder itself (the same path, letter
    case ignored on Windows) means an ordinary download into the models
    folder." Both are followed (the models folder however it is written,
    `.` and `..` worked out). A path that is not absolute gets step 3's
    own refusal, "The download folder must be an absolute path." The spec
    has no wording for a folder the Gateway cannot use yet, so any other
    folder is 400 `invalid_folder`, "Choosing a download folder is not
    available yet: leave out `target_dir` to download into the models
    folder.", and a value that is not text 400 `malformed_request`;
    nothing is created, written or fetched. Checked where S-18.22 puts it
    (after S-18.21's refusal, before a running job is joined). The other
    way would be to build S-18.22 to S-18.25 now. *Undo:* build S-18.22.
38. **Wordings the spec leaves open:** a body that is not a JSON object,
    or whose `source` is missing or not text, is 400 `malformed_request`,
    "expected {"source": "org/repo:QUANT"}: <why>"; `mmproj` other than
    true, false or null is "`mmproj` must be true, false or null". A job
    is named by its number in digits only; anything else is 404
    `download_not_found`, "no download <what was sent>". *Undo:* change the
    texts in `downloads/routes.rs`.
39. **A cancel answers once the mark is written**, waiting at most 5
    seconds (the stop sequence's figure, S-1.25); the row reads
    `cancelled` at once either way. Each job runs on a thread of its own
    (as a load's download does), so checking a large file's checksum
    never holds up the Gateway, but a cancel during that check takes
    effect when it ends. *Undo:* change `STOP_WAIT` in `downloads.rs`.
40. **The free-space check** compares the bytes still to fetch (each model
    file and the projector without a counted copy, less its `.part`
    file) with the space free on the models folder's drive, and names the
    models folder (absolute) as `<folder>`; key holders see `<path>`.
    *Undo:* none needed.
41. **Two jobs never write one file at once.** Two versions of a repo
    share its projector: the second job waits while the first writes it,
    then uses it when it has come. Not in the spec (it changes nothing
    you can see but a broken file). *Undo:* remove `Jobs::claim`.
42. **Small readings:** "the 50 newest finished" jobs are the newest by
    when they started; a load's row (`started_by` `load`) is listed from
    the moment its model is `downloading`, with 0 bytes until its file
    list is read, and its speed counts from its first bytes; the mark's
    transport, with no unfinished file, is `http`, the only way the MVP
    fetches; a job cancelled before its file list was read still writes
    its mark (S-18.29: "when a job ends cancelled"); a finished job's
    `model` is the `[[local_model]]` whose `source` is exactly the job's,
    else `org/repo:QUANT` as the record's name spells it (the quant as
    sent); repo names in S-18.21 are compared ignoring letter case.
    *Undo:* none needed.
43. **Not yet:** helper files (S-15.28, so `helpers` stays empty and
    S-18.19 is partly built), a token Hugging Face refuses tried again
    without it (S-18.14), and downloads in the progress line (S-18.35).
    A load's own download now removes the version's mark once every file
    is there (S-18.29) but still records no projector (S-18.2's projector
    comes later). *Undo:* none needed.
44. **A job's commit point (after review).** S-18.17 says a cancel adds
    no model. A job's last fetched file is placed only if no cancel came
    while it was checked; from that moment (or, with nothing to fetch,
    from its record) a cancel is too late: the job ends `done`, with no
    mark, and `DELETE` answers as for a job that has ended. A file checked
    but not placed stays as its `.part` file and is placed at the next
    download without being fetched again. *Undo:* none needed.
45. **While stopping (after review):** following S-1.24's order, new
    connections stop first and open ones get their 10 seconds; then
    running downloads are cancelled. From the start of the stop, a new
    download is refused with 503 `gateway_stopping`, "the Gateway is
    shutting down" (S-8.7's code and wording for the stop). A cancelled
    job still counts as writing its repo for S-18.21, and for the stop's
    wait, until its thread has ended. *Undo:* none needed.
46. **A job whose thread panics** (only a bug could make it) ends
    `failed`, "the download stopped unexpectedly: <why>", and lets go of
    the files it was writing. *Undo:* none needed.

## Discover (milestone 6.3)

47. **No rail entry for Discover** (the spec over the brief's wording). S-20.7's
    rail has no Discover entry: Discover is an "Add a model" screen opened by
    "＋ Add a model" on Local, with "← Back" in the title bar (your answer to
    question 4). So a screen may name the address "← Back" returns to
    (`back` in the screen registry); while it shows, that screen's rail entry
    (Local) is lit. The title bar names it "Add a model", as the design does.
    *Undo:* give the screen a `menu` entry in `screens/discover/register.ts`.
48. **Wordings the spec leaves open:** a finished download's green notice is
    "Download finished: <source>"; a failed one's red notice is "Download
    failed: <error>" (the source when there is no error); a cancel is
    "Download cancelled" (S-20.18's words). Only jobs the page saw running,
    or started itself, get a notice, so old finished jobs say nothing when
    the page opens. The list's head says "1 result" for one. Percentages are
    whole, rounded down (0 % while not known), in the version's row and the
    title bar (the average of the running rows). "<n> parts" shows only for
    two parts or more. Sizes in the table: MiB whole, GiB with one decimal.
    Updated dates are `YYYY-MM-DD`, downloads in short form (1.2M), as the
    design shows them. *Undo:* change the texts in `services/downloads.ts`
    and `screens/discover/`.
49. **Never on a guessed memory figure, with the spec's fallback (after
    review).** "Recommended" follows S-20.17's order: the largest version
    below the card's free memory, else the largest below its total; a figure
    not known is passed over, so with the free memory unknown and the total
    known it is the largest below the total; with neither (or no card) none.
    Without the card's total memory "Fits my machine" hides nothing; without
    the free disk space no version shows "No disk space". "Recommended" is
    picked among all the repo's versions (a "Too large" one can never be
    it). The fit filter's smallest version leaves out helper files as well
    as projectors and calibration files (S-15.29: a helper is never a
    model). *Undo:* none needed.
50. **Small readings for the search:** an empty box sends no `q`; only
    `https://` links are read as links (S-20.15 names those); while a search
    runs the list shows only its head; a failed search's message (or S-20.6's
    "can't read" text) replaces the results, and no answer or a 401 is shown
    as S-20.6 and S-20.3 say instead. Model pages and version lists are asked
    quietly: their failure changes only the screen ("Could not load quant
    sizes for this repo."; a pasted repo that is refused matches nothing).
    The first result is selected, as on Local; a version list is asked again
    when a download of that repo stops running, keeping the table shown
    meanwhile. *Undo:* none needed.
51. **When the downloads list is asked (after review, S-20.5, S-20.8).**
    Only while the page is showing, every second while a row runs, else
    every 5 seconds, and only while someone needs it: in a browser the
    title bar's bar (S-20.8), in either mode Discover, and, on any screen
    and in either mode, the list itself while one of its rows runs, so a
    download started on Discover is followed to its end after you leave it
    and its notice appears wherever you are. Once nothing runs and nobody
    watches, nothing is asked. Each ended job gets its notice once: a job no
    longer listed is forgotten (jobs are numbered afresh after a restart),
    so reopening Discover never brings an old notice. *Undo:* none needed.
52. **Not built in 6.3:** "↓ Download" on a not-downloaded local model
    (S-20.10, S-20.18) and publishers' pictures on the Local list (S-20.9);
    the README part (after MVP 2). *Undo:* none needed.
53. **The conformance tests read the page's files up to 4 MiB.** With
    Discover, `app.js` is about 90 KB, over the 64 KiB the test client read
    (the limit Workshop's discovery code uses, C-2.2). Browsers and
    Workshop's panel read the page's files without that limit (C-8.1), so
    the page tests now read them with `request_within` and
    `PAGE_FILE_LIMIT`; every other test keeps the 64 KiB limit. The build
    is unchanged (not minified). *Undo:* minify the build instead.
54. **After review: searches, size checks, ✕ and pictures.** A chip or
    sort click searches 0.15 s after the last click (typing keeps the
    spec's 0.3 s), and a new search stops the one before: in a browser its
    requests are cancelled; through Workshop, which has no way to cancel,
    their answers are dropped (`send` takes a stop signal). A new search,
    or turning "Fits my machine" off, stops the size checks at once (those
    asked are stopped, the rest dropped) and the new results are checked.
    ✕ cannot be pressed again until the list has been asked again. A
    result's picture is made once and kept across redraws, and a publisher
    whose picture failed is not asked again while the page is open. An
    owner or name that is only dots (`.`, `..`) is refused (S-17.14).
    *Undo:* change `CLICK_WAIT_MS` in `screens/discover/controller.ts`.

## Remove from disk (milestone 7.1)

55. **What may be removed: only versions the Gateway downloaded into its
    models folder** (`removable` true, S-19.14). A file the settings name
    by its path is refused, also inside the models folder (S-19.26), and
    files put into the models folder by hand stay on the later list
    (S-19.43, not built: deleting less). **For you:** a settings model
    named by its Hugging Face `source` (Qwen3-4B, the start-up model) is
    removable, as S-19.24 says: it stays listed, not downloaded, and its
    next load downloads it again. *Undo:* none needed.
56. **Everything is checked before anything is unloaded or deleted**
    (safer than the spec's order, same answers): nothing on disk, not
    removable, no models folder, or any file or record that sits outside
    the models folder refuses the removal with nothing deleted (S-19.24
    allows earlier files to be gone already; here none are). The folders on
    a file's path are followed where they lead (a junction or link leading
    out is refused), but a link that is the file itself is only a link
    (S-19.26): only the link is deleted, never what it leads to. Each file
    is checked again on the very file deleted: on Windows it is opened as
    itself, its own final path checked, and deleted through that same
    handle, so a folder swapped for a junction meanwhile cannot make it
    delete anything else. A link, or a file whose bytes another name (a
    hard link) keeps, frees nothing: `freed_bytes` and the preview count it
    as 0, and agree. *Undo:* none needed.
57. **For the owner to decide: downloads, loads and a removal never
    overlap.** The spec is silent; the safest reading is built, with three
    answers the spec does not have:
    - removing while a download writes any version of the repo, or another
      model of the repo loads (a load may fetch the shared projector):
      409, type `invalid_request_error`, code `download_in_progress`,
      "'<name>' was not removed: a download or load of '<org/repo>' is in
      progress; wait for it to finish (or cancel it), then try again";
    - a download asked for while its repo's files are being deleted: 409,
      type `invalid_request_error`, code `remove_in_progress`, "'<org/repo>'
      is being removed from disk; start the download again when that is
      done";
    - a model loaded again each of three times it is unloaded for a
      removal: 409, type `invalid_request_error`, code `model_busy` (the
      spec's code), "`<name>` was loaded again while it was being removed;
      try again".

    Also: while files are deleted, every new load waits. The model itself
    is unloaded, not forced (S-19.24): a load of it is cancelled (S-10.9);
    a model answering a request is refused with the spec's 409
    `model_busy`, nothing deleted. *Undo:* remove `downloads/removal.rs`
    and `llama/loads/hold.rs`, or change the codes and texts there.

    Added after the MVP 2 review (2026-11-20): the start-up profile's
    loads begin under the same lock as the load routes', so they too wait
    while files are deleted; a load that waited looks for its files only
    then (so it downloads them again); a load of a repo being removed is
    refused ("'<org/repo>' is being removed from disk; load it again when
    that is done"); and a fourth answer the spec does not have, removing a
    model still waiting for its start-up load (it would fetch the files
    again at once): 409, type `invalid_request_error`, code `model_busy`,
    "`<name>` is waiting for its start-up load; try again once it has
    loaded". *Undo:* `begin_start_up` and the waiting check in
    `llama/loads/hold.rs`.
58. **Small readings:** a body that is not a JSON object with a text
    `model` is 400 `malformed_request`, "expected {"model": "<name>"}:
    <why>" (too large: 413, as the load routes); the model may be named as
    on the load routes (name, location code, public name); `freed_bytes`
    leaves out the `.part` files (deleted too); paths in messages are shown
    without Windows' `\?\` prefix and hidden from key holders (S-3.10). A
    repo with no owner matches nothing (0); a whole-repo preview counts the
    files its own versions share; the preview waits at most 10 s for the
    disk (then 500 `blocking_task_failed`, and the page shows the size). A
    removal has no time limit: an answer before the deleting ends would not
    be true. *Undo:* none needed.

    **For the owner to decide: a `version` with spaces around it.** S-19.28
    says both "blank after trimming means the whole repo" (and answers
    "`version`: <trimmed, or null>") and that a valid version has "no
    surrounding spaces". Built: a blank one means the whole repo; any other
    must be valid as sent, so " Q4_K_M" is refused, 400 "Invalid version:
    ' Q4_K_M'" (the page never sends one). The other reading would trim it
    first and accept it. *Undo:* trim before the check in
    `library/remove/routes.rs`.

    **The owner's answer (2026-11-21):** keep as built. The reading may be
    proposed to the spec side for S-19.28.
59. **The page, as S-20.12 says:** "Remove from disk" is shown greyed, with
    the note "Stored outside the Gateway's models folder; not removed
    here.", whenever the row's `removable` is false (a model not downloaded
    included); otherwise it can be pressed once "Frees <n> GB" is known
    (the preview, else the size when it fails, S-20.13), and not while a
    load, unload or removal of that model is pending (greyed, not a press
    that does nothing). The question sits in the panel below it, with
    Remove and Cancel, and closes when another model is chosen; a refusal
    is a red notice with the Gateway's message (S-20.6). *Undo:* change
    `screens/local/details.ts`.

## Night of 2026-11-20

60. **A body marked as another type than JSON gets 415.** The spec names
    no answer for this, so it is 415, type `invalid_request_error`, code
    `unsupported_media_type`, "the request body must be JSON: send it with
    Content-Type: application/json", in the usual error shape. JSON means
    `application/json` or `application/<name>+json`, with any parameters
    such as `charset`, in any letter case; several `Content-Type` headers
    must all say JSON. A body with no `Content-Type` is read, as E-1.6
    asks. It applies only to the six routes that read a JSON body; routes
    with no body (`/shutdown`, `DELETE /admin/downloads/{id}`, the reads)
    never look at the type. The type is checked after the key, so a caller
    without one still gets 401 first. Routes the spec gives another type
    (speech-to-text's file upload, C-15.4; ModelScope's `paths-info` form)
    will not use this check when they are built. *Why:* the owner asked
    for it (milestone 8.1); the check list had put it on the later list
    because the spec never refuses a body for its type. *How easy to
    change:* one function, `json_type` in `http/body.rs`.

61. **One way to read a body: 64 MiB, and 60 seconds between pieces.**
    The six body routes now share `read_json` (`http/body.rs`). A body
    that stops arriving for 60 seconds is 408, code `request_timeout`, "the
    request body stopped arriving for 60 seconds". A body that breaks off
    is 400 `malformed_request`, "the request body could not be read:
    <why>" (before, three of the routes called that 413 too large). The
    size limit and its 413 are unchanged. *Why:* the owner's recommendation
    (a limit between body reads), and one reader instead of four copies.
    *How easy to change:* the constant `BODY_READ_LIMIT`.

62. **2 minutes to send a request's headers.** A client that opens a
    connection and does not finish its request's headers within 120
    seconds is cut off, with no answer. There is still no limit on a whole
    request or its answer (the progress stream never ends, C-7.4; a first
    word may take 20 minutes, S-8.5). The same limit also closes a
    kept-alive connection left idle 120 seconds between requests; clients
    then open a new one. axum's ready-made server cannot set this limit, so
    the Gateway now serves its connections with hyper's HTTP/1 server
    directly (`startup/connections.rs`: the peer's address on every
    request, upgrades on as `axum::serve` had them, for Workshop's live
    transcription WebSocket, C-9.1, and the same clean stop: no new
    connection, open ones finish). `hyper` and `hyper-util` (MIT) were
    already in the build through axum and are now named directly. *Why:*
    the owner's recommendation; 120 seconds rather than 30 (the review's
    finding, the conductor's decision) because Workshop's client keeps an
    idle connection for 90 seconds, and a request sent on one just as the
    Gateway closed it could fail, so the Gateway never closes an idle
    connection before Workshop's client drops it; 120 seconds still bounds
    a slow request head. *How easy to change:* the constant `HEAD_LIMIT`
    (and the same constant in two outside tests); going back to
    `axum::serve` is one line in `startup.rs`.

63. **The llama.cpp install record is saved safely too.** It was written
    in one plain step (inside the staging folder, which is renamed into
    place only afterwards, so the risk was small). It now goes through the
    same "new file, sync, rename" helper as the download record and mark,
    which moved beside `gateway.json`'s writer (`discovery::save`). Not
    changed: the logs (appended), the model servers' output files, the
    first-run settings file (written whole, then linked into place only if
    no file is there), and the list of opened addresses that test builds
    keep for the tests. *Why:* the owner's rule for records and state
    files. *How easy to change:* one line in `llama/record.rs`.

64. **Small details of the chat time limits (S-8.5, S-8.6) the spec leaves
    open.** (a) In a streamed reply the first word is the first *whole*
    event that is not prompt progress; part of an event still arriving
    does not count yet, since the Gateway cannot tell progress from words
    until the event is whole. Any other whole event counts, a comment from
    the model server included ("body bytes other than progress events").
    (b) Before the first word both limits run at once once any bytes have
    come (progress events are body bytes too), and whichever runs out
    first ends the reply with its own message. (c) A limit running out
    after the model server already sent `data: [DONE]` adds no error event
    (as a broken connection after `[DONE]` adds none, S-8.7). (d) A
    negative `first_token_seconds` is the problem
    `timeouts.first_token_seconds: expected a whole number, 0 or more`
    (S-2.4 names only the form `<section>.<key>: <what was expected>`).
    (e) A plain reply cut off by a limit closes the connection mid-body
    with nothing added, as S-8.5 says; the limits are measured where the
    Gateway takes the model server's pieces, so a caller that reads slowly
    never makes a reply look stalled. Nothing is written to the log (the
    spec asks for nothing). *Why:* the spec's words, read literally; the
    rest is the simplest choice. *How easy to change:* each is a line or two in
    `chat/limits.rs` (a, b), `settings/timeouts.rs` (d) or `chat/stream.rs`
    (c, e).
    **For the owner (from the review):** (b) follows S-8.6's words ("Once
    any body bytes of a relayed reply have arrived"), but once prompt
    progress (S-8.3) is built, a long prompt on slow hardware whose
    progress events come more than 120 s apart would be cut by the stall
    limit although the 20-minute first-word limit is meant for that wait.
    (a) A model server's own comment line counts as the first word;
    harmless with llama-server, but online providers send "processing"
    comments. Both are spec questions; the code follows the spec as written.
    **The owner's answer (2026-11-21):** (a) "a model server's comment
    line doesn't count as its first word": an event of comment lines only
    (each starting with `:`) no longer ends the first-word wait, like a
    progress event; after the first word, comment bytes still count as
    activity for the stall limit. (b) "make sure a long prompt on this
    laptop never gets cut off. Reading the prompt counts under the
    20-minute limit, not the 2-minute one": the stall limit now runs only
    after the first word; before it, only the first-word limit runs,
    whatever bytes come (progress events, comments, part of an event). A
    plain reply's first bytes are its first word, as before. This departs
    from S-8.6's literal words ("once any body bytes ... have arrived") by
    the owner's decision. With the first-word limit off (0), nothing runs
    before the first word. `chat/limits.rs`; the fake llama-server can now
    send events before its first chunk (`lead_in`) for the outside tests.

65. **Model cards: what the Gateway's `.../readme` route does where the
    spec is silent (S-17.14).** (a) "A repo without a card" is Hugging
    Face's 404 marked `X-Error-Code: EntryNotFound` (the repo is there,
    the file is not): the Gateway answers 404 with an empty body. Any
    other refusal, a missing repo (Hugging Face's 401 `RepoNotFound`) or
    revision included, is answered as the search's (S-17.13, C-11.2), so a
    typing mistake is not mistaken for "no card"; the page leaves the
    card out either way. (b) Any 2xx from Hugging Face is answered 200.
    (c) The cut at 1 MiB is exact, in bytes, even inside a character.
    (d) The answer carries the same browser protections as the other
    Hugging Face answers (`nosniff`, the page's policy, `no-store`), so a
    card opened directly in a browser never runs. (e) In the fake Hugging
    Face, cards are public (a gated repo's card answers without a token).
    *Why:* the spec's words, read literally; the rest is the simplest
    choice. *How easy to change:* a line each in `hf/readme.rs`.

66. **The page's cleaning allow-list and its Node test document (S-3.14,
    R-75, S-20.16).** The spec names the kinds of content, not the tags.
    Kept tags: what Markdown makes (headings, paragraphs, lists, block
    quotes, tables, code, emphasis, strike-through, links, pictures, rules,
    line breaks) plus plain layout cards often use (`div`, `span`, `b`,
    `i`, `s`, `sub`, `sup`, `kbd`, `details`, `summary`, `caption`,
    `tfoot`). Kept attributes: `href`, `src`, `alt`, `title`, `width`,
    `height`, `align`, `colspan`, `rowspan`, `start`. Everything else goes,
    `class` and `id` too (a card could otherwise borrow the page's own
    look, such as a download button, or shadow its names); task-list
    check boxes go with the other form controls. The cleaning tests run in
    Node with **jsdom 26.1.0** (MIT), a test-only document: the newest
    jsdom (31) needs `lru-cache` 11, licensed BlueOak-1.0.0, which is not
    on the allowed list, while 26.1.0's 39 packages are all MIT, ISC,
    BSD-2/3-Clause, Apache-2.0 or MIT-0. happy-dom and linkedom (both
    allowed) were tried and refused: DOMPurify cleaned nothing in them. So
    that a test may import jsdom, `cargo xtask web-check` now lets Node
    tests (`*.test.ts`), and only them, import `jsdom` by that name; the
    page and the browser tests may not. jsdom's own type package fails the
    strict check, so `web/tests/jsdom.d.ts` declares the one class used.
    *Why:* the owner's rule for tested cleaning without Chrome; the
    smallest list that shows real cards. *How easy to change:* the lists
    `TAGS` and `ATTRIBUTES` in `web/src/core/card.ts`; the exception is
    `TEST_DOM` in `crates/xtask/src/web_specs.rs`.

67. **Links and pictures in a card (S-3.14, S-20.16, S-20.29).** Links
    keep their address for `http:`, `https:`, `mailto:` and relative
    addresses (this page's own paths and anchors), read as the browser
    reads them, so `java\tscript:` and the like are caught; every link,
    anchors too, opens in a new tab with `rel="noopener noreferrer"` (in
    Workshop's panel the frame opens none, as the spec says). Pictures keep
    their address only for absolute `https:` (the only outside pictures
    the page's policy loads; `data:`, `http:` and relative ones lose it and
    show their alt text) and get `referrerpolicy="no-referrer"`. Where
    DOMPurify cannot run, or Markdown or cleaning fails, the card is left
    out, never shown uncleaned. *Why:* S-3.14's list read literally; no
    referrer so card sites do not learn the page's address (in the panel,
    Workshop's). *How easy to change:* `linkAllowed`, `pictureAllowed` and
    `finish` in `web/src/core/card.ts`. (Changed by the owner's answer under
    69 b: relative and same-origin links now show as plain text.)

68. **How the card shows on the page (S-20.16).** The "README" heading and
    card come after the versions table. Nothing shows while the card is
    asked; a 404, a failure or a card that cannot be cleaned leaves the
    whole part out, quietly, as a failed `GET /admin/model-info` does (a
    401 or no answer is still shown as everywhere else, S-20.3, S-20.6).
    Each card is asked once while Discover is open. Front matter is a
    first line `---` through the next line `---` (one not closed is kept).
    "Scroll sideways for more" sits above each outermost table or code
    block, shown only while it is wider than the panel (measured again
    when its size changes). The libraries' licenses: see 69. *Why:* the
    simplest reading; loading notes and failure notes are on LATER.md as
    ideas. *How easy to change:* `web/src/screens/discover/draw-card.ts`
    and `controller.ts`.

69. **After review: the libraries' licenses, links to the page's own
    paths, and jsdom (S-3.14, S-20.16, C-8.1).**
    (a) **The licenses stay inside `app.js`; the Gateway serves no new
    file.** C-8.1 names the page's files (`app.js`, `app.css`, the two
    icons), so no `licenses.txt` is served beside them. Instead the build
    ends `app.js` with one comment holding, for each library bundled into
    it (package.json's `dependencies`, sorted), its name, version, license
    and full license text; a `*/` inside the text is written `* /` so the
    comment cannot end early, and line endings are made the same so the
    build always gives the same file. *Why:* C-8.1's list of files; the
    notices must still ship with the code. *How easy to change:* easy,
    `licenses()` and `licenseComment()` in `web/build.ts`.
    (b) **For the owner to decide: S-3.14 says two things that pull
    apart.** It keeps links that lead to "this page's own paths", yet
    nothing in a card may "send a request carrying the page's sign-in". A
    relative link in a card, such as `/admin/library`, is kept by the
    first rule; clicked in a browser, it opens as a request from the
    page's own address, which the sign-in cookie unlocks (every such route
    only reads and changes nothing; in Workshop's panel the link points at
    Workshop's own address instead). The code keeps such links, as
    S-3.14's first rule says. If you prefer, relative links could lose
    their address like other refused links (a line in `linkAllowed`,
    `web/src/core/card.ts`). Your call.
    **The owner's answer (2026-11-21):** "Until then, show those links as
    plain text." A link in a card that points at the Gateway's own pages
    now loses its address like other refused links (its text stays, no
    link): every relative address (a path, `?query`, `#anchor`, or empty)
    and every absolute address on the page's own origin (scheme, host and
    port), read against the page's address, or on a loopback address
    (`localhost`, `*.localhost`, 127.x.x.x, `[::1]`; after review: the
    Gateway may be reached under another spelling, and in Workshop's
    panel the page's origin is Workshop's). A protocol-relative
    `//other.host/...` is an outside link and stays one. This holds until
    the spec side settles S-3.14; entry 67's "relative addresses" no longer
    keep their address. `linkAllowed` in `web/src/core/card.ts`.
    (c) **For the owner to see: the web check now allows jsdom in Node
    tests only.** `cargo xtask web-check` lets Node test files
    (`*.test.ts`), and only them, import `jsdom` (26.1.0, MIT, a test-only
    document; its whole tree is on the allowed license list). The page and
    the browser tests still may not, and nothing from it ships (66).

## Morning of 2026-11-21

70. **The model-card browser test allows Chrome's own policy reports for
    handlers parsed in an inert document.** Browser run 6 failed
    `tests/card.spec.ts` because Chrome printed three "Executing inline
    event handler violates ... Content Security Policy" messages while a
    hostile card was cleaned. A helper found that the page never puts a
    card's raw HTML into a live document (only DOMPurify's own DOMParser
    document, which can run nothing; a new Node test,
    `s3_14_r75_card_html_is_parsed_only_in_an_inert_document_and_runs_nothing`,
    checks this). Run 7 then proved it in Chrome: parsing three handler
    attributes with DOMParser alone gives exactly three such reports and
    runs nothing (`harness_chrome_reports_the_policy_for_handlers_parsed_in_an_inert_document`).
    So the card test now allows at most three inline-handler reports (the
    card's three handler attributes) and still fails on any other refusal
    (an inline script, a load) or if anything in the card runs. *Why:* the
    old check asked Chrome for something it does not do; nothing unsafe
    happened, and the page's policy blocked even the attempt. *How easy to
    change:* one check in `web/tests/card.spec.ts`; the other way, removing
    `on...` attributes before parsing, would mean hand-written HTML
    scanning, so it was not chosen.

## Day of 2026-11-21

Feature 38a, docs from the code (PLAN-38A.md). Each is the simplest choice
within the spec; each is easy to change.

71. **Refusals are one `default` answer per operation.** Each operation in
    `/openapi.json` lists its answers when it works (status, body,
    example) and one `default` answer, the error envelope (C-11.1), for
    every refusal and failure, rather than each error status one by one.
    *How easy to change:* add answers to a route's `doc`.
72. **Tags are section titles.** An operation's tag is its SPEC.md
    section's title; `GET /admin/status`, `GET /admin/progress` and
    `GET /admin/profiles`, which are the contract's own, use
    COMPATIBILITY.md section 7's ("Profiles, status and progress"), and
    `GET /openapi.json` uses ENHANCEMENTS.md section 2's. *How easy:* one
    `match` in `http/registry/operation.rs`.
73. **Passed-through bodies are described as any JSON object.** The chat
    completion request and reply (OpenAI's shapes), Hugging Face's model
    page and search list, and the document itself are "any object" (the
    page's types: `Record<string, unknown>`), as PLAN-38A.md's risks said.
74. **Marks.** `x-applies` is `none` for every call that changes nothing
    on the Gateway, chat completions and `GET /auth` included (the cookie
    is the browser's; the Gateway keeps nothing); `at_once` for
    `start_download`, `load_model`, and the destructive ones;
    `x-destructive` is true for `shut_down_gateway`, `cancel_download`,
    `remove_model_files` and `unload_model`. No route has `staged` or
    `x-restart` true yet. *How easy:* one field per route.
75. **Sign-in in the document.** Open routes and `GET /auth` (its key is
    in the query, marked `writeOnly`) list no sign-in; key-or-cookie
    routes list the bearer key, `x-api-key` and the cookie; the page's
    files list "none" first (loopback trust, S-3.2), then the three.
    Path pieces (`{id}`, `{owner}`) are text with no example; `{*rest}` is
    written `{rest}`.
76. **The served document is written with two-space indents, and the
    committed copy is its exact bytes.** The conformance test compares
    them byte for byte (Windows line endings put back), so key order counts
    too. Two answers with one status (chat: whole JSON or a stream) become
    one answer with two media types.
77. **The page's generated types.** `web/src/types/api.ts` has one type
    per named shape (with its description, no per-field comments, so the
    file stays under 500 lines), fields in the Rust order of the required
    ones and then the rest by name, and an alias per operation
    (`<Name>Answer`: its first 2xx JSON answer; `<Name>Body`).
    `routes.ts` has the documented paths per method. The page's calls
    take `PathOf<method>` (a documented path, with or without a query),
    and `field<T>(value, key)` needs `T`.
78. **What counts as a sentence (E-2.2's three to five):** text ending in
    `.`, `?` or `!` before a space or the end; `cargo test -p xtask`
    counts them in the committed copy.
79. **`cargo xtask docs` runs the conformance helper with `cargo run`.**
    The helper (`openapi-snapshot`) starts the test build in a temporary
    home like the tests do, so `xtask` never depends on the Gateway.
80. **Request headers in the document.** An operation also lists the
    request headers it reads beyond sign-in; the Hugging Face token header
    (`X-Runvil-HF-Token`, S-3.8) is listed for `start_download` and every
    Hugging Face route, marked `writeOnly`, and a test checks exactly
    those routes list it. *Known limit:* the example for
    `GET /openapi.json` names version `0.4.0-dev` by hand, so it goes stale
    at the next version (it is only an example; the real `info.version`
    is checked).

Feature 4, part 1: the contract's file places (C-12.1, C-12.4, S-2.16).
Each is the simplest choice within the spec; each is easy to change.

81. **`--config` naming a missing file stops the start.** The file named
    with `--config` is used even when it is missing: the start stops with
    `cannot read config file <path>` in the log, and no first-run file is
    written there. `RUNVIL_GATEWAY_CONFIG` naming no file is passed over
    (C-12.1 says "if it names an existing file"); an empty value counts as
    not set. Only `<home>/.runvil/gateway.toml` is ever written as a
    first-run file. *How easy:* one branch in `startup/config_file.rs`.
82. **The first-run profile selection is written, not yet read.** With the
    first-run `gateway.toml`, `gateway.state.toml` is written beside it as
    `active_profile = "default"` (C-12.1), never replacing one that is
    there; a failure to write it is only logged. The Gateway still always
    serves `default` until feature 5 reads the file (C-12.2).
83. **`trust_loopback = true` in the first-run file.** C-12.1 asks for it;
    the setting is not read yet (its effect is feature 7's, C-10.2).
84. **A relative `[local]` folder is read from the settings file's
    folder** (changed after review, 2026-11-21: refusing it broke S-2.32's
    "a file written for the existing Gateway always loads", and the spec
    does not ask for it). `[local] cache_dir` and `model_storage_dir` may
    be relative: they are joined to the settings file's folder and their
    `.` and `..` worked out from the text, never the folder Workshop starts
    the Gateway from. `[hf] cache_dir` must still be absolute, as S-2.17
    says: `hf.cache_dir (<path>) must be an absolute path`, a problem of
    S-2.4. A leading `~` is the home folder; blank counts as left out. Test
    builds' safeguard (86) judges where a relative folder leads like any
    other. *How easy:* `settings/folders.rs`.
85. **Model server logs, runtime and the test URL record.** Model server
    logs go beside `gateway.log` in `<home>/.runvil/logs` (S-1.12), saved
    conversations to `<home>/.runvil/runtime/llama-slots` (S-2.16), and test
    builds record the URLs they would open in
    `<home>/.runvil/test-opened-urls.txt`. llama.cpp's three working
    folders sit beside its install (`<cache_dir>/llama.cpp.download` and
    so on).
86. **The test safeguard in three steps.** Test builds judge the settings
    files `--config` and `RUNVIL_GATEWAY_CONFIG` name from their text
    before any file is looked at; then the settings file chosen; then,
    once it is read, the folders it places (llama.cpp, models, Hugging Face
    cache). A refusal at the last step goes to the log (`test safeguard:
    ...`) and the process exits 1 before anything is made there. Looking
    for `gateway.toml` beside the program and in the working folder only
    asks whether those files exist.
87. **`<home>/.runvil/gateway-v2` is no longer used.** Nothing is read from
    it or moved out of it; an owner who tried the earlier builds may delete
    it by hand.

Feature 4, parts 2 and 3: every settings section read and checked, `${VAR}`
and `.env`, old-format files (S-2.3 to S-2.5, S-2.21 to S-2.32, C-12.3).
Each is the simplest choice within the spec; each is easy to change,
except 97, which is the owner's.

88. **How `.env` is read.** One `NAME=value` per line (`export ` before it
    allowed); the name is letters, digits and `_`, not starting with a
    digit; spaces around name and value are removed, and one pair of
    matching `"` or `'` around the value; no escapes. Blank lines and `#`
    lines are skipped, and a byte-order mark at the start of the file
    (added after review). Any other line (or a value holding NUL) is a
    problem `.env (<path>) line <n>: expected NAME=value`, reported with
    the settings file's own problems. A `.env` that is missing holds
    nothing. A `#` after a value is part of the value (`KEY=value # note`
    gives `value # note`): S-2.3 does not say, so it is left as is (review,
    2026-11-21). Open for the owner: REQUIREMENTS.md R-7 names `dotenvy`
    (the existing Gateway's library) for `.env`, and this reader is the
    Gateway's own; `dotenvy` would drop such a note and also expand
    `${NAME}` inside `.env` values. *How easy:* `settings/dot_env.rs`.
    **Replaced by 139 (the owner's answer, 2026-11-21: dotenvy).**
89. **Messages the spec does not give.** `unknown setting <section>.<key>`,
    `unknown section [<name>]`, `config-version is missing (it must be 0)`,
    `config-version must be 0`, `<entry>: <key> is missing` for an entry's
    required key (`name`, `source`, `role`...), and the kind messages of
    S-2.4's form `<section>.<key>: <what was expected>` (`text`, `true or
    false`, `a whole number, 0 or more`, `a list of text`...). An entry is
    named `local_model "<name>"` (or `local_model #<n>` with no name).
    `${...}` problems are `the variable <NAME> is not set (in <key>)` and
    `a ${ is not closed with } (in <key>)`; a secret's kind problem is
    `<key> must be text`: both are written without `<key>: ` because the
    log hides the word after `api_key:` (S-3.15). `server.api_key is
    missing` is said only when the file has no key at all.
90. **Order and repeats.** Problems come section by section and key by
    key in the order of their names (the TOML reader keeps no file
    order), then the rules across entries; a problem two checks both find
    is said once. *How easy:* keep file order by turning on the reader's
    `preserve_order` feature.
91. **Profile messages** (S-2.5 gives none): `a [[profile]] has an empty
    name`; `profile "<p>": the name has spaces around it`; `... cannot be
    . or ..`; `... cannot hold / or \`; `profile name "<p>" is used more
    than once`; `profile "<p>" names "<m>" more than once`; `profile "<p>"
    names the online model "<m>"; profiles name only [[local_model]] and
    [[stt_model]] entries`; `profile "<p>" names "<m>", which is not a
    [[local_model]] or [[stt_model]] entry`.
92. **How deep the checks go now.** Every key gets its kind and every
    range and value list the spec gives, with the spec's messages, plus
    the rules across entries (names used twice, profiles, speech models in
    profiles, aliases, connection ids and the connections online models
    name, `max_output` above `context`, the projector `"auto"`, helper
    decoding on embedding models, the web search counts). Left for the
    sections that use them (not-yet-built.txt): `extra_args`,
    `chat_template`, `chat_template_file`, S-16.24's address checks, the
    effort and voice rules of S-16.2, S-19's scan-folder checks, S-2.19
    and S-2.20. `scan_dirs` items are checked for shape only; a website
    origin is `http://` or `https://`, a host (letters, digits, `-`, `.`, or
    an address in brackets), an optional port 1 to 65535, nothing more.
    `org/repo:QUANT` for the projector rule means one `/` before a `:` and
    a quant after it.
93. **Keys with no effect** (S-2.5, S-2.32) each give one log line at info
    level when set, `<section or entry>.<key> is accepted but has no effect
    in this Gateway`, one per entry for `[[dominion]]` and the rest.
94. **`.env` is loaded by `main`**, after the settings file is chosen and
    before the log, the runtime or any thread starts, with `set_var` (the
    one place it is called, marked `#[expect(unsafe_code)]`). The places
    are then worked out again from the environment (so `HF_HOME` in
    `.env` counts) and test builds check them again; a `.env` that cannot
    be read or a bad line is reported when the settings are read.
95. **`max_request_mb`** reaches the routes as a value put on each request
    before its route answers; the six routes that read a JSON body use it.
    Its proof is two unit tests: an outside test sending more than the
    limit would see the Gateway close a connection whose body it did not
    read, which Windows may turn into a reset before the 413 is read.
96. **A model or profile named twice stops the start** (S-2.4, S-2.5; the
    LATER.md item). The start-up code that loaded such a model once with a
    warning stays as a guard; it is no longer reached.
97. **The owner's answer, 2026-11-21: option 1.** A llama.cpp install
    record (`runvil-llama.json`) whose `backend` is none of `cpu`, `cuda`,
    `rocm`, `vulkan`, `metal` (such as the old Gateway's `cuda-blackwell`)
    does not count as the Gateway's own install: the folder is treated
    like one holding other files (S-13.20, S-13.41): nothing is installed
    automatically, nothing in it is changed, local loads fail with S-13.1's
    reason. The spec-side note is in SPEC-QUESTIONS.md (the conductor's).
98. **Speech models in the start-up profile are passed over quietly**
    (review, 2026-11-21). The first-run file the existing Gateway wrote
    has profile `default` naming its speech models (S-23.3); loading them
    (S-23.5) is not built, so they are left out of the start-up loads
    with no log line, instead of an error-level "the profile names no
    [[local_model]] of that name" at every start. *How easy:* the
    `start_up_models` filter in `settings.rs`.

Feature 5, profiles and switching them (C-7.1 to C-7.3, C-12.2, C-3.8,
S-1.2, S-10.26). Each is the simplest choice within the spec; each is easy
to change.

99. **`--profile` is built here**, though ROADMAP-MENU.md lists it under
    feature 6: C-12.2 and S-1.2 name it first in the order and give its
    error. It is used as typed (`--profile ""` names no profile, so the
    start stops); an empty `RUNVIL_PROFILE` counts as not set, as an empty
    `RUNVIL_GATEWAY_CONFIG` does (81). *How easy:* `settings/profiles.rs`.
100. **A saved selection that cannot be used** (not TOML, no
    `active_profile`, a value that is not text, a file that cannot be read,
    an empty file) is treated as C-12.2 treats one naming a removed
    profile: one warning naming the file and why, then no profile; the
    file is left as it is. Other keys in it are ignored.
101. **What a switch refuses.** 400 `switch_failed`: a body that is not a
    JSON object, `name` missing or neither text nor null (`expected
    {"name": "<profile>"} or {"name": null}: <detail>`), or a name that
    breaks S-2.5's name rules (empty, spaces around it, `.` or `..`, `/`
    or `\`; `invalid profile name "<name>": <why>`). 404
    `profile_not_found`: `profile "<name>" is not defined; defined
    profiles: <a, b, or none>` (S-1.2's form without "from"). The body's
    415, 413 and 408 are as for every route. In these messages and the
    start's, the name asked for is written as a TOML string and every
    control character in a name as `\uXXXX`, so a message stays one line
    (C-11.1; review, 2026-11-21).
102. **"Defined" means in the settings the Gateway started with.** A
    profile added to `gateway.toml` by hand after the start is refused
    until a restart; the staged edit and apply (S-2.8, S-2.9) are not
    built. This is also what keeps the old bug runvil-gateway#30 away.
103. **A failed save** answers 500 `config_write_error` (C-11.2's code for
    a settings write that failed) with `the profile selection could not be
    saved; the Gateway's log says why`; the log line has the path and the
    reason. The save writes `<file>.<pid>.rv-tmp` beside it, then renames
    it over the old file (S-2.33); switches are saved one at a time.
    Windows' rename replaces the old file, so S-2.33's backup step (for a
    rename that cannot replace one) is not built. The task doing the save
    failing by itself answers 500 `blocking_task_failed` (review,
    2026-11-21).
104. **Log lines.** At start: `profile "<name>" (from --profile)`, `(from
    RUNVIL_PROFILE)` or `(from <state file>)`, or `no profile: no model
    loads at start`; after a switch: `saved the profile selection
    "<name>"` or `... : no profile`.
105. **`switch_profile`'s marks** in the API description: `x-applies`
    `at_once` (the selection is saved at once) and `x-restart` true (E-2.2
    names a profile switch); the first route with `x-restart`.
106. **The test harness selects `default`.** When the harness writes its
    own settings file it also writes `gateway.state.toml` selecting
    `default`, as a first run does; tests that write their own settings
    with a profile call `select_profile`. Without it those homes would now
    start with no profile.
107. **Closing the console window stops cleanly** (feature 6, part 1; the
    LATER.md item): on Windows the Gateway listens for its console window
    closing as well as Ctrl+C, and runs the same stop sequence (S-1.24).
    Windows ends the process a few seconds after the window closes, so a
    slow stop may be cut short there (model servers still end with the
    Gateway, S-1.22). Ctrl+Break, signing out and shutting Windows down
    are not listened for (the spec names only Ctrl+C). The log says which
    one asked: `Ctrl+C asked the Gateway to stop` or `the console window
    was closed`.
108. **`diagnostics` judges "running" by a live `gateway.json`** (its
    `pid` is not the report's own, and `/health` answers 200), as a second
    launch finally does (C-3.5). It never takes the instance lock, so it
    cannot make a Gateway starting at the same moment wait.
109. **The `diagnostics` report's form:** pretty-printed JSON (two-space
    indent) and a newline, paths written as Windows writes them; `exists`
    is `false` for a file that cannot be looked at. With no home folder,
    `state_dir`, the logs and `connection_file` are `null` (still five
    `retained` entries, each `{"path": null, "exists": false}`), `running`
    is `false`, and `config` is the file `--config`, the variable, or a
    `gateway.toml` beside the program or in the working folder names, else
    `null`. `--config` may come before or after `diagnostics`; the other
    options may come only before it, and are then ignored.
110. **No home folder in test builds:** the safeguard (R-41) then checks
    only the settings files named with `--config` or
    `RUNVIL_GATEWAY_CONFIG` (no other place can be worked out), so
    `--help`, `--version` and `diagnostics` answer as in a release build
    (runvil-gateway#2). Serving stops at once, before touching anything,
    with `runvil-gateway: the home folder is unknown: the USERPROFILE
    environment variable is not set` on standard error and exit status 1,
    as before.
111. **On a console close, `gateway.json` is still removed last.** S-1.24
    fixes the stop's order (open connections get up to 10 seconds,
    downloads are cancelled, model servers stop, then the discovery file is
    removed) and says every way to stop runs the same sequence; C-3.7 lists
    the same order. Windows ends the process about 5 seconds after its
    console window closes, so during a chat or download the file may be
    left behind. Workshop's stale rule (C-1.4) and the next Gateway's
    second-launch check (C-3.5) treat it as stale and delete it.
    PLAN-MVP2.md 9.4 says so.
112. **No `help` subcommand.** C-3.6 has `--help` but no `help`
    subcommand, so the one the command-line library adds by itself is
    switched off: `runvil-gateway help` is an unknown argument (usage
    error, status 2) and `--help` does not list it.
113. **Which launches show the tray** (feature 6, part 2; C-3.9): a launch
    with no arguments (Workshop's, C-3.2), `--browser` and `--login` show
    it; `--no-tray` and `--print-url` do not, since C-3.6 says both "serve
    headless". The log says which: `the tray icon is shown`, or
    `no tray icon (--no-tray)` / `(--print-url serves headless)`. Test
    builds never show an icon (like the browser, R-41): they log `the tray
    icon is left out in test builds (R-41)`, which the outside tests read.
    *Undo:* none needed.
114. **The status line.** `Starting` while the start-up work runs (S-1.1
    steps 6 to 8: the clean-up, finding or installing llama.cpp, then the
    profile's models) and nothing is busy; `Running - <text>` whenever the
    progress summary is busy (C-7.4), during the start-up too, so an
    automatic llama.cpp install shows its progress; `Running - ready`
    otherwise. It is refreshed every tenth of a second, though not while
    the menu is open (Windows holds the thread then). *Undo:* none needed.
115. **Launch at Login is shown disabled and unticked** until part 3 builds
    it (C-3.10), rather than clickable doing nothing. *Undo:* part 3.
116. **`Error - serving stopped`** is shown when serving stops by itself
    (the server's task failing, which only a bug could cause). The
    owner's answer, 2026-11-21: B: the Gateway then stays in the tray
    with that line until the owner chooses Quit (no time limit), instead
    of exiting 3 seconds later. With the line shown it first does the
    stop sequence's work at once (S-1.24): no new downloads or
    connections, running downloads cancelled with their marks written
    (S-1.25), every model server stopped, which also ends the start-up
    loads; so nothing keeps memory or keeps downloading meanwhile. What
    the sequence does at its end waits for Quit, as in every stop: event
    streams end and the icon goes, `gateway.json` is removed last, and
    the instance lock is let go as the process exits. So while the error
    shows, Workshop finds a `gateway.json` whose Gateway does not answer,
    and a new launch (Workshop's relaunch, C-3.8) waits for the lock and
    gives up as it does for any Gateway holding it (C-3.5). Quit, Ctrl+C
    or the console closing end the wait; so does the icon's thread
    ending (an icon that could not be shown can send no Quit, and a
    Gateway started by Workshop or at login has no console), logged as a
    warning. The Gateway then exits with status 1 (S-1.1), the log saying
    why. Without a tray (`--no-tray`, `--print-url`, and every test
    build, which never shows one, decision 113) nothing waits and nothing
    more is done: `gateway.json` is removed and the Gateway exits at once
    with status 1, as before. *Undo:* none needed.
117. **The Workshop item** looks for `runvil-workshop.exe` beside
    `runvil-gateway.exe` once, when the icon appears; a Workshop put there
    later needs the Gateway restarted to be offered. It is started with no
    arguments, the way Workshop starts the Gateway (C-3.2): no console, a
    new process group, standard input and output sent to null, and outside
    the Gateway's job object, so it stays open after the Gateway stops.
    *Undo:* none needed.
118. **The browser is opened through Windows Explorer** (`explorer.exe
    <Settings URL>`), started the same detached way, for every way the
    page is opened (the tray's Settings, `--browser`, a second launch), in
    place of `ShellExecuteW`. Explorer hands the address to the desktop's
    own Explorer, which starts the browser, so the browser is never the
    Gateway's child and stays open after it (the LATER.md item). The URL
    is on Explorer's command line for a moment, as it was already on the
    browser's. The Gateway's job object now allows breaking away, only for
    programs started asking to (model servers never ask, so they still end
    with the Gateway, S-1.22). Where a job the Gateway was itself started
    in forbids it, the program is started inside it with a warning.
    *Undo:* none needed.
119. **(Replaced by decision 348, 2026-11-22.)** Every stop removes the icon at once (Quit, Ctrl+C, closing the
    console, `POST /shutdown`); the stop sequence then runs as S-1.24, as
    the sketch says ("the icon goes away"). The icon is the Runvil icon
    scaled to 32 pixels, with the tooltip `Runvil Gateway`; a `&` in the
    progress text is shown as written. *Undo:* none needed.
120. **What profile `default` names when the installer declined speech**
    (feature 6, part 3; C-3.11, S-23.3). The owner's answer, 2026-11-21:
    A: `default` keeps the first-run local model `Qwen/Qwen3-4B-GGUF:Q4_K_M`
    (PLAN.md, the owner's decision 2) and drops only the speech models, so
    it loads at start as usual. S-23.3's literal reading ("profile
    `default` names nothing", `models = []`) stays one constant away:
    `DECLINED_SPEECH_KEEPS_LOCAL_MODEL` in `settings/first_run.rs`, now
    `true`. With speech included, `default` names the local model, then
    `whisper-base-en` and `whisper-small-en`. *Undo:* flip the constant.
121. **Test builds never touch the real registry** (R-41, like the
    browser): any build with debug assertions uses an empty in-memory
    stand-in and logs `the Windows registry is left alone in test builds
    (R-41): a stand-in is used`. So in tests the installer's choice is
    always "absent" (speech included), and the tray (not shown in test
    builds anyway) never writes a login entry. The real registry is used
    only by a release build. Other systems than Windows use the same empty
    stand-in, so speech is included there (C-3.11). *Undo:* none needed.
122. **Only DWORD 0 declines speech.** `InstallSTT` absent, any other
    number, a text value (even `"0"`), another kind, or a registry that
    cannot be read (logged as a warning) all include speech, as C-3.11
    says absent does. A decline is logged: `the installer declined speech
    (InstallSTT = 0): the first-run file has no speech models`.
    *Undo:* none needed.
123. **The tick is whether the `RunvilGateway` value is there**, whatever
    it says (C-3.10: "reads its state from the operating system only"):
    an entry written by an older Gateway or by hand counts as ticked;
    unticking removes it by name, as the uninstaller does; ticking writes
    `"<this runvil-gateway.exe>" --login` (a `REG_SZ`), replacing any
    other text. Turning an entry off in Windows' Startup apps list keeps
    the value (Windows records that elsewhere), so the item stays ticked.
    The tick is read when the icon appears and again after each click (the
    menu shows the registry, not the click); a change made elsewhere while
    the Gateway runs shows after the next click or restart. A failure to
    read counts as unticked; a failure to write is logged and the tick
    shows what is really there. *Undo:* none needed.
124. **The speech models' entries are S-23.3's exactly**, `vram_gb`
    included, so at every start the log has the usual line saying
    `stt_model "<name>".vram_gb` is accepted but has no effect (S-2.5).
    *Undo:* none needed.
125. **New library: `windows-registry` 0.6.1** (MIT OR Apache-2.0, from
    Microsoft's windows-rs), only on Windows, to read and write the two
    values with no unsafe code. It was already built into the Gateway
    through hyper-util, so nothing new is compiled. *Undo:* none needed.
## The owner's answers of 2026-11-21 (feature 6)

126. **While the error stays, Settings is greyed.** The Settings page is
    not served once serving stopped, so the tray's Settings item is
    disabled then (the simplest safe choice: no browser opened onto a
    page that is not there). Workshop keeps its usual rule (enabled when
    `runvil-workshop.exe` is beside the Gateway) and Launch at Login still
    works. Nothing else in the menu changes. *Undo:* none needed.
127. **The Ctrl+C outside test** (the owner's answer, 2026-11-21: A;
    `command_line.rs`, `s1_24_c3_6_c3_7_ctrl_c_stops_the_gateway_cleanly`).
    Windows switches Ctrl+C off for the first process of a new process
    group, and the Gateway (through tokio) does not switch it back on, so
    Ctrl+C sent to a Gateway started in its own group is ignored (tried).
    So the test starts a small helper, `ctrl-c`, in a new process group
    and a console of its own with no window; the helper switches Ctrl+C on
    just to start the Gateway (which inherits it), then off for itself.
    Asked by the test, it checks that only itself and that Gateway share
    the console, then sends Ctrl+C to its own group's id (never group 0).
    So the event can reach only the test's own Gateway: never the test
    runner, the owner's console or any process the test did not start. If
    the test stops early, the helper stops its Gateway by its handle (a
    harness test checks this). The helper, `src/bin/ctrl-c.rs`, holds the
    crate's only `unsafe` code (three Windows console calls, each with a
    SAFETY note); the `unsafe` allowlist now also takes single files, and
    names only that one in `gateway-conformance`. `windows-sys` (MIT OR
    Apache-2.0, already in the tree) is a Windows-only dependency of the
    test crate, with its `Win32_System_Console` part. *Undo:* none needed.

128. **The browser is opened through `rundll32.exe url.dll,FileProtocolHandler
    <Settings URL>`, not Explorer** (the owner's bug of 2026-11-21; it
    replaces the Explorer part of decision 118). With the builds from the
    tray work on (12:19 and 12:46 releases), a double-click beside a
    running Gateway opened File Explorer at a folder instead of the page:
    decision 118 had started `explorer.exe <URL>`, and Explorer is not made
    to take a web address; when it does not take its argument it shows its
    start folder. Feature 4 changed nothing in the release opener (only
    where test builds keep their record), and feature 4's own build still
    opened through `ShellExecuteW`. Now `rundll32.exe`, from the System32
    folder Windows names (`GetSystemDirectoryW`, not an environment
    variable), hands the whole URL as one argument to the program Windows
    has for `http` addresses, as a clicked web link opens; it is started
    the same detached way, outside the Gateway's job, so the browser it
    starts stays open after the Gateway stops (decision 118's reason
    kept). It is a long-standing, widely used way to open a web address
    from a program; `cmd.exe` is never used (`&` and `%` in a URL).
    Only a plain `http://` address of printable characters with no space
    or quote is opened, so it cannot be split or changed on the way; any
    other is refused with a reason that does not show the URL (the key).
    The tray's Settings item, `--browser` and a second launch all use this
    one opener. Test builds now also record the program and arguments a
    release build would start, in `test-opened-commands.txt` beside
    `test-opened-urls.txt`, and the outside test
    `c3_5_c3_6_c8_3_the_page_opens_in_the_default_browser_not_explorer`
    checks them (it failed first, showing `C:\Windows\explorer.exe`).
    *Undo:* none needed.

129. **Where the cross-site check (S-3.18) sits among the checks.** After
    the `Host` check (S-3.5), the route lookup and the routes-for-this-
    computer check (S-3.4), before the key, the cookie and loopback trust.
    So a path no route serves still gets 404 and a wrong method 405 (S-4.17;
    an `OPTIONS` preflight from another site gets S-3.12's 405), and another
    computer still gets S-3.4's bare 403; every request that would reach a
    route gets S-3.18's 403 first. S-3.18 says only "before the route runs";
    this order keeps every earlier answer as it was. *Undo:* move the one
    line in `http.rs` (`checked`).
130. **Every `Origin` header counts, `null` and an empty one included.**
    S-3.18 lets through only the Gateway's own address (`http://` or
    `https://` and exactly the request's `Host`, letter case and surrounding
    spaces ignored, the same comparison as S-3.2's); `null` (sent by
    sandboxed frames and local files) is not that, so it is refused. With
    several `Origin` headers all must match; the message names the first
    that does not, as sent (bytes that are not text shown as `�`). A request
    with no `Origin` is untouched, as S-3.18 says, even with
    `Sec-Fetch-Site: cross-site`; such a request is still refused without a
    key by S-3.2 and S-3.3, and a browser cannot attach a key without
    sending `Origin`. *Undo:* none needed.
131. **No other website is let through yet.** The allow-list (S-3.19) and
    the public address (S-3.21) are not built: `[server] cors_origins` is
    read and checked but has no effect, and the message is only `Requests
    from <origin> are not allowed.` (D-124). *Undo:* build S-3.19 and
    S-3.21.
132. **S-3.2's own `Origin` condition is kept.** Today a keyless request
    from another website is refused first by S-3.18 (403), so S-3.2's
    "browser requests from other sites need a key" (401) is not reached; it
    is kept for websites the allow-list will let through, which must still
    send the key (S-3.19). Two milestone-8.1 outside tests and one inside
    test changed from 401 to 403 for that case (`security.rs`, `page.rs`,
    `http-access-tests.rs`); their cases without `Origin` still expect 401.
    *Undo:* none needed.

## Sprint 9: the spec update's other changes (2026-11-21)

133. **Before logging starts, every line goes to standard error** (S-1.1,
    D-105), not only failures: a launch that lost the lock writes its
    "waiting" and "does not serve" lines there too, so it never touches the
    running Gateway's log. The Settings URL a second launch prints under
    `--print-url` still goes to standard output (C-3.6's installer check).
    A launch that waited and then takes the lock starts its log then, rotated
    like any start (the LATER.md item is done). Workshop starts the Gateway
    with no output streams, so it sees none of these lines, as before it saw
    none on the screen. *Undo:* send the info lines to standard output.
134. **`parallel_tool_calls` is sent only when `tools` goes into the body**
    (S-5.13, D-116): a caller's `true` or `false` is kept; anything else
    (missing, `null`, a string) becomes `true`. One call at a time on the
    reply (S-7.21) is still not built, so a caller's `false` is only passed
    to the model server. *Undo:* none needed.
135. **An anchor within a model card stays a link in the same tab** (S-3.14,
    D-113): `#` and a name, read as the browser reads it; `#/...` (a screen
    address) and a bare `#` stay plain text. It gets no `target="_blank"`,
    which would open the Gateway's own page in a new tab. The loopback rule
    (OVERNIGHT-DECISIONS 69 b) is kept, as the conductor chose. Note:
    DOMPurify removes `id`s, so such a link has nowhere to scroll to; a click
    changes the page's address to `#name`, which S-20.7 sends to the Local
    page. A question for the owner, not built around. *Undo:* add a target
    or drop anchors again.
136. **S-11.4's note uses thousands separators** (`8,192 tokens`), as the
    note's own `32,768` and S-12.36's messages do. It is sent only for a
    model found on disk with no `[[local_model]]` entry whose header gives
    a limit below 32,768, in the load route's answer and its library row
    while it is ready; `null` otherwise. The `/admin/status` entry (S-10.25)
    and the other report fields come with fitting. The Local page does not
    show it: text under the row is not in the owner's mock and needs a
    sketch. *Undo:* none needed.
137. **S-21.29's quoted values are hidden by a rule of their own**, run
    after S-21.12's and before S-21.11's: a name of either list (`x-`
    allowed, any letter case), not inside a longer word (letters, digits,
    `_` and `-` count as word), `=` or `:` with spaces, then a quote. Before,
    a quoted value after a plain (unquoted) `api-key`, `apikey` or
    `x-api-key` was missed; the rest was already hidden. The key shapes moved to
    `log/mask/shapes.rs` to keep `mask.rs` under 500 lines. *Undo:* none
    needed.
138. **Old-bug tests give the issue's full address** (R-93), e.g.
    `https://github.com/cppalliance/runvil-workshop/issues/17`, beside the
    spec IDs already in their names. *Undo:* none needed.

Sprint 9, 10.3: dotenvy and R-7's libraries (SPEC-UPDATE-2026-11-21.md
section 4).

139. **`.env` is read with `dotenvy` 0.15.7** (MIT, pinned exactly, no
    features, no libraries of its own; the owner's answer, 2026-11-21:
    dotenvy). Kept: only the `.env` beside the settings file, loaded in
    `main` before any thread starts; a variable already set wins (the first
    of two lines with one name counts); a missing file holds nothing; a
    byte-order mark is skipped (dotenvy's iterator keeps it, so the Gateway
    strips it first); a line dotenvy refuses, or a value holding NUL, is
    still the problem `.env (<path>) line <n>: expected NAME=value`, with
    the number of the line where the refused text starts (the text is
    handed to dotenvy one line per read to know it). Changed, as dotenvy
    does it: a `# note` after a space is dropped (`v#x` keeps it); `$NAME`
    and `${NAME}` inside values are replaced (from the environment, else
    the file's earlier lines, else empty text; `$NAME` without braces stops
    at `_`), not inside `'...'`; escapes `\"`, `\`, `\$`, `\ ` and `\n`
    work outside single quotes and any other escape is refused, so an
    unquoted Windows path such as `C:\Users\me` must now be written
    `'C:\Users\me'`; an unquoted value with a space in it (`A=two words`)
    is refused; a quoted value may span lines; names may also hold `.`. A
    last line ending in a space with no line end, which dotenvy alone
    refuses, is read. *Undo:* `settings/dot_env.rs`.
140. **The command line uses clap's `derive`** (spec R-7; clap 4.6.8, MIT
    OR Apache-2.0; `derive` adds clap_derive 4.6.8 and heck 0.5.0, both
    MIT OR Apache-2.0). Contained in `startup/cli.rs`: every option,
    help text, message and exit code is the same. Before the switch, a
    test compared the old definition's and the new one's help, long help,
    version, usage and the error text, kind and exit code for 28 command
    lines; all matched, and the test was then removed with the old
    definition. The outside command-line tests are unchanged. *Undo:* the
    builder definition is in git history.
141. **`serde_json` reads numbers with `float_roundtrip`** (spec R-7; no
    new library). Without it, about 30% of 200,000 spread-out floats sent
    in a request came out different in their last digit (very large or
    small exponents); now every one goes to the model server as sent
    (test `numbers_in_a_request_go_through_unchanged`). No answer bytes,
    byte test or `docs/openapi.json` changed.
142. **`tower` is not added.** R-7 names it "for middleware"; the Gateway
    has no middleware: it serves connections with hyper itself (milestone
    8.1) and its checks (host, key, cross-site) are its own code in the
    route registry. An unused library is an extra (CLAUDE.md), so it waits
    until something built needs middleware. (tower is already in the tree
    as part of reqwest and axum, not named by the Gateway.)
143. **reqwest: the operating system's trust store and `system-proxy`.**
    The trust store was already on: reqwest's `rustls` feature brings
    rustls-platform-verifier 0.7.1 (MIT OR Apache-2.0), which asks Windows
    to check certificates. `system-proxy` is now on (it turns on
    hyper-util's Windows' Internet settings and macOS reading, through
    windows-registry 0.6.1 and system-configuration 0.7.0, both MIT OR
    Apache-2.0 and already in the tree). The clients for GitHub and Hugging
    Face start from one place (`llama::github::outside_client`). A release
    build follows the `*_PROXY` variables, else Windows' Internet settings;
    the model-server and chat clients stay without a proxy (S-1.10).
    **Test builds use no proxy at all**, like the registry's empty stand-in
    (121): R-42 says tests never use the computer's proxy settings or the
    registry. Checked: reqwest does *not* skip a proxy for `127.0.0.1` by
    itself (only when `NO_PROXY` or Windows' exceptions name it), so
    before this a test Gateway with `HTTP_PROXY` set sent its GitHub
    requests to the proxy; the new test
    `a_test_gateway_never_sends_github_requests_through_a_proxy` failed
    then and passes now. *For the owner:* a release build whose `[hf]
    base_url` is on this computer would also go
    through a configured proxy unless its exceptions list it; always going
    direct for this computer's addresses is on the "later" list.
144. **Who may connect: the refusal messages.** Whenever `[server]
    trust_loopback` is on, a request with neither the key nor the sign-in
    cookie on a route that needs one gets S-3.2's message for the first
    condition it fails (another computer, then a cross-site browser, then
    another site's `Origin`), and "This route needs the Gateway's API
    key: ..." when it meets them all; S-3.1's "Missing API key" is left for
    `trust_loopback = false`. A cookie that is ignored (wrong
    `Sec-Fetch-Site`, made before a restart) counts as no key, as S-3.3
    says. So the sign-in cookie sent without `Sec-Fetch-Site` lets nothing
    in, but a chat with a local model goes through, as it would without
    the cookie (S-3.2). Routes: chat and `GET /v1/models` take the new
    access kind `KeyOrLoopbackTrust`; the page keeps `ThisComputerNoKey`.
145. **Home-network access (S-2.28), what is built.** With `lan_access =
    true` the Gateway listens at `0.0.0.0:<lan_port>` from the start: every
    IPv4 address; IPv6 is on the "later" list (simplest; a second listener
    with platform differences otherwise). With a `bind` other computers
    already reach, a log line says the setting has no effect; a port in use
    gives an error line and the Gateway serves this computer only. Both
    listeners stop together at the clean stop. Switching it at apply and
    `addresses` wait for the settings routes (S-2.9, `GET /admin/config`).
146. **"Another computer" stays on this machine.** No test listens on an
    address other computers reach: on Windows that can bring up a firewall
    question, which the owner's rules treat as touching Windows settings.
    Inside tests put another computer's address on the request
    (`http-keyless-tests.rs`) and serve the home-network routes on a
    listener bound at `127.0.0.1` (`startup/home_network-tests.rs`). So
    C-10.4 keeps its plain line (only an outside test may name it), and
    C-1.6's outside test uses a fixed port on `127.0.0.1`.
147. **Two splits inside areas.** `[server]`'s reading moved from
    `settings.rs` to `settings/server.rs` (the file would pass 500 lines);
    starting both listeners moved to `startup/home_network.rs` (`serving`
    passed clippy's 100-line limit). No new area, no code between areas.
148. **Old bug runvil-gateway#26** (any program could read saved provider
    keys without the key): the outside test asks every route in
    `/openapi.json` without a key, plainly and as the page would; only
    S-3.2's routes answer, and no answer holds the key or the saved Hugging
    Face token. Provider keys are not built yet (features 26, 29); their
    routes will be asked too once documented.

## Feature 8: model servers' record, leftovers and restarts (2026-11-21)

149. **The record's shape.** `<home>\.runvil\run\gateway.children.json`
    is `{"model_servers": [...]}`, each entry `gateway_pid`,
    `gateway_started`, `pid`, `started` (seconds since 1970, 0 when
    unknown) and `program` (the path the Gateway started, as given). It is
    written through the shared safe write (`discovery::save`: a
    `gateway.children.json.<pid>-<n>.tmp` file, synced, renamed over it;
    WHAT-TO-STEAL-CHECK.md item 2).
    A file of another shape (an older Gateway's, say) counts as empty and
    is replaced at the next write; its model servers are then never
    stopped, which can only leave a process running, never stop a
    stranger's. Simplest within S-1.14.
150. **When leftovers are stopped.** In step 6, right after the llama.cpp
    repair and before looking for the program; loads already wait for
    that. An entry of this very Gateway is treated as the spec words it
    ("every other entry"); none can exist at that moment. The warning is
    written only when at least one was stopped. A process is checked and
    ended through one open handle, so its id cannot pass to another
    process in between; one that cannot be opened to be ended is left
    alone.
151. **"Until the Gateway notices."** A model server that dies keeps its
    entry until the Gateway notices (its watcher, every 250 ms, or a
    request that finds it exited) and lets go of it; that removes the
    entry.
152. **Restarting on a request (S-1.17).** A chat naming a model whose
    model server died loads it through the load route's own load (same
    rules, making room included), then goes to the new model server. The
    restart count grows when a load begins from that died state (also by
    `POST /admin/load-model`); it is kept but not shown until
    `/admin/status` has `local_models` (S-10.25, feature 11). Other
    requests arriving during the restart get 503 `model_loading`, as
    today for any loading model (`load_on_request` and waiting for a load
    are feature 11).
153. **One retry (S-1.13).** A chat is sent once more only when its first
    attempt could not connect at all (`upstream_connect`) and before any
    answer started; the second attempt first runs S-1.17's check, so a
    dead model server is started again. A broken connection after the
    request went out is never retried (tested). The retry itself has no
    outside test: no fake model server refuses connections while alive.
154. **An abandoned restart (S-1.19).** When the chat that started a
    restart goes away before the load ends, the load is cancelled as an
    unload cancels it: the half-started model server is stopped and the
    model is `unloaded` with 0 bytes loaded. Load route calls still keep
    loading when their caller goes (decision 14).
155. **Tests.** Leftovers are stood in for by `ping` processes the test
    starts (and ends); the conformance crate reads process start times
    with PowerShell's `Get-Process`, so it needs no `unsafe` code (only
    the ctrl-c helper is on that list). The Gateway reads them through
    windows-sys (already used; no new library).
156. **Two new files inside the `llama` area:** `llama/children.rs` (the
    record and the leftover stop) and `llama/identity.rs` (process start
    time, program path, ending through a handle). No new area, no code
    moved between areas.
157. **A restart always runs to its end (review fix).** The restart a
    chat starts runs on a task of its own, so a chat that goes away while
    the load makes room (or anywhere else) no longer leaves the model
    `loading` for good: the cancel is read by the load wherever it has got
    to, and the model ends `unloaded` with 0 bytes, releasing waiters. Only
    the chat whose own call began the load abandons it (the load reports
    when it begins it); a chat that only waited on another caller's load
    (another chat, or `POST /admin/load-model`) never cancels it.
    `make_room` moved to `llama/loads/room.rs` (a split inside the area;
    `loads.rs` would pass 500 lines).
158. **A model server that does not exit keeps its entry.** When a stopped
    model server is still running 5 seconds later, its record entry stays,
    so the next start can still stop it (S-1.15).
159. **A record that cannot be read for a moment.** A missing file, or one
    whose content is not a record, counts as empty (S-1.14). A file that is
    there but cannot be opened or read just now (another program holds
    it) is not taken as empty: the change is made to the entries this
    Gateway last read or wrote; with none yet, the change is skipped (an
    entry not added, or no leftovers stopped this start), so no one else's
    entry is ever dropped. Simplest safe choice.
160. **Linux and macOS.** Start times are not read there yet (0), so S-1.14
    and S-1.15 are listed as partly built for those systems; with start
    times unknown no leftover is ever stopped there.

## The owner's answers of 2026-11-21, evening (to build next sprint)

161. **Card anchors jump inside the description** (S-3.14, D-113; updates
    135). A `#name` link in a model card scrolls to that heading inside the
    card, as the spec says; headings need safe names of their own for that,
    and clicking must not change the page's address (which today opens the
    Local screen). Not built yet.
162. **A model whose file header cannot be read loads with 32,768 tokens**,
    as S-11.4 reads, not the model server's own size. Not built yet.
163. **This computer's addresses never go through a proxy** (updates 143):
    a loopback `[hf] base_url` (a local mirror) or any other loopback
    address goes direct, even when Windows or the environment names a proxy.
    Not built yet.
164. **The Local page's "under 32,768 tokens" note (S-20.10) waits for
    feature 36**, with its sketch then; the Gateway already sends the note
    (`memory_warning`).

## Sprint 10, feature 9 (the conductor, 2026-11-21 evening; PLAN-9.md)

The owner is away; these are within the spec and easy to change later.

165. **Building llama.cpp from source (S-13.18) is skipped: hard stop.**
    GitHub's source archives have no published checksum, so it cannot meet
    S-13.11 or CLAUDE.md's checksum rule, and this laptop has no C++ build
    tools. Left for the owner and the spec side (SPEC-QUESTIONS.md).
    The owner (2026-11-21, start of sprint 11): stays skipped; added to
    SPEC-QUESTIONS.md row 16.
166. **Processor fallback before feature 13.** The hard-crash replay is
    built now; S-12.5's Vulkan reading (feature 13) counts as "other" until
    it exists, and S-13.36 stays partly built.
167. **Windows lists display adapters with `EnumDisplayDevicesW`**
    (windows-sys, already a dependency; the spec names no way).
168. **How far down GitHub's release list to read:** pages of 100,
    stopping at the first page with a usable release, at most 10 pages.
169. **`--install-llama-cpp` prints its progress on standard output only**,
    never into `gateway.log` (S-13.16's "prints"; S-1.6 says "log").
170. **`--backend auto` is accepted** by the install command (S-13.16
    allows it; S-1.6 leaves it out).
171. **Progress text before the release tag is known** stays as built;
    question for the spec side (S-13.41).
172. **No lock between the install command and a running Gateway** (the
    spec has none); on LATER.md.
173. **LATER.md's "also check the pinned digest"** has no pinned build to
    check once the newest release is followed; left for the owner's call,
    nothing built for it.
174. **`loading_models` keeps leaving out a model waiting for the
    install**, as the spec says.
175. **Outside tests and the adapter names.** The compatibility tests serve
    both the Vulkan and processor builds and accept either; the exact
    choosing rules are tested inside the code; `RUNVIL_NVIDIA_SMI` points
    at a missing file so no real NVIDIA or AMD tool runs.
176. **The llama.cpp page (S-20.31) waits for a sketch and the owner's
    OK:** the mock has no llama.cpp screen. Only routes and behavior are
    built tonight.
177. **Time limits for the graphics tools** (9a review): nvidia-smi gets
    S-12.2's 10 seconds; the adapter names get S-13.5's 15 seconds;
    hipinfo and rocminfo, which the spec gives no limit, get 15 seconds too.
178. **The NVIDIA libraries file (cudart) is downloaded and checked right
    after the program's file, before any unpacking**, so the install
    follows S-13.16's order (download, progress, unpacking, trying), and
    it is unpacked into the program's own folder (S-13.17 "beside the
    program").
179. **An automatic choice only ever steps down** (S-13.7): a processor
    choice never falls to Vulkan. When the automatic choice steps down, the
    log says why. A clearer message for a cuda build asked for when the
    driver's CUDA version can't be read goes with --backend (9b).
180. **Release-list pages have no size cap or overall limit** beyond the
    usual 30 s to connect and 60 s of silence (as the tag lookup always
    had); section 13 gives none. On LATER.md.
181. **The install command's failure reason is printed on standard output**
    too, with exit code 1 (decision 169 covers progress; the spec says
    nothing about where the failure goes).
182. **A refused or failed install command cleans up only what it started**
    (9b review): the download and staging folders are emptied only after
    this run began downloading, so a refusal (size, an unknown remembered
    choice, GitHub unreachable) never touches a running Gateway's own
    install. Two installs at once (the repair step included) stay on
    LATER.md with decision 172.
183. **On the command line the large-download refusal names
    `--confirm-large`**; the route keeps S-13.10's `confirm_large` wording.
184. **Other options given with `--install-llama-cpp`** (`diagnostics`,
    `--print-url`, `--browser`, `--login`, `--no-tray`, `--profile`) are
    still accepted and ignored: the spec says nothing, so nothing extra is
    built (LATER.md). Failures before logging starts (no home folder, the
    test safeguard) stay on standard error.
185. **The llama.cpp job's progress never goes backwards** (9c review):
    when a download is fetched again after a checksum mismatch, the job's
    progress and the busy percentage hold at their highest value until the
    new download passes it (S-13.26's "0 to 0.9").
186. **The update check has an overall limit of 30 seconds** (required
    now, CLAUDE.md; S-13.24 gives no number). Past it, the answer is the
    same as when GitHub cannot be reached.
187. **Every GitHub rate-limit answer starts the hold** (S-13.9 says any),
    including those to the installs' own lookups, not only the update
    check's.
188. **The hardware look runs once per Gateway run** and is kept: the
    update check's size reuses it instead of starting nvidia-smi and the
    other tools on every request.
189. **One GitHub release-list request at a time:** update checks that
    arrive together with nothing kept share one request ("at most once a
    day", S-13.23).
190. **Right after start, before the start-up look ends,** the update check
    answers `source: "none"`; left as is (a few seconds; LATER.md).
191. **The install route waits for the start-up look** (9d review): until
    start-up has repaired, stopped leftovers and looked for the program,
    `POST /admin/llama/install` waits for it (as loads do in S-1.1 step 6,
    with a time limit), then gives S-13.42's usual refusals, so it never
    installs over a program the settings or the environment name, and never
    races the automatic install.
192. **The build list shows the options when no program, or one found on
    PATH, is in use** (S-13.31: empty only when the release can't be read;
    S-20.31's Install button offers a choice of build).
193. **The build list's 30 seconds include the hardware look** (decision
    186; first use only).
194. **`reload_required` is true when a local model was loaded when the
    install started or is loaded when it ends** (S-13.42 "at the time").
195. **The install clears only its own progress text**, never a model
    load's.
196. **The install route waits at most 30 seconds for the start-up look**
    (decision 191); past that it answers 409 `llama_update_running` with
    "still looking for llama.cpp; try again shortly". Confirmed by the
    owner (2026-11-21, start of sprint 11).
197. **Release notes count only build releases** (9f review; S-13.29
    "every build release"): a release whose tag is not a build number
    (`v1.0`, `latest`) is left out, like drafts.
198. **Left for the route half of 9f (S-13.28)**, from the 9f review:
    bare GitHub addresses keep wrapping or trailing marks (`**`, quotes,
    `>`); a summary has no length cap (one first line can be up to the
    4 MiB note cap); invisible format characters (right-to-left override,
    zero-width space) can sit in a link's text. Decide these with the
    route, before the page shows the notes.
199. **Which releases are "between" the installed and the newest** (S-13.28
    does not say): to be settled when the route is built; recommendation:
    GitHub's release list, newest first, down to the installed tag.

## Sprint 11 (night of 2026-11-21): feature 9e, update and switch while running

200. **Update and switch wait for start-up's look for llama.cpp** (as the
     install route does, decision 191). Past 30 seconds the update answers
     409 `llama_update_running` and the switch answers `started: false`
     with `llama_switch_running`.
201. **A reply that starts between the busy check and an unforced unload**
     ends the job with an error, and the route answers 409 `model_busy`.
202. **An update's `requested_backend` is empty (null) when no `backend`
     is given** (the remembered choice is used).
203. **Switching to the build already in use** (`llama_backend_selected`)
     ends the job as `success` with both `message` and `error` holding
     "llama.cpp is already set to <build>.", as S-13.32 says word for
     word (the 9e review caught the first version leaving `error` empty).
204. **Invalid JSON gets no `param`** in the error; other refusals name the
     field. For the owner: S-13.32 says "each with `param`" but names no
     field for broken JSON (there is none to name).
205. **The switch's forced GitHub lookup and the hardware look share one
     30-second limit**; GitHub's reason goes to the log.
206. **A start-up profile load that falls during an update or switch does
     not begin**; that model stays unloaded until it is next needed.
207. **"Unload every local model" skips models that already failed.**
208. **The switch's `reload_required` means "a model server was stopped".**
209. **During the automatic first install, an update is refused with
     `llama_update_unsupported`** (that refusal comes first in S-13.25's
     order).

## Sprint 11: feature 9f, the release-notes route

198. (settled) Bare GitHub addresses in release notes no longer take in
     `**`, quotes, `<>`, brackets or trailing punctuation, and invisible
     characters are removed from summaries and links. A length cap on a
     summary is not built (decision 214).
199. (settled) "Between" means GitHub's release list, newest first, down
     to the installed tag.
210. **A forced release-notes refresh obeys both waits**: at most once
     every 30 seconds, and not within a minute of a failed read.
211. **One release-notes "read" covers one installed/newest pair**: the
     whole read has a 30-second limit (as decision 186), each page 6 s.
212. **When up to date, `latest_tag` is still given; `release_url` is
     given whenever there is a newer release**, even if its notes fail.
213. **Refusals of a bad tag in the query name the field (`param`)**, like
     the other refusals (decision 204).
214. **No length cap on one change's summary** (the spec gives none). For
     the owner: a cut at 500 characters would keep the page tidy if a
     release's first line is huge. Not built.
215. **An empty tag in the query counts as not given.**
216. **An entry in GitHub's release list that is not a release is
     skipped**, not an error.
217. **Release notes read GitHub's list 25 releases per page, at most 10
     pages (250 releases)**, because a real page of 100 llama.cpp releases
     is 7.3 MB, over S-13.28's 4 MiB cap (9f review; measured on GitHub).
     When the installed release is further back than that, the answer
     says `matched: false` with `release_notes_unavailable`, still lists
     the newest 50 changes read, counts only those in `total_changes`,
     sets `truncated`, and is kept like a failure (asked again after 60 s).
218. **A GitHub address written with a backslash stays plain text** (9f
     review), and a Markdown link's address is cleaned like a bare one.

## Sprint 11: feature 9g, the processor fallback

219. **The S-13.37 warning is logged word for word**, "(stopped making
     progress)" included, even when the cause was a crash.
220. **The processor replay drops `--fit on` and any layer-count options**
     before adding `--gpu-layers 0 --fit off --device none`.
221. **Loads that can fall back to the processor get S-13.36's own time
     limits**, as the spec says word for word: a total of 30 minutes for
     models up to 10 GB, 3 minutes per GB from 10 to 20 GB, and 60
     minutes from 20 GB up. Before, every load had 60 minutes. **For the
     owner:** this affects the Gateway's automatic Vulkan build, which is
     what Intel computers (your Arc laptop) and AMD computers without ROCm
     get; other builds are unchanged. PLAN-9.md had guessed "normal limits
     apply"; the spec says otherwise, so the spec was followed. The spec
     notes these numbers come from Studio. Raising `load_max_seconds` no
     longer gives small models more than 30 minutes.
222. **The fallback copy's owner file holds the process number as plain
     digits.** A folder whose owner file holds no number is left alone; a
     process the Gateway may not look at counts as still running; on
     Linux and macOS nothing is removed yet (feature 40).
223. **An abandoned restart (S-1.19) forgets the processor fallback**, and
     so does a build that can no longer fall back.

## Sprint 11: feature 22, models already on the computer (PLAN-22.md)

224. **"Clear" never empties a file that a `[[local_model]]` entry names
     by its path** (model, projector, `chat_template_file`, adapters), as
     S-19.26 says outright (PLAN.md question 10, first point). A download
     that an entry names as `org/repo:QUANT` is still cleared, and the
     entry then reads `downloaded: false`.
225. **A remembered download folder leaves the list only through the
     64-folder cap** (the one used longest ago goes); a folder that is
     gone or now refused stays remembered (S-19.19; PLAN.md question 10,
     second point). Feature 22 only reads the list; feature 23 writes it.
226. **For the owner (not built yet, part 22h):** the folder browser lists
     drive letters, and touching a mapped network drive can make Windows
     sign in to that server. Recommendation: list local drives only. The
     outside tests of the folder browser wait for your answer on whether
     a test-only setting for stand-in drives is allowed (PLAN-22.md
     question 2); until then 22h gets inside tests only.
227. **Scan-folder refusals at start-up all start the same way** (a
     private folder and a network folder alike): `local.scan_dirs (<folder>): `
     then the message. For a private folder S-19.16 step 3 says to give
     S-2.19's message, which itself names the setting, so the text repeats
     it ("local.scan_dirs (X): local.scan_dirs (X) is inside another app's
     private folder, ..."). **For the owner:** easy to drop the repeat.
228. **At start-up a scan folder gets S-19.16's steps 1 to 4, 7 and 8**, as
     the spec says (the 22a review caught a first version that skipped a
     blank folder and put off steps 7 and 8).
229. **A scan folder written as a relative path is read from the settings
     file's folder**, like the other relative `[local]` folders (decision
     84), never from the folder the Gateway was started in (which can be
     C:WindowsSystem32 when it starts at sign-in). The spec does not say.
230. **When `%ProgramFiles%` or `%ProgramFiles(x86)%` is not set**, the
     system-folder list uses their usual places.
231. **Ollama's Linux folders wait for feature 40** (Linux and macOS).
232. **On Windows, trailing dots or spaces in a folder name don't get
     around the private-folder check** (Windows ignores them).
233. **Not built yet (with S-2.20): following 8.3 short names (`UNSLOT~1`)
     and links before the private-folder check.** The check reads the path
     as written, so a short name or a junction could still lead into a
     private folder. S-2.19 stays partly built.
234. **The `url` library was updated from 2.5.8 to 2.5.9** (with
     `form_urlencoded` 1.2.2 to 1.2.3), same authors and licenses
     (MIT or Apache-2.0), because a security advisory published tonight
     (RUSTSEC-2026-0592: a crash on deeply nested `blob:` addresses)
     made the pre-push license-and-security check fail.
235. **The 2:20 AM handoff stayed in this session.** HANDOFF.md was written
     and pushed as asked, but the app refused to start a new session
     without the owner there to approve it, so the same conductor carried
     on (the app shortens older conversation by itself when it gets long).
236. **A model that is loading when its file disappears stays listed until
     a later disk update** (22b).
237. **Walking a Hugging Face snapshot stops at 16 folders deep and 2,000
     entries per folder**, as a safety net. **For the owner:** S-19.6 says
     "any depth"; real snapshots are one or two folders deep.
238. **The library's other routes (model details, loads, Remove from
     disk) also refresh the disk list first**, as they already read the
     disk each time.
239. **Folder links inside the Hugging Face cache are not entered; file
     links are read where they lead** (the cache's own files are links).
240. **The disk update after a download runs once the download job has
     ended**, so stopping the Gateway never waits on the disk.
241. **A Hugging Face cache folder counts only when named `models--...` in
     lower case**, as Hugging Face writes it.
242. **The first disk update at start-up runs in the background**, so the
     Gateway answers at once.
243. **A link on the way to a Hugging Face cache file is checked by where
     it points (read as text) before it is followed**; a link to another
     computer, a device or another app's private folder means the file is
     not listed (22b review). At most 32 links are followed for one path.
244. **S-2.20's overlap rule is built as a text check**: a models folder or
     llama.cpp folder inside the Hugging Face cache (or the cache inside
     it) stops start-up with the spec's words, so the Gateway can never
     write into the cache. The `cache_dir` message names the llama.cpp
     folder.

## Sprint 11: feature 22 part c (hidden models, files put in by hand, loading)

245. **A split model's other parts are listed with its first part.**
246. **In the models folder, folder links are never entered and file links
     are checked by where they point before being followed** (as 243).
247. **Order in the models folder:** its own files first, then each
     subfolder in name order.
248. **Versions with no download record use S-17.16's projector choice**
     among all projectors in that folder.
249. **A found model's `source` is its first file.**
250. **`[local] embedding_model` is read as written, only to hide it.**
251. **A download with any file in the Hugging Face cache counts as a
     cache copy** (`hf_cache`, not removable).
252. **Downloads do not reuse cache copies yet** (S-18.2, feature 23), so
     the version list can say "downloaded" for a copy that a download
     would still fetch.
253. **Skipped, for the owner and the spec side (SPEC-QUESTIONS.md rows 17
     and 18):** listing models from earlier Hugging Face cache locations
     (S-19.40 says to; S-2.17 says that list is "used only for cache
     sizes"), and "an older cache location some tools used", which the
     spec never names. S-19.40 stays partly built.
254. **For the owner (the spec as written, not changed):** any folder two
     levels down in the models folder counts as a Gateway download
     (`org/repo`, S-19.7 with S-19.14). So a model file you drop into
     `models\A\B\` is listed as removable, and "Remove from disk" would
     delete it. Files dropped directly into `models\` or one level down
     are listed as "put in by hand" and are never removed.
255. **While a download is running, files in its folder that have no
     record yet are not listed** (22c review); finished, recorded versions
     in the same folder stay listed, so a running model is never unloaded
     because another version of it is downloading.

## Sprint 11: feature 22 part d (LM Studio, Ollama, Hermes)

256. **Each Ollama tag gets its own link folder** inside the Gateway's own
     `runtime\ollama-links`, because two tags could otherwise end up with
     the same file name. Nothing is ever written in Ollama's folder.
257. **A manifest, config or LM Studio settings file over 4 MiB is treated
     as unreadable.**
258. **A file link under Ollama's `manifests` is read when its target is
     allowed; the `blobs` folder is judged like any other path.**
259. **A manifest that no longer names a model at load time gives "could
     not materialize model blob".**
260. **Load errors keep the usual `model "<name>": ` start** before the
     spec's words.
261. **No entry cap on the Ollama walk or Hermes' folders.** KNOWN-ISSUES
     K-14 says to ask the owner before adding one. **For the owner:**
     should there be one, like LM Studio's 2,000 per folder?
262. **A relative LM Studio `downloadsFolder` is ignored** (the spec does
     not say what it is relative to).
263. **For the owner (how the spec works, not a choice):** an Ollama model
     is loaded through hard links the Gateway makes in its own folder.
     If Ollama later deletes that model, its disk space stays used until
     the Gateway's runtime cache is cleared (Clear, part 22j). If the
     Gateway is stopped mid-load, a small leftover link can stay there.

## Sprint 11: feature 22 part e (scan folders and --scan-dir)

264. **A relative `--scan-dir` folder is read from the folder the Gateway
     was started in** (as usual for the command line; settings-file scan
     folders are read from the settings file's folder, decision 229).
265. **A `--scan-dir` folder is listed as typed**, not as the disk resolves
     it.
266. **A link on the way to a `--scan-dir` folder that may not be followed
     is refused with S-19.16 step 2's words.**
267. **A refused `--scan-dir` folder is logged as S-1.5 says, `--scan-dir
     folder skipped: <reason>`**, and start-up goes on (22e review).
268. **The 200-model limit per scan folder counts before hidden models are
     left out.**
269. **`--scan-dir` folders do not include subfolders.**
270. **Left for later:** reading the remembered download folders (S-19.19)
     comes with feature 23, which writes them; slow scan folders (S-19.41)
     need a per-folder time limit and a kept status.
271. **For the owner and the spec side:** a scan folder with "include
     subfolders" on that happens to hold a Hugging Face cache lists GGUF
     files from older snapshots too (by path); S-19.6 lists only the newest
     snapshot for the real cache. Left as is.

## Sprint 11: feature 22 part g (model path and "Show in Explorer")

272. **A reveal body with a text `path` is the by-file form even when
     blank** (answered 400).
273. **A reveal body that is not JSON, or has neither text field, gets 400
     `path or model is required`.**
274. **Every reveal "not found", a missing version included, is 404
     `reveal_path_not_found`.**
275. **The private-folder refusal names the field `path`.**
276. **A place whose links may not be followed is refused as a private
     folder.**
277. **Reveal by file matches each model's first file.**
278. **Explorer is started by its full path in the Windows folder**, outside
     the Gateway's job (as the browser is, decision 128), never by bare name
     (22g review).
279. **Reveal refuses network and private folders only, as the spec lists**;
     any path that is not a model's file already gets 404.

## Sprint 12 (day of 2026-11-22)

280. **The owner approved both sketches as they are (2026-11-22):**
     `sketches/llama-cpp.html` and `sketches/models-on-computer.html`. Their
     menu items are added through the page's own registry
     (`web/src/core/registry.ts`). Order of building: llama.cpp in Settings
     and "Show in Explorer" first (their routes exist); cache sizes and
     Clear after parts 22i and 22j; the model-folders screen after feature
     26 (adding a folder stages a settings change, S-20.41).
281. **The page gets a Settings screen frame now** (the mock's rail item),
     holding only the sections that are built, each signing itself up
     through the registry in the mock's tab order. Today that is only
     llama.cpp (after where Gateway will go). The mock's other tabs appear
     when feature 35 builds them.

## Sprint 12: feature 22 part f (Remove from disk, the rest)

282. **Remove from disk takes a model's exact name or its location code**
     (S-3.11, S-9.11), no longer public names. The page sends the name the
     list gives, and COMPATIBILITY.md lists no Workshop call to this route,
     so nothing breaks (22f review).
283. **Scan or app folders placed inside the models folder keep their
     files**, downloads included; their rows are not removable.
284. **A file put in by hand that a settings entry reaches another way is
     refused with "a file you set in gateway.toml".**
285. **A projector that a settings entry names by path is kept, not
     refused.**
286. **For the owner:** S-19.43 says the removal preview counts a file you
     put in by hand, but the preview finds models only by their Hugging
     Face name, which these files lack. Nothing extra was built; the page
     already shows the row's own size.
287. **For the owner (S-19.43, the spec as written):** files you put into
     the models folder yourself can now be removed with "Remove from disk"
     (after the page's confirmation), with their projector when no other
     model uses it. Until now they could not (decision 55).
288. **For the owner:** a scan folder, LM Studio folder or Hugging Face
     cache that holds the whole models folder (for example your home folder
     added as a scan folder) does not stop Remove from disk inside the
     models folder; otherwise Remove could never delete anything. S-19.26
     says "never deletes from scan folders", so please confirm.
289. **A row of an unknown kind is refused with "'<name>' was not removed:
     the Gateway does not delete it"** (the spec has no text for it).

## Sprint 12: the page for llama.cpp and "Show in Explorer"

290. **"Show in Explorer" appears only for a model with files on disk.**
291. **The large-download question comes first**, from the size the page
     already has; the "a model is answering" question comes after the
     Gateway refuses an update for that reason.
292. **The page asks for the llama.cpp job's progress every second only
     while a job runs.**
293. **When the latest release can't be looked up, the card says "Could not
     check for an update: <reason>"; when the release notes fail, "What's
     new could not be read."**
294. **When `gateway.toml` or RUNVIL_LLAMA_SERVER names the program, the
     llama.cpp section shows only the Gateway's reason** (nothing to
     install, update or switch).
295. **Settings sections sign up through the registry as parts in a
     `settings` slot**; `#/settings` opens the first built section until
     System exists.
296. **The Settings screen shows its name in the title bar only**, like the
     built Local screen, not again as a heading inside the page (the
     sketch repeated it). Easy to add if you want it.
297. **The page's shared every-second timer can send a new request before
     the last one answers** (core/poll.ts). The llama.cpp section now
     skips a tick while one is waiting; other screens keep the shared
     design (Local's five-second list refresh). A later look, not urgent.

## Sprint 12: feature 22 part h (folder browser routes)

298. **The folder browser lists fixed drives only**, each judged by what
     Windows says the drive is before anything on it is touched; removable
     and CD drives are never touched. A mapped network drive gets the
     network refusal; an unused letter counts as missing.
299. **Test builds list no drive roots** (decision 226 still waits for you).
300. **Link folders, and links that may not be followed, get the
     private-folder refusal** (as decision 276).
301. **`show_hidden` is checked first**; messages name the path as worked
     out from what was asked; hidden folders holding models sort with the
     model folders; `model_files_here` is sorted by name.
302. **The page's generated types file is near its 500-line limit**; the
     next routes will need the generator to split it (inside the same area).
303. **Every place that opens a folder or follows a link now asks Windows
     what the drive really is first** (22h review): a mapped network drive,
     a WebDAV or any drive Windows does not report as a plain local disk
     counts as a network place and is never opened, so no scan can make
     Windows sign in to a server. Only known local disk forms count as
     local (the safe direction).
304. **A drive letter with no device behind it is never touched** (a
     remembered but disconnected network drive could otherwise make Windows
     try to reconnect and sign in). Such paths are answered from their text:
     a scan folder reads `missing`, a model file "not downloaded", and a
     `cache_dir` or `model_storage_dir` there stops start-up with "Path does
     not exist".

## Sprint 12: feature 22 part i (cache sizes)

305. **Cache folders on another computer, on a drive with no device, or
     behind a link that may not be followed are left out silently.**
306. **Cache paths are shown as written; a link at a cache's root is shown
     and blocked.**
307. **The matplotlib refusal reads `Refusing to empty <p>: it holds the
     matplotlib cache <q>`.**
308. **A row's `blocked_reason` comes only from its own folders.**
309. **Before its first measuring ends, a row answers 0 with `refreshing`
     true**; Refresh still sends slow rows to the background.
310. **A size walk stops 64 folders down and after 2 minutes.**
311. **`clear_size_bytes` is the whole size until part 22j.**
312. **Test builds only ever ask a stand-in pip or npm inside the test's
     temporary folder.**
313. **For the owner:** an `HF_HUB_CACHE` folder not named `hub` counts as
     its own Hugging Face home (the spec read literally), so it is a
     protected place and its row is never measured. The same applies to a
     cache set with `[hf] cache_dir`, and to every earlier cache location,
     whose folder is not named `hub` (22i review).
314. **pip and npm run in a Windows job of their own**, so stopping them
     after 5 seconds also stops anything they started; they run in the
     Gateway's temporary folder and only their first 64 KiB of output is
     read. Other programs the Gateway runs to check them keep at most 1 MiB
     of each output.
315. **A Hugging Face cache breakdown that runs out of time answers what it
     counted so far, marked `truncated`**, stopping 1 second before the
     request's own limit (the spec has no such mark).

## Sprint 12: feature 22 part j (Clear)

316. **While Clear runs, new loads wait, and new downloads are refused with
     the existing removal words** if the models folder is being cleared.
317. **A model folder in use is kept whole**; a processor copy counts as in
     use while its owner process runs; `llama-slots` is kept (emptied)
     while a model server runs.
318. **The Gateway's other own folders, the settings file and the state
     folder's own files are never cleared.**
319. **Clear sizes count bytes actually freed** (a link, or a file another
     name keeps, counts 0); entry counts are entries directly in the folder
     that go entirely; results follow the order the keys were named.
320. **Clear's failures read `could not delete <path>: <reason>`**, with the
     path shown to every caller, as S-3.9 allows for the cache routes. Clear
     has no time limit (the spec sets none, like Remove from disk). **For
     you:** while Clear runs it holds loads back, so a chat that needs a
     model loaded waits until Clear ends.
321. **Clear refuses the models folder outright when another app's folder
     or a scan folder is the same folder or holds it** (22j review: without
     this, clearing could have deleted LM Studio's or Ollama's models), and
     the "no new loads or downloads" hold lasts exactly as long as the
     deleting, for Remove from disk too.
322. **A refused Clear row reads `<path> is or lies inside <place>; it is not
     cleared`**, with a clear size of 0; its `blocked_reason` in the cache
     sizes stays as the spec gives it.
323. **A scan folder that holds the whole models folder (your home folder,
     say) blocks Clear of the models folder**; Remove from disk is not
     affected (decision 288).
324. **When Clear can't tell what to keep, it doesn't clear** (22j second
     review): if the remembered-folders file, or any other list of places to
     keep, can't be read or understood, the models folder is not cleared.

## Sprint 12: the page for cache sizes and Clear

325. **Settings now lists System first; it holds only the Caches card until
     feature 35 builds the mock's other System content.**
326. **Cache rows: the Gateway's own first, then Hugging Face, then other
     programs'; caches with no folder are hidden.** Sizes show as GB with
     one decimal, whole MB below 1 GB, whole KB below 1 MB; "Free space"
     names no drive letter (the answer doesn't say which).
327. **A cache the Gateway blocks shows its reason and gets no tick box**;
     the Clear question lists what a clear would remove now, not the whole
     size; while sizes are still being measured the card says so; each
     Clear error reads "cache name: Gateway's text", and the result turns
     amber when there are errors; a Hugging Face breakdown is kept until
     Refresh or Clear.
328. **No cache can be ticked for Clear while any size is still being
     measured** (Caches page review; the Gateway's answer says only that
     some cache is being measured, not which): otherwise the question could
     say "0 KB" for a models folder holding many GB. The tick boxes show
     greyed with "being measured". After a Clear that gets no answer, the sizes
     are asked again and the ticks cleared. **For you:** easy to change.
329. **Visible differences from the approved sketch, all from the spec or
     the real data:** "Free space" names no drive; rows show their folders
     and entry counts; the llama.cpp row is "llama.cpp install (Gateway)"
     and can't be ticked (S-19.34); a Logs row appears; Refresh reads
     "Measuring…" while it works; Contents becomes "Hide"; the models
     warning is amber; status lines say when sizes are being measured,
     failed or found nothing.

## Sprint 12: "what old settings need" (PLAN-OLD-SETTINGS.md)

330. **Files pinned by an `https` link with a checksum are kept in
     `<models folder>\.runvil-links\<16 hex>\<file name>`.**
331. **With `flash_attention = false` on an older llama.cpp whose help shows
     only a bare `--flash-attn`, the option is left out.**
332. **`gpu_layers = -1` gives `--fit on` with no layer count.**
333. **An entry with `kind = "embedding"` and `thinking = "switchable"` is
     listed as never thinking.**
334. **Chat-template-file refusals read `model "<name>": chat_template_file
     (...)`.**
335. **ROADMAP-ORDER's "Before 12" question (trying a failed `--help` read
     again) does not block this group.**
336. **In the model list, `max_output` and `default_temperature` follow
     `parallel_tool_calls`, in S-9.2's written order, and appear only when
     the entry sets them.** A model found on disk takes the defaults.
337. **An entry's `images` key is not read yet** (nothing would use it until
     feature 19); `images` stays false.
338. **With `flash_attention = false` and a llama.cpp whose help can't be
     read, the Gateway passes `--flash-attn off`.**
339. **`gpu_layers = 0` also sets `CUDA_VISIBLE_DEVICES=-1` for that model
     server only**, after `LLAMA_API_KEY`; a layer count or -1 turns off the
     processor fallback (S-13.35).
340. **The API description gives `default_temperature` no range**, because
     online models will share that field.
341. **`--fit` is passed only when llama.cpp's help lists it** (when the help
     can't be read, as if listed: the rule already used for flash attention
     and the memory formats, S-11.13).
342. **A clean stop now waits up to 6 seconds for a model server's stop that
     is already under way** (S-1.20's 5 seconds plus 1 for clean-up), so no
     stop log line, record clean-up or processor-copy clean-up is lost (the
     cause of a test that failed once; KNOWN-PROBLEMS.md).
343. **A chat template file on a drive letter with no device fails that
     model's load ("Path does not exist")** instead of stopping start-up;
     links on the way are judged before each load (one that may not be
     followed gets the private-folder refusal).
344. **The `builtin:` log line is S-2.5's standard wording, without the
     value.**
345. **The owner's answers for milestone 12.11 (2026-11-22):** a settings
     entry with a Hugging Face–style `org/repo:QUANT` source AND a checksum
     is refused as the spec says (our example old-format settings file is
     fixed; SPEC-QUESTIONS.md row 22 asks whether real old files do this);
     and the test-only setting `RUNVIL_GATEWAY_TEST_LINK_ORIGIN` is allowed,
     read only by test builds and with no effect in the real Gateway, so the
     web-link download test never uses the internet.
346. **The owner's answers (2026-11-22) on the nine waiting questions:**
     - 161 to 163 (card `#section` links jump inside the card; an unreadable
       model size loads with 32,768; this computer's addresses never go
       through a proxy) are built next sprint (13). 164 (the Local page's
       "under 32,768 tokens" note) still waits for feature 36.
     - 173: LATER.md's "also check the pinned digest" is dropped.
     - 214: a release's summary is cut at 500 characters.
     - 226: no test-only stand-in drive list; inside tests cover drive roots.
     - 227: the repeated setting name in the scan-folder message is dropped.
     - 237: the Hugging Face cache walk keeps its 16-deep / 2,000-entry limits.
     - 261: Ollama and Hermes folders get a 2,000-entries-per-folder cap.
     - 288: confirmed; a scan folder holding the models folder doesn't stop
       Remove from disk.
     - 296: the Settings name stays in the title bar only.
     The code changes (214, 227, 261, and S-19.21's line for 226) are one
     small milestone after 12.11.
347. **A chat template path with spaces before or after it is refused**
     (checked both as passed and trimmed; 12.9 review). Easy to undo.

## Sprint 12, milestone 12.10 (feature 6, the tray)

348. **Replaces decision 119: during a stop the tray icon stays, with its
     last status line and menu unchanged, and goes only as the process
     exits.** (A "Stopping" status line was tried and taken out in review:
     C-3.9 allows only "Starting", "Running - ..." and "Error - serving
     stopped".)
     The tray window refuses another program's request to close it (that
     request is logged and never stops the Gateway). Every wait in a stop
     has a time limit (connections 10 s, downloads 5 s, each model server
     5 s, leftover work 5 s, the icon 2 s), and the log names who asked for
     each stop (`POST /shutdown from <address>`, tray Quit, Ctrl+C, closing
     the console window).
349. **Not built (for the later list): the Gateway does not run its clean
     stop when you sign out of Windows** (it is simply ended). The spec says
     nothing about sign-out.

## Sprint 12, milestone 12.11 (feature 23's part for old settings)

350. **A web-link model is fetched when it loads** (at start-up or through
     the load route) into `<models>\.runvil-links\<16 hex>\<file name>`; a
     copy already there is reused while it still matches its checksum, and
     fetched again if not. Its progress shows as `downloading` while the
     copy is checked.
351. **Projector and helper-model problems read `local_model "<name>":
     multimodal_projector: ...` (or `speculative: ...`)**; a projector with
     `source = "auto"` may carry a checksum.
352. **Messages use the link's file name** (`model.gguf` when it has none
     usable); errors read `<host> answered <code> for <file>`; an answer
     that gives no size fails at once.
353. **No free-space check before a web-link download yet** (S-18.39, feature
     23); a test build without the stand-in server fetches no link at all.
354. **A web-link download may not be redirected from https to anything
     else** (12.11 review); the checksum protects the file, but not privacy.
355. **A refused redirect reads `contacting <host>: a redirect to an address
     that is not https is not followed`.**

## Sprint 12, milestone 12.12 (the owner's small changes, decision 346)

356. **A cut release summary keeps 499 characters plus "…"** (500 in all),
     never splitting a character and dropping a space before the "…".
357. **Ollama's and Hermes' 2,000-entry cap applies to each folder on its
     own**, as the owner chose (like LM Studio).

## Sprint 12: the owner's answers on feature 26 (PLAN-26.md) and two others

358. **The owner's answers (2026-11-22):**
     - New libraries approved: `aws-lc-rs` (already in the build; ISC,
       Apache-2.0, MIT, BSD-3-Clause, MIT-0) for encrypting saved keys,
       `toml_edit` (MIT or Apache-2.0) to keep the settings file's comments
       and layout, `minijinja` (Apache-2.0) to check chat templates.
     - Saved keys show as `"***"` when the settings are read, so a program
       that reads and saves them back keeps them (SPEC-QUESTIONS.md row 23).
     - The secret-key file is locked to the owner's account on Windows too.
     - A key file that can no longer be read: a new one is made and a
       warning logged. **If it is the key that protects saved secrets, the
       warning says plainly which saved keys must be entered again, in the
       log and on the page.**
     - Cancelling an apply: 26 builds only the stopping point; the cancel
       route comes with feature 18.
     - Feature 12's checks: the staging half of S-11.16 is in 26c; its
       start-up half (paths on other computers or in private folders in a
       hand-written `extra_args`) is recommended to come with 26 too (waiting
       for the owner); `POST /admin/validate-chat-template` (S-11.22) and the
       template check before each load (S-11.21) stay with feature 12 (not
       staging checks).
     - The model-folders screen comes right after 34a's "changes not
       applied" bar.
     - E-1.22 (keeping comments) moves from 37a into 26e.
     - runvil#171: no warning on Discover before download; the idea goes on
       the later list.
     - LM Studio's 2,000-entry limit becomes per folder, like Ollama and
       Hermes.
359. **The start-up half of S-11.16 is built with feature 26, in part 26c**
     (the owner, 2026-11-22): a hand-written `extra_args` list gets step 6 of
     S-11.15 at start-up (no file options on other computers or in other
     apps' private folders), so llama.cpp is never handed such a path.

## Sprint 12, milestone 12.16 (feature 26, part 26a)

360. **A damaged `secret.key` is kept, as S-2.13 says** (confirmed by the
     owner, 2026-11-22, replacing decision 358's "make a new one"); the Gateway's own key
     then works for that run only, with a warning that names which saved
     keys can't be read.
361. **A `gateway.secrets.toml` that isn't valid TOML is kept as it is, with
     a warning, and nothing is saved over it**; upper-case hex in
     `secret.key` counts as damaged; the install command never saves a key.
362. **The Hugging Face token is looked for in the settings file, then
     `HF_TOKEN`, then the saved token.**

## Sprint 12, milestone 12.17 (feature 26, part 26b, first half)

363. **`GET /admin/env` says a variable is set by looking at the
     environment first, then `.env` as it is now**; an `[[endpoint]]` entry
     is named by its `id`, then its `name`; if the settings file can't be
     read, the list still answers with `.env`'s names.
364. **The page's generated types are split into two files in the same
     folder** (`api.ts` re-exports `operations.ts`) to stay under 500 lines;
     the page's imports are unchanged.
365. **`.env` and the settings file read by `/admin/env` are never read on a
     network, device or no-device drive, nor past 1 MiB** (12.17 review). The
     start-up read of the settings file itself still lacks the drive check:
     first thing for sprint 13 (HANDOFF.md).

## Sprint 13, milestone 13.1 (feature 26: the start-up drive check)

The owner is asleep; these are within the spec and easy to change later.

366. **A settings file over 1 MiB stops start-up, like a file that can't be
     read** (keeps decision 365's cap for every read of it). So the Gateway
     never writes a file it would then refuse, part 26e must refuse to save
     a settings file over 1 MiB, with a clear error. Easy to lift later.
367. **A settings file on another computer:** if `--config` or
     `RUNVIL_GATEWAY_CONFIG` names it, start-up stops with S-2.18's reason;
     a `gateway.toml` on a network place beside the program or in the
     working folder is skipped (as is one on a drive letter with no
     device), with one log line naming the skipped place. A relative
     `--config` is judged after joining it to the working folder.

## Sprint 13, milestone 13.2 (feature 26, part 26b second half: `GET /admin/config`)

368. **What `config` shows in place of a key:** a key written in the file
     shows as `"***"` and a key saved from the page also as `"***"`
     (decision 358); an empty key shows as `""`; a value that is a single
     `${NAME}` shows the reference as written (S-2.6), never the
     variable's value; anything else holding a key shows `"***"`. The
     Gateway's own generated key is not in `config`; its entry reads
     `status: set`, `source: stored`. A saved web-search key shows only
     when `[tools.web_search]` is in the file.
369. **For the owner:** `[[endpoint]] headers` and a model's `env` can hold
     keys, but S-2.12 doesn't list them as secrets, so `config` shows them
     as written (following the spec). Recommendation: ask the spec side
     to hide them too.
370. **In `settings`, a setting written as `${NAME}` shows the reference in
     `value`, not the value in effect**, so `.env` values (secret under
     S-2.12) never appear; `local.scan_dirs` shows only the folders in use
     (a `--scan-dir` added once, skipped ones left out; 13.2 review).
371. **For the owner:** paths set in `.env` for `RUNVIL_LLAMA_SERVER`,
     `HF_HOME` or `HF_HUB_CACHE` do appear in `settings` (S-2.17 asks for
     them; S-2.12 calls `.env` values secret). Recommendation: paths are
     fine to show; ask the spec side to say so.

## Sprint 13, milestone 13.3 (feature 26, part 26c: checks on extra options, `env` and chat templates)

372. **Checks on a model's extra options:** the 256-item and size limits
     count the items' UTF-8 bytes added together; option names in
     messages are shown as read (`_` read as `-`, `-np4` as `-np`); a part
     of a `-ts` value that isn't a number gets "`tensor_split` must be a
     list of numbers"; removing a whole model entry that has an `env` is
     allowed.
373. **The item right after a file option is always checked as its
     value in S-11.15 step 6, even when it starts with `-`** (as llama.cpp
     reads it), so a path hidden as `-a.gguf,\server\share\b.gguf` is
     still caught (13.3 review). Only step 6 reads it this way. **For the
     owner:** recommendation: tell the spec side so S-11.15 says it too.
374. **A chat template is checked for over-long chains before it is
     parsed** (13.3 review found small hostile templates that crash or stall
     the parser): too long a chain of operators, filters or `elif`s in one
     tag is refused with S-11.20's kind of message; limits set well above
     any real template. An empty `env` table counts as no `env`; a `break`
     or `continue` outside a loop is not caught (S-11.20).
375. **The template check reads minijinja's own token stream** (its
     `unstable_machinery` feature, same pinned 3.1.0, no new libraries)
     instead of a hand scanner, after the 13.3 re-checks found two ways
     past the scanner. Limits per tag: 500 operators, 4,000 tokens; at most
     256 `elif` branches open at once across all unclosed `if` (and
     `generation`) blocks. Any minijinja upgrade needs these tests and a
     fresh review.

## Sprint 13, milestone 13.4 (feature 26, part 26d: staging, review and revert)

376. **Staging details:** a blank `hf.cache_dir` sent back unchanged is
     not refused while `HF_HOME`/`HF_HUB_CACHE` decides it (only a value
     with text is); S-2.17's staged cache checks run only when the value
     changed; an empty secret removes the saved key; a staged settings file
     over 1 MiB is a problem in the 422 (decision 366). A saved key that
     must be entered again and comes back as `"***"` is kept, not refused.
377. **A key is kept by `"***"` only for the address it was given for**
     (13.4 review): compared with the staged address when an edit is
     staged; a connection with no address on file or staged has no key to
     keep. **A changed web-search `base_url` clears the saved Brave key**
     unless new key text comes with it (the endpoint rule). A literal
     `"***"` is never written into a file; a lone `gateway.secrets.toml.next`
     is stale and removed; a request that timed out stages nothing.
378. **For the owner:** a `${NAME}` reference can send a `.env` value to
     any address: any program holding the Gateway's key can stage a new
     connection at its own address with `api_key = "${OPENAI_API_KEY}"`
     (or the same in `headers`). The spec allows this, so it is not
     changed. Recommendation: ask the spec side to allow references only
     by hand edit, or clear them on a new or moved connection.
379. **Once an edit is staged, sending back the file's old address for a
     connection clears its key** (the literal reading of S-2.7's "current
     (staged or applied)"; 13.4 re-check). If the staged keys file is lost
     or doesn't pair, an applied key is kept only when the applied file's
     address also matches. An unchanged document sent back is staged as
     S-2.7 says (pending with no rows).

## Sprint 13, milestone 13.5 (feature 26, part 26e: applying, writing the files)

380. **Applying, until 26f:** the answer says `reloaded: false` and
     `restart_required: true` whenever something changed; the apply route
     is marked destructive in the API docs (it can remove saved keys); a
     missing key file doesn't block an apply (those keys then read "must
     be entered again", S-2.14); a revert during an apply cancels it
     before anything is written (503 `apply_cancelled`).
381. **Finishing an interrupted apply at start-up compares the saved keys
     too, not only `gateway.toml`** (S-2.9 compares the file only): a
     key-only edit leaves `gateway.toml` unchanged, so the literal rule
     would drop a staged key after a plain restart. A staged edit that
     changes nothing is cleared at the next start. The "undid an apply"
     log line appears only when `.previous` was found.
382. **An apply is refused if `gateway.toml` was edited by hand after the
     change was staged** (13.5 review: applying would otherwise overwrite
     the hand edit and its comments; E-1.22, S-2.1, S-2.7): the message
     says to revert and stage again. Easy to replace later by applying on
     top of the current file. Any file the apply or start-up recovery needs
     but can't read changes nothing (500 or a warning); a leftover
     `.previous` is never deleted blindly. **For the owner:** decision 381
     departs from S-2.9's wording; recommendation: ask the spec side to
     amend S-2.9.
383. **A staged edit carries a record of which `gateway.toml` it came
     from, in `gateway.toml.next.base`** (a file S-2.1's table doesn't
     list), written and deleted with the staged file. Edits staged before
     this build must be staged again before they can be applied.

## Sprint 13, milestone 13.6 (feature 26, part 26f: settings taking effect)

384. **What an apply answers:** `reloaded` is true when any applied change
     takes effect without a restart ("apply", "next request", "next
     load", "next download"); changes not yet live in this build
     (home-network listener, scan folders, Hugging Face cache, models
     folder, embedding model, Hugging Face token) answer
     `restart_required: true` and keep their running values;
     `reload_required` on a running model compares all of its entry's
     settings except the `default_*` list fields. The staged edit's record
     (decision 383) holds up to two pairs so a stop while staging never
     makes an older edit look hand-edited.
385. **A model removed by an apply answers new requests with 404
     `model_not_found` at once**; replies already running finish, then it
     unloads (S-10.27; 13.6 review). `kind`, `description`, `thinking`,
     `max_output`, `parallel_tool_calls` and `source` take effect at apply
     and never mark a model `reload_required` (S-11.1 says they are not
     load settings; S-2.26 doesn't say). The review, the settings view and
     the apply share one list of changes that still need a restart.
386. **Each staged change's record names which staged keys belong with
     it** (a digest, or none); a save whose keys don't match is refused
     ("the staged change is incomplete: revert and stage again"), so an
     older change can never be saved without its keys after a stop or a
     half-done revert (13.6 review).
387. **Changing a model's `source` marks a running model
     `reload_required`** (it keeps its old file until reloaded), though
     S-11.1 lists `source` as not a load setting; every sampling default,
     `sha256`, `vram_gb` and `dominion` take effect at apply; `images`
     stays a load setting. An older-format staged record still lets the
     dirty check answer, so Revert stays offered. **For the owner:**
     recommendation: ask the spec side to move `source` into the load
     settings in S-11.1.

## Sprint 13, milestone 13.7 (feature 3: the owner's answers 161 to 163)

388. **Card heading names follow GitHub's rule** (lower case, punctuation
     dropped, spaces to `-`, repeats get `-1`, `-2`), kept in the page's
     memory only; a link to a name with no heading does nothing. A header
     read that times out also loads with 32,768 tokens; model-info shows
     the same.
389. **What counts as this computer for the proxy rule:** `localhost`,
     `localhost.`, any `*.localhost` name, 127.x in any spelling, `[::1]`
     and an IPv4 loopback written as IPv6. Names that point here only
     through DNS or the hosts file still follow the proxy (LATER.md).
     The proxy's user and password are kept exactly, `%` included.

## Sprint 13, feature 37a (PLAN-37a.md)

390. **A save refused because `gateway.toml` was edited by hand since
     staging answers 409 `config_file_changed`, as E-1.3 says** (replacing
     13.5's 422 `config_changed_since_staging`, in part 37a-c).
391. **Revisions (37a-a):** 32 hex characters, from the contents of
     `gateway.toml`, its staged files and the saved-keys file (plus a
     value picked at each start unless E-1.1 says a revision must survive a
     restart); a hand edit changes it at once; staging the same content
     again does not. A problem no check can tie to a field gets pointer
     `""`. The change log keeps the last digest of `gateway.toml` to
     notice hand edits across restarts.
392. **The revision comes from the files' contents (plus a value picked
     at each start, as E-1.1 says) and nothing else** (decision 391
     kept; 13.8 review): staging identical content again doesn't move it.
     Every read takes the revision before the content, so a change landing
     between them makes the next save a 412. An `If-Match` list matches
     when any strong tag in it matches; an empty one counts as missing
     (428).
393. **Refusals list each problem (37a-b, E-1.5):** `error.errors` is
     added beside the existing fields; apply's problems all get pointer
     `""` (it takes no body); hints only on `"***"` with no saved key, a
     hand-edit-only setting, `set_by_environment` and `active_profile`;
     a hand-edit refusal lists one item per setting; the shared 401, 403
     and unknown-route 404/405 answers keep the plain shape.
394. **401 and 403 answers on the settings routes also list their problem
     in `error.errors`** (E-1.5 says "the other 4xx answers of section
     1"; replaces that part of decision 393); other routes' shared answers
     stay plain. With two entries of the same name, a problem points at
     the entry it is about (by its place in the list sent), and "used more
     than once" points at the repeat (13.9 review).
395. **Left as it is:** a `tools.web_search.default_freshness` value
     taken from `.env` can appear in a refusal's message (it is not a key;
     S-2.12 calls all `.env` values secret). Easy to hide later if wanted.
396. **Change set and dry runs (37a-c):** who staged each change is kept
     in the staged edit's record file (not a new file); it reads `null`
     for edits staged before this build; `?dry_run=` accepts only `true`
     or `false` (else 400); `file_changed_since_staged` is true when
     `gateway.toml` can't be read; a dry run never creates `secret.key`.

## Sprint 14, the owner's answers to sprint 13's list (2026-11-23)

397. **Keys in `[[endpoint]] headers` and a model's `env` show as `"***"`
     in `GET /admin/config`, the same as other keys** (the owner, answering
     369). Built in milestone 14.1. Also SPEC-QUESTIONS.md row 24.
398. **A `${NAME}` reference used as a key is allowed only in a hand edit
     of the settings file** (the owner, answering 378): a staged write may
     not add one or move one to a new place. Built in milestone 14.2. Also
     SPEC-QUESTIONS.md row 27.
399. **Decisions 371, 373, 381, 382 and 387 stay as built** (the owner);
     each goes to the spec side to confirm (SPEC-QUESTIONS.md rows 25, 26,
     28, 29 and 30).
400. **Feature 29a is built one provider type at a time, each part ending
     with a build the owner can try** (the owner, 2026-11-23): 29a-1
     OpenAI-style (with what every type shares), then 29a-2 Anthropic, then
     29a-3 Gemini. ROADMAP-ORDER.md updated.
401. **The Remote page (34a) comes right after 29a-1, before Anthropic and
     Gemini** (the owner, 2026-11-23), so providers are added through the
     page. The "changes not applied" bar's sketch is written early in
     sprint 14 for the owner's OK. Until 29a-2 and 29a-3 the page offers
     only OpenAI-style providers (conductor's choice: no choices that don't
     work yet). ROADMAP-ORDER.md updated.

## Sprint 14, milestone 14.1 (feature 26: keys in headers and env hidden)

402. **A header sent back as `"***"` for a connection whose address changed
     is dropped without a problem** (as `api_key`, decision 377); a 422
     problem only when nothing can be kept. **An `env` value's `"***"` is
     matched against the file on disk** (the file the `env` rule compares
     with), so a round trip counts as unchanged. Review rows show header and
     `env` values as `"***"` (a blank one as null) and are marked `secret`
     (S-2.8; 14.1 review).
403. **For the owner (14.1 review):** a new header value sent from the
     page or a program is written into `gateway.toml` as plain text, while
     a new `api_key` is saved encrypted (S-2.13 lists only `api_key`, the
     web-search key and the Hugging Face token). And the model server's own
     output (its log file, and the last lines quoted when a load fails) is
     never checked for keys; an `env` value would show if llama-server
     echoed it. Recommendation: send both to the spec side; build nothing
     now.
404. **Both questions of decision 403 go to the spec side** (the owner,
     2026-11-23; SPEC-QUESTIONS.md rows 31 and 32); nothing is built now.
405. **The "changes not applied" bar sketch is approved** (the owner,
     2026-11-23; `sketches/changes-not-applied-bar.html`), with its four
     choices as sketched: the bar at the top of every screen in the mock's
     orange with the count; Review opens a list under the bar; Revert asks
     in a small panel; the restart notice is amber with no close button.
406. **A staged write refuses a `${NAME}` reference in every setting, not
     only key fields** (the owner, 2026-11-23, answering the 14.2 review),
     unless the current settings (staged, else on disk) already hold the
     same reference in the same place (same item; same address for
     connections and web search). Messages never quote a resolved value
     (14.2 review). Built in 14.2; SPEC-QUESTIONS.md row 27 updated.
407. **A stale staged edit may restore a reference the owner removed by
     hand, to the same place** (the owner, 2026-11-23: accept as is;
     revert clears it).
408. **No context size box on the Remote page for now:** the size comes
     from the provider or the model sheet (the owner, 2026-11-23). An
     override box is on LATER.md. If the spec doesn't allow taking the
     size from the provider's own answer, 29a-1 asks the owner.
409. **Screens for named keys and the request monitor go on LATER.md**
     (the owner, 2026-11-23).
410. **The Stop button sketch (`sketches/stop-button.html`) is reviewed by
     the owner when feature 35 starts** (the owner, 2026-11-23).

## Sprint 14, milestone 14.2 (feature 26: references only by hand edit)

411. **What 14.2 settles (with the reviews):** in `api_key`, the Hugging
     Face token and the web-search key only a lone `${NAME}` is a reference
     (other text is saved encrypted and never resolved); in every other
     setting, header values included, any `${` counts. "Current" is the
     staged edit, else the file on disk (decision 379). In a list, a
     reference is kept only at the same position (so the page can't remove
     an earlier item before a hand-written reference). Changing an online
     model's `endpoints`, or the address of a connection it names, counts
     as moving its references. Messages put a variable's name back where
     its value would appear; guessing values through that is on LATER.md.
412. **The change log (37a-d plan, accepted by the conductor):** a hand
     edit's `by` is `{kind: "file", name: null, via: null}`; a stage entry
     lists the whole change set after the write, a revert the rows it
     dropped, an apply the rows it applied (nothing staged: nothing
     logged); no log yet means nothing to compare at start; on import a
     header `"***"` with no value here goes in `secrets_missing` and a
     model's `env` in `kept_from_disk`; a damaged log line is skipped, an
     unreadable log is 500; `GET /admin/config` and `config-dirty` check
     for hand edits only when no edit is running.
413. **An export shows a key saved from the page as `"***"`** (decision
     358), not left out as E-1.21 says, so importing an export back keeps
     the saved keys (14.3 review agrees). Added to SPEC-QUESTIONS.md row 23.
     The change log's file is also capped at 8 MiB (oldest entries trimmed
     first), besides E-1.19's 1,000 entries (conductor's choice).
414. **Settings sections (37a-e plan, accepted by the conductor):** a write
     answers the section's `GET` body plus the staged files; each
     setting's `staged` is the review's pending value (null: back to the
     default); while `RUST_LOG` decides the log level its `value` shows
     null (it may come from `.env`) and the same value sent back is
     accepted; a problem outside the section points at `""`.
415. **Settings sections, after the 14.4 review:** a `PUT` of `hf` or
     `tools.web_search` that leaves out the key removes the saved key, as
     the spec says (the page must send `"***"`); a log-level change staged
     before `RUST_LOG` was set is refused at every later section write
     until a revert, as `PUT /admin/config` already does; a size cap for a
     chatty log level is on LATER.md.
416. **A chat template tag may hold at most 200 arithmetic operators**
     (`+ - * / // ** % ~` and unary `-`), besides the 500-operator limit
     (decision 375): minijinja's parser slows with the square of such a
     chain, so the worst admitted template neared S-11.20's 3 seconds in a
     test build (KNOWN-PROBLEMS.md, 14.4's push). Real templates use about
     20. The 3-second limit is unchanged.
417. **Local model entries (37a-f plan, accepted by the conductor):** an
     entry removed by a staged edit is listed last with `pending:
     "removed"` and can still be read by name (writes to it: 404); a `name`
     in the body that differs from `?name=` is 400 (no renaming), as is
     `?name=` on a `POST`; a `PUT` that leaves out `env` keeps it (hand-edit
     only); a model counts as found on disk only on an exact name match and
     then gets S-2.7's three defaults unless sent, a missing `source`
     filled with `org/repo:QUANT` or the file's path (not for Ollama models
     or location codes); aliases matched by exact name, spaces trimmed;
     `DELETE` removes only the name from profiles and aliases, and the
     normal checks refuse anything left broken.
418. **Local model entries, the builder's choices and the 14.5 review:**
     an entry's `pending` compares with what runs, so an unapplied hand
     edit shows too; a list emptied by `DELETE` is dropped from the file,
     while a profile keeps an empty `models`; on `POST` a null counts as
     not sent for S-2.7's defaults; if the disk list can't be read on
     `POST` (failed or timed out), the answer is 500 `config_read_error`
     and nothing is staged; the 409 for a name used twice checks
     `[[local_model]]`, `[[model]]` and `[[stt_model]]` names exactly; a
     hand-written `local_model` that is not a list is refused, never
     replaced. Two spec-side questions: SPEC-QUESTIONS.md rows 33 and 34.
419. **Aliases and profiles (37a-g plan, accepted by the conductor):**
     `POST /admin/profiles` is this computer only, like
     `/admin/profiles/{name}`, while `GET /admin/profiles` stays open to
     any admitted peer (S-3.4); alias names in the path match with spaces
     trimmed and letter case ignored (S-9.12), and the 409 `alias_exists`
     checks aliases only; profile names match exactly (S-2.5); `DELETE`
     answers `removed: {alias}` or `removed: {profile}`; an entry removed
     by a staged edit can still be read with `pending: "removed"`, and
     writes to it are 404 (as 417). A shared engine for named lists
     (`settings/resources/named.rs`); moving local models onto it is a
     later tidy-up.
420. **Alias names after the 14.6 review:** a `PATCH` keeps the alias's
     name as written (no rename by letter case or spaces), and alias names
     ignore case only for plain letters A to Z (S-9.12), both in the admin
     routes and in the settings checks.

## Sprint 14: feature 25 (PLAN-25.md)

421. **Hugging Face token (feature 25 plan, accepted by the conductor):**
     five parts, 25a to 25e (the token route and a token used from the
     next request without a restart; the token check; the relay; reading
     again without a refused token; the load route's own token header),
     all behind the scenes. `GET /admin/hf/token` gives `source: null`
     with no token; S-17.34 stays not built (no load here asks Hugging
     Face when a copy is on the computer). The relay is built and tested
     inside the code, while `/health` stays `{"status":"ok"}` (D-107):
     S-17.30 and `hf_relay` wait for feature 14's full `/health`, so until
     then nothing in the page uses the relay.
422. **The Hugging Face token route, after the 14.7 review:** `"***"`
     sent back keeps the saved token, as in every settings route, but
     while `HF_TOKEN` decides any `PUT`, `"***"` included, is 422
     `set_by_environment` and stages nothing (S-17.8); start-up downloads
     read the token per model, so an apply counts from the next request
     (S-2.25). Two spec-side questions: SPEC-QUESTIONS.md rows 35 and 36.
423. **The token check (25b plan, accepted by the conductor):** remembered
     answers are kept in memory only, keyed by a hash of the token and the
     address; a `Retry-After` from Hugging Face counts only as whole
     seconds (a date counts as none); every check sent to Hugging Face
     counts toward the caller's three, even one with no answer, while
     waiting on another request's check or a remembered answer uses none;
     the caller is the peer's IP, port ignored; a body sent with the
     request is ignored.
424. **The token check, after the 14.8 review (replaces part of 423):**
     a check that never reaches Hugging Face (no connection, no answer)
     does not count toward the caller's three, as S-17.10's words say;
     every loopback address counts as one caller, so a program can't get
     past the limit by using 127.0.0.2 and so on; a remembered
     `rate_limited` answer gives the time still left. Whether "caller"
     should mean the key or the page's cookie rather than the address:
     SPEC-QUESTIONS.md row 37.
425. **Tools run with a time limit (14.8, after the nvidia-smi test hung
     once; KNOWN-PROBLEMS.md):** every limited tool (nvidia-smi,
     hipinfo/rocminfo, llama-server's `--version`, `--help` and device
     list, the cache questions) runs in a Windows job of its own; when its
     time is up the whole job is stopped and one grace period (2 to 5 s,
     counted from the stop) covers waiting for it and for its output.
     Nothing outside that job is ever stopped.
426. **The Hugging Face relay (25c plan, accepted by the conductor):** the
     tag is an HMAC of `[hf] base_url` (without a trailing `/`), keyed with
     32 random bytes made at each start, matched exactly; relayed answers
     also carry `nosniff`, `Content-Security-Policy: sandbox; default-src
     'none'`, `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer`,
     so a mirror's HTML or script can never run on the Gateway's address
     (a safety must-have, not a feature); every `<url>` in `Link` is
     rewritten, and with no `Host` the `Link` header is left out; an
     address built outside Hugging Face's own is refused with 400; the
     caller's body is never read or sent; answers stream with a per-read
     limit (30 s) and 30 s in all, as the other Hugging Face browsing calls.
427. **The relay, after the 14.9 review:** its 30-second total runs on
     the Gateway's side even when the caller stops reading; a `Link` part
     that can't be read is dropped (S-17.12: every part becomes a relay
     address); `Link` is built only from a well-formed `Host`, else left
     out. The 30-second total (426) stays; look at it again when feature
     14 lets the page use the relay.
428. **Reading again without a refused token (25d plan, accepted by the
     conductor):** S-17.6 is followed word for word (in a load, a repo
     question or a version list, later reads go without the token first,
     and only a 401 sends one read again with it; in a download, never
     again with it); a 401 counts only when that read carried the token
     (one from past a redirect off Hugging Face's address is not sent
     again); a download's "downloading without it" line is logged when it
     first reads without the token; the resend keeps S-17.6's own limits.
429. **The load route's own token header (25e plan, accepted by the
     conductor):** one shared choice of token (the caller's header, else
     the Gateway's own for the page's cookie, else none); a bad header is
     a 400 even when the model's files are already on the computer;
     S-18.4's advice text applies wherever S-18.4 says (the download routes
     too); S-17.6 and S-17.7 apply to a caller's token as written;
     `/models/load` (S-4.13) is not built yet, so S-10.30 stays partly
     built.
430. **Problem 5's three checks (29a-1 plan, accepted by the conductor,
     2026-11-24; changed by 439):** `n` is read on every chat right after
     the body, before the model is chosen (S-5.2, S-16.9), so a bad `n`
     with an unknown model is 400, not 404; `logprobs` and unknown content
     parts run on online chats now, and on local chats with feature 15,
     which reuses the same code.
431. **S-8.17's fields (29a-1 plan):** `cancel_token`, `conversation_id`,
     `client_thread_id` and `client_run_id` are removed from what a provider
     gets now (S-16.6); the request id itself waits for feature 18.
432. **Redirects from a provider (29a-1 plan):** followed by the Gateway, at
     most 20 (the Hugging Face rule, S-17.4); 307 and 308 keep the `POST`
     and its body, 301, 302 and 303 become a `GET` without one; once a
     redirect leaves the endpoint's place, the key and the endpoint's
     headers are not sent again for that request (S-16.12).
433. **The cloud sheet's schema (29a-1 plan):** a saved copy of
     `runvil-cloud-providers`' schema is kept in the repo with the commit it
     came from; where their pin points is decided at release (R-69).
434. **Hand edits (29a-1 plan):** a hand edit of `gateway.toml` takes effect
     at the next start, as for every hand edit; changes made through the
     routes take effect at apply (milestone 15.4).
435. **No new code area (conductor, 2026-11-24, as the owner said never
     wait):** the online code goes into existing areas: sending chats to
     providers under `chat` (`chat/online.rs`, `chat/online/checks.rs`),
     connections and online models under `settings` (`settings/online.rs`),
     the cloud sheet in whichever existing area fits best (15.3). A separate
     `online` area is on LATER.md as a question for the owner.
436. **Scope of 29a-1 (conductor, 2026-11-24):** S-16.33 to S-16.35 (the
     provider catalogue, prices, suggested models) and E-1.9, E-1.10 and
     E-1.14 (online model entries, more endpoint routes, `/admin/secrets`)
     move to 29a-2; they stay inside feature 29a.
437. **A hand-written `[[model]]` with no `thinking` or `context`
     (provisional, conductor, 2026-11-24; SPEC-QUESTIONS.md 38):** listed
     with `thinking: "never"`; with no `context`, listed without it (callers
     skip it).
438. **Smaller choices in 15.2 (the builder):** an empty `voices = []` on a
     chat model names no voices and is accepted (a file the old format wrote
     may carry it, C-12.3); an `[[endpoint]]` without `base_url` is not
     checked by S-16.24 (its chats fail to connect); a chat with no `model`
     still picks among local models only (S-4.1's online part waits); a
     `[[model]]` naming an `anthropic` or `gemini` connection answers 400
     `route_unsupported` after S-16.9's checks until 29a-2 and 29a-3; a
     provider's reply stream goes through the same relay as a model
     server's (keep-alive comments, error events in the contract's shape, a
     stream ending without `data: [DONE]` gets S-8.7's event).
439. **15.2 review fixes (conductor, 2026-11-24):** (1) a staged edit
     (`PUT /admin/config` and every staging route) refuses an
     `[[endpoint]] base_url` on this computer or the home network (S-16.24:
     `localhost`, `.localhost` and `.local` names, loopback, private,
     shared, unspecified, link-local and unique-local addresses) unless it
     is that connection's address already in `gateway.toml`, unchanged;
     the metadata checks already applied to staged edits. Done now, not in
     15.4. (2) A provider's redirect to an address S-16.24 forbids
     (metadata), or to one on this computer or the home network other
     than the server written by hand (same scheme, host and port), is
     refused with 502 `upstream_connect` and not followed. (3) A whole
     `n` too large to hold (`1e20`, `9223372036854775808`) is "must be
     at most 128". (4) A provider's or model server's own 401 passed on no
     longer carries the Gateway's `WWW-Authenticate: Bearer` (S-3.12).
     (5) `n` before the unknown-model 404, as the spec orders it (430
     changed). (6) `relay` moved out from under `serving`'s comment.
440. **The cloud sheet's copy and tests (15.3 plan, accepted by the
     conductor, 2026-11-24):** the copy is
     `<home>/.runvil/cloud-provider-models.json` (S-16.29). A test Gateway
     never downloads the real sheet: the harness always gives it
     `RUNVIL_MODELS_SHEET_URL` (an address on this computer, by default one
     nothing listens on) and refuses to start a Gateway whose variable is
     missing or off this computer, even with the real network allowed.
441. **Smaller choices in 15.3 (the builder):** the sheet's download has 10
     seconds to connect, 30 for each read and 120 in all, and follows up
     to 10 redirects itself (the release file is served from another host;
     the request is anonymous, so nothing can leak); the code is in the
     `download` area (`download/sheet.rs`, `download/sheet/types.rs`,
     `download/sheet/routes.rs`); `RUNVIL_MODELS_SHEET_URL` is read from the
     process's environment at start, and while it decides,
     `server.cloud_models_url` shows `value: null` like the log level;
     the routes sit under a new "Online providers" tag in the docs; the
     tests' stand-in for the sheet is the fake provider's chosen answers,
     not a new setting of the fake GitHub; the schema file is committed as
     `docs/sheet.schema.json` and rewritten by its test with
     `RUNVIL_BLESS_SHEET_SCHEMA=1`.
442. **15.3 review fixes (conductor, 2026-11-24):** (1) each redirect of
     the cloud sheet's download must be an `https://` address (E-1.23)
     passing the checks a provider's redirect passes (S-16.24, decision
     439); only a hop on the start address's own server (scheme, host and
     port, a local stand-in) may stay `http://`; at most 10 hops; a refused
     hop fails the download (`cloud_models_unavailable`, naming it). (2) One
     rule for when `RUNVIL_MODELS_SHEET_URL` counts as set, used by start-up,
     the download, `GET /admin/config` and staging: its value is text and
     not all spaces (trimmed); otherwise it is as if unset. (3) The route
     tests' Gateway keeps its sheet in a temporary folder it never makes,
     downloading from a local address nothing listens on. (4) Outside
     tests: a body over 4 MiB with no announced length is refused; two
     refreshes at once share one download.
443. **The name of a model added by the endpoint route (provisional,
     conductor, 2026-11-24; SPEC-QUESTIONS.md 39):** always
     `<id>/<upstream>` (S-16.27), served by that connection only; a model
     item giving its own `name` or `endpoints` is refused (400
     `malformed_request`, pointing at the key). A model already named so on
     that connection is skipped.
444. **The address order of `POST /admin/endpoints/{id}` (provisional,
     conductor, 2026-11-24; SPEC-QUESTIONS.md 40):** the body's `base_url`,
     else the built-in list's, else the connection's own, as S-16.27 step
     2 says, even when that changes a hand-written connection's address
     (which then needs its key again). S-16.32's endpoint part (the
     sheet's `openai_base_url` and `${NAME}` key) is the Settings page's
     (34a), sent to the route as `base_url` and `api_key`.
445. **Filling a model from the sheet (conductor, 2026-11-24):** the sheet's
     provider is the one named as the connection's `id`, its model the
     one whose `id` is the upstream name; with no sheet yet, only the
     defaults. The item's keys win over the sheet's, the sheet's over the
     defaults; `thinking = "never"` and the sheet's thinking and effort
     fields go only on chat models, and `adaptive_thinking`,
     `effort_levels` and `default_effort` only on models that can think
     (S-16.2 refuses them otherwise).
446. **The models a connection lists (conductor, 2026-11-24):** in `GET
     /admin/endpoints` and the connect's answer, the models whose first
     connection it is (the one that serves them, S-16.2), never speech
     models (S-16.3).
447. **Smaller choices in 15.4 (the builder):** the routes are in the
     `settings` area (`settings/resources/endpoints.rs` and its child
     files `keys.rs`, `models.rs`, `remove.rs`, `routes.rs`, `views.rs`),
     under the "Online providers" tag; `GET /admin/endpoints` takes its
     key `status` and `hint` from the settings in effect (the file's key,
     a `${NAME}` key resolved, else the saved one), and the connect's
     answer from the staged files and staged keys; a connect's body takes
     only `api_key`, `base_url` and `models` (any other field is 400); a
     staged refusal points at `/base_url`, `/api_key` or the model's item
     in `models`, else at the request as a whole; a disconnect's
     refusals point at the request as a whole; an apply hides the
     connections' keys from the log and swaps the connections and online
     models in at once (`reloaded: true`, no restart).
448. **15.4 review fixes (conductor, 2026-11-24):** (1) a model's keys from
     the sheet are added only where they fit what the item gave: its
     thinking and effort fields only on a chat model that can think (the
     item's `kind` and `thinking` count), `default_effort` only with the
     sheet's own `effort_levels`, `max_output` only within the context;
     the item's keys always win (decision 445). (2) A connection's key
     reads as chats find it: a blank or unresolved value in the file falls
     through to the saved key, in `GET /admin/endpoints` and in the
     connect's "an API key is needed" check. (3) The hand-written address
     counts as unchanged with or without a trailing `/`. (4) `"***"` sent
     as `api_key` is no new key: it keeps the current one, so with a new
     address it is "changing the address … enter the key again", and on a
     new connection "an API key is needed".

449. **The owner's answers to sprint 15's questions (2026-11-24):** keep
   437 and 443 as built (no longer provisional). Replace 444: in
   `POST /admin/endpoints/{id}`, an existing connection keeps its own
   address when the body sends no `base_url` (so no new key is asked for);
   the code changes first thing in sprint 16, before 34a (SPEC-QUESTIONS.md
   row 40). Keep the code layout as it is (decision 435): no separate
   `online` area.

450. **An entry with no address of its own (16.2, the conductor,
   2026-11-25):** decision 449's order (the body's address, else the
   connection's own, else the built-in list's) treats an `[[endpoint]]`
   written with no `base_url` as having none of its own, so it takes the
   list's address as it did before. Found by 16.2's review; keeps the old
   behaviour for that case and adds nothing new.

451-459. **Feature 34a's plan decisions (16.3, the conductor, 2026-11-25):**
   as written in PLAN-34a.md, accepted for building. 451's two choices
   (Anthropic hidden, Gemini offered at its OpenAI-style address) are one
   constant each in `web/src/services/providers.ts`, set to the plan's
   recommendations until the owner answers PLAN-34a.md's questions 2 and 3.
   Small refinements made while building 16.3 (providers in the sheet's
   order; "connected" follows a waiting change; context shown in
   thousands; singular words) are noted in PLAN-34a.md's "Done" note.

477. **The owner's answers of 2026-11-26 (sprint 16):** PLAN-34a.md
   questions 1 to 6 as recommended (build the Remote sketch as drawn;
   Anthropic hidden until 29a-2; Gemini offered at its OpenAI-style
   address; Endpoints only, the other Settings sections with 35; a typed
   key only), except question 4: **providers show their real logos**, each
   from an allowed source (the company's official brand page, or an icon
   collection under an allowed license such as CC0), used as the company's
   brand guidelines say, each recorded for the legal check (R-94) and in
   SPEC-QUESTIONS.md; a provider with no logo from an allowed source keeps
   the two-letter mark, and the owner is told. This answers PLAN.md
   question 9. The Revert-after-a-change words: "The settings changed since
   you opened this. Look over the changes and choose Revert again."
   PLAN-29a-2.md questions 1 to 3 as recommended (Anthropic added at its
   own address in its own format; E-1.14 refuses a `${NAME}` reference;
   S-16.33 to S-16.35 wait for the spec side), and a user's empty message
   is left out of an Anthropic chat (the spec says to keep it). Each spec
   difference is a row in SPEC-QUESTIONS.md. R-94 is in the spec, which
   sessions never edit: the logos are listed in LEGAL-LIST.md for the spec
   side to copy into R-94. 12.10's tray try and the Stop button sketch stay
   open for later.

478. **Provider logos (the conductor, 2026-11-26, following decision
   477):** real logos for OpenAI, OpenRouter, Mistral AI, ElevenLabs,
   Deepgram, Soniox and Baidu (web/src/icons/providers/README.md, sources
   and rules; LEGAL-LIST.md rows 1 to 7). Every other provider keeps the
   two-letter mark: Anthropic, Gemini, Groq, DeepSeek, Moonshot, NVIDIA,
   MiniMax, Meta, Cohere, Azure Speech, Azure AI Foundry, Amazon Bedrock
   and Qwen, because their terms forbid this use or ask for consent; xAI,
   StepFun and Leonardo, because no allowed source was settled. Each logo
   sits on the tile its guidelines need: OpenAI's black logo (no white
   version allowed) and Baidu's blue on a light tile, the white logos on
   the mock's dark tile; no logo is recoloured, stretched or framed.
   Mistral's "partners and collaborators" wording and Baidu's missing
   guidelines are for the legal check.

479. **The page's menu and structure (the owner's decision, 2026-11-26):**
   the left menu is Local, Remote, Profiles, Logs, Settings, top to bottom.
   Local holds the model list, model details, Add a model (Discover) and
   Model folders; Remote holds providers and endpoints together (custom
   ones too) with their models; Profiles (35) and Logs (28, with links from
   error messages to the relevant log) are their own items; Settings holds
   System, Engines (llama.cpp now, others with 33), Secrets, Security,
   Gateway (Stop button, Launch at Login) and a new API section (the admin
   API's docs made from the code; a sketch first). Now: Endpoints go on
   Remote (16.8, after a quick updated sketch), and the llama.cpp section
   becomes Engines (16.14). Recorded in ROADMAP-ORDER.md, ROADMAP-MENU.md
   (features 22, 28, 33, 34, 35, 38), PLAN-34a.md,
   sketches/MISSING-FROM-MOCK.md and SPEC-QUESTIONS.md row 46.

480. **The Remote sketch, version 2 (the owner, 2026-11-26):** approved,
   with the sketch's own small choices (rail icons ☁, ☺ and ☰;
   "Refreshing…"; the Remove question's words; "No connections yet.";
   connections as heading rows in Remote's list with their models under
   them; one "＋ Add a model" button that also adds connections). It
   follows decision 479 (endpoints on Remote; Engines). The sketch still
   draws two-letter marks; the page uses decision 478's logos. Adding a
   connection by its own address (a local server, a proxy) waits for
   feature 30 (S-20.43, 34b).

481. **The logo code in the page's shared core folder (the owner's OK,
   2026-11-26):** the logo rules and the mark drawing moved from
   `web/src/screens/providers/` to `web/src/core/logos.ts` and
   `core/mark.ts`, since the Remote page needs them too and one screen
   never imports another (16.6).

482. **Gemini later (the owner, 2026-11-26):** 29a-3 (Gemini with its own
   translation) moves to "everything else", built in a Fable sprint;
   Gemini stays reachable through its OpenAI-style connection (decision
   451). After the Remote page (16.5 to 16.8), the Engines rename (16.14)
   and Anthropic's remaining parts (16.11 to 16.13), the next feature is
   web search (31). ROADMAP-ORDER.md updated.

484. **Opus work first, then Fable work (the owner, 2026-11-26):** Opus
   runs around the clock until its weekly limit runs out, then Fable
   sprints. ROADMAP-ORDER.md's new order: Opus work (the Remote page, the
   Engines rename, Anthropic's rest, 31, 38b, the Model folders screen, the
   swap installer, 10, 12, 14, 35, 27, 28, 39, 42), then Fable work (29a-3,
   11, 13, 15, 17, 18, 19, 20, 32, 33). Kept in the Fable group because they
   need Fable work first: 21 and 23 (need 11), 24 (needs 23), 16 (needs
   15), 30 with 34b (needs 18), 36 (needs 21), 40 and 41 (need most
   features).

483. **The key box is a masked text box (the conductor, 2026-11-26,
   following the owner's sign-in rule):** S-20.20's "hidden-text box" is a
   plain text box with masked characters and autocomplete off; the page
   has no password-type field anywhere, because one can wake Chrome's
   password manager and its Windows blank-password check
   (KNOWN-PROBLEMS.md, the sprint-4 lockout). A browser test checks there
   is none.

485. **The owner's answers to the spec review's questions (16.16,
   2026-11-26; SPEC-UPDATE-2026-11-26.md section 4):** (1) spec D-142 is
   accepted: Workshop's File > Exit and "Quit Runvil and Gateway" ask the
   Gateway to stop; every other way of closing Workshop leaves it running;
   CLAUDE.md's principle reworded. (2) After a serving error the Gateway
   stays in the tray but lets go of its lock, so Workshop can start a fresh
   Gateway, as spec D-135 says (this replaces the owner's earlier "B").
   (3) `${NAME}` references stay refused in every setting changed through
   the page or the admin routes (decision 406), stricter than the spec's
   key fields and headers: SPEC-QUESTIONS.md row 48. (4) For dictation, the
   owner is asked before reading any file outside the R-95 paths (as
   CLAUDE.md says).

486. **The owner's answers to two questions from 16.21 and 16.24
   (2026-11-26):** (1) A key typed into a key box is saved encrypted and
   sent exactly as typed, `$$` included; only text in gateway.toml reads
   `$$` as one dollar sign (SPEC-QUESTIONS.md row 49). (2) After a serving
   error, the stopped Gateway waits up to 10 minutes for a llama.cpp
   install, update or switch still running before it lets go of its lock
   (16.24, as built).

512. **The owner's answers of 2026-11-26 (evening):** yes to every
   recommendation. (1) Brave is never asked for more than 20 results
   (SPEC-QUESTIONS.md row 50). (2) Helpers may read Brave Search API's
   public documentation pages the spec links, only for field names
   (CLAUDE.md). (3) The Settings > API sketch is approved: the same view at
   /docs; inside Workshop's panel it says to open Settings from the tray;
   it stands in for the spec's "API reference" link in About; the two
   download links go to LATER.md. (4) The Model folders v2 sketch is
   approved: a "Model folders" button beside "+ Add a model" with its own
   screen; the orange bar and "Not applied yet". (5) The swap installer
   (PLAN-SWAP-INSTALLER.md) is approved as proposed: a new top-level area
   crates/swap-installer; `Swap-In-New-Gateway.exe`; it may read (never
   write) the one registry value Workshop's installer writes; it offers a
   backup of .runvil without models; it only asks the user to quit, never
   stops a program; the two .cmd files retire after the owner has tried
   it; Windows message boxes; not signed for now. (6) llama.cpp's
   `--alias` gets the public name (S-9.9; SPEC-QUESTIONS.md row 51).
   (7) Files added while the Gateway runs are matched after the library's
   next look; feature 10 in five milestones. (8) Leaving empty text parts
   out of an Anthropic chat goes to LATER.md. (9) A web search `base_url`
   with plain `http://` is refused unless it is on this computer, so the
   Brave key never travels unencrypted (SPEC-QUESTIONS.md row 52).

531. **The owner's answers of 2026-11-27 (morning):** (1) a model folder
   not checked within 5 seconds shows "Slow" (16.48, S-19.41). (2) Helpers
   may read Brave's one documentation page describing each web result's
   fields, only for the age and site-name field names (CLAUDE.md). (3) The
   Gateway asks Brave for snippets (`extra_snippets=true`; SPEC-QUESTIONS.md
   row 55). (4) The swap installer never deletes or overwrites a backup; an
   older backup is kept under a dated name (16.30, as built). (5) The swap
   installer only accepts a folder that also holds `runvil-workshop.exe`
   (16.30, as built).

532. **Settings > API: "Expand all" and "Collapse all" (the owner, 2026-11-27,
   no sketch needed):** two buttons beside the filter box, on both the Routes
   and Settings reference tabs, fitted to the current look. The Settings
   reference's section cards become collapsible like the route groups for
   this (replacing 16.42's "cards cannot be opened or closed"). Built with the
   next milestone that touches the page (16.48).

533. **API becomes its own menu item (the owner, 2026-11-27):** the left
   menu is Local, Remote, Profiles, Logs, API, Settings. What 16.41 to 16.43
   built as Settings > API moves out of Settings into the API item, with the
   next milestone that touches the page (16.48); `/docs` keeps working.
   Recorded in ROADMAP-ORDER.md; SPEC-QUESTIONS.md row 56 for the spec side.

534. **One unsafe function for the installer's message box (the owner,
   2026-11-27):** allowed, limited to the single `MessageBoxW` call in
   `crates/swap-installer/src/window/show.rs` (release builds only), with a
   written reason (`#[expect(unsafe_code, reason)]` and a SAFETY comment),
   checked in review (16.31's review found it correct). That one file is on
   xtask's unsafe allowlist; nothing else.

535. **Priority change (the owner, 2026-11-27):** the swap installer can
   wait: 16.30 and 16.31 are done and pushed; the rest (16.32) moves after
   the rest of the Opus work (ROADMAP-ORDER.md item 16). Next, in order:
   16.48 (API as its own menu item, with "Expand all"/"Collapse all" and the
   Model folders' "Slow" after 5 s), then Try it (sketch first, the owner's
   OK before building), then the two web search leftovers (16.49), then the
   rest of the Opus work (items 9 to 15).

536. **Order change (the owner, 2026-11-27): the visible parts of the page
   first.** 1) API as its own menu item (16.48); 2) Try it; 3) Logs with the
   request monitor (28); 4) Profiles as its own menu item, split out of
   feature 35 (the Secrets, Security and Gateway screens stay in 35, later);
   then the two web search leftovers (16.49), security extras (27), and the
   rest of the Opus work as planned. The Logs and Profiles sketches are drawn
   early so the owner can review them in time. ROADMAP-ORDER.md updated.
   Dependencies: 28 needs nothing later; Profiles' "Before" items (4, 5, 26)
   are done, but its speech-model part waits for 32 (Fable work).

537. **The Try it sketch is approved (the owner, 2026-11-27),**
   sketches/api-try-it.html, with all seven recommendations: (1) the first
   version offers reading requests (GET) only; changing requests come next,
   each with "Are you sure?"; (2) no Try it for POST /shutdown, and a red
   "Are you sure?" for apply, unload, clearing caches and removing model
   files; (3) no Try it for routes whose body or header is a key, and key
   headers left out; (4) the answer shows only content type, size and ETag
   among the headers; (5) no Try it for endless answers (GET
   /admin/progress), and chats are sent whole (not streamed); (6) POSTs that
   change no settings (chat, web search, token check) come in the second
   version with a lighter warning that an online provider may charge;
   (7) Try it on /docs too.

538. **The Logs and Profiles sketches are approved (the owner, 2026-11-27),**
   with their recommendations. Logs (sketches/logs.html): a filter box by
   level or words goes to the later list; the Requests list shows the first
   line of each prompt; failed loads link to that model's log, a failed start
   or Apply to the Gateway's log, other errors to none; the address is
   `#/logs` (SPEC-QUESTIONS row 46). Profiles (sketches/profiles.html):
   profiles waiting for Apply are shown with Activate greyed until applied;
   Remove sits inside Edit and asks first; renaming or removing the profile
   the Gateway starts with only warns; a profile keeps its model order, new
   ticks go last; speech models wait for feature 32.

539. **The API page's code moves to screens (the owner, 2026-11-27):** with
   API as its own menu item (decision 533), `web/src/parts/api/` moves to
   `web/src/screens/api/` (only screens sit in the rail); approved as a move
   between code areas (CLAUDE.md). 16.48.
