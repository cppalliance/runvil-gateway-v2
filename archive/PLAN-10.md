# Plan for feature 10: Model names and the model list, the rest

Sprint 16, milestones 16.33 to 16.37 (draft by the plan helper, 2026-11-26;
not yet accepted). Numbered after the swap installer's 16.30 to 16.32. All
behind the scenes: no screen, no sketch. Spec read at gateway-spec
`0441649`. The part that old settings files need (the list fields of a
`[[local_model]]` entry) was built in sprint 12 ("What old settings need").

## In short (for you)

Today a program must name a model exactly as the Gateway knows it, and the
model list shows only `[[local_model]]` entries and models loaded from
disk, under their full names. Feature 10 makes names work the way the spec
says:

- **Aliases:** `[[alias]]` entries in gateway.toml (extra names for
  models, already checked and changeable through the admin routes) start
  working: a chat naming an alias reaches its model, and the alias shows in
  Workshop's model list.
- **Forgiving names** for programs holding the key (Workshop always does):
  letter case does not matter, and a name without its quant
  (`unsloth/Qwen3-8B-GGUF`) picks the preferred quant on the computer;
  a quant that isn't downloaded gets a clear "available quants: …" answer.
- **Short names in the list:** a model loaded from a file shows its short
  public name (`Qwen3-8B-Q4_K_M`), never its full path; a Hugging Face model
  also appears under its plain repo name (`org/repo`).
- **More in the list:** whether a model is an embedding model (read from
  its file), its quant and its own context length.
- **Three new answers:** one model from the list (`GET /v1/models/{id}`), a
  model's built-in chat template, and "tell me about this Hugging Face
  repo" for a repo that is not on the computer.

Nothing new on the page, so no sketch is needed. One question needs you
first (question 1); the others have a safe recommendation.

## Already built (no work)

- **The list** (`llama/models/list.rs`): ready models with a known
  context, in order, one entry per name; each `[[local_model]]` entry's
  `kind`, `description`, `parallel_tool_calls`, `max_output`,
  `default_temperature`; `thinking`; the extra fields dropped above 48 KiB
  and the once-per-start warning above 64 KiB (S-9.5); online models after
  the local ones (S-9.3, 29a-1).
- **Names of local models** (S-9.8) and **public names** (S-9.9's rule,
  `library/hide.rs`), used today only by `GET /admin/model-info` and the
  load, unload and load-progress routes, which match the exact name, a
  location code, then the public name with the loaded model first
  (`library/target.rs`).
- **The aliases' settings:** every check of S-9.12 at start-up and on a
  staged edit (`settings/rules.rs`), the alias routes (E-1.11, 37a), and
  removing a model taking its name out of aliases and profiles.
- **Quant labels and the preferred quant** (S-9.14, `download/label.rs`),
  the library's `quant` per row.
- **What a model's file says** (S-9.16, `library/gguf.rs`, `facts.rs`):
  header reading, embedding rules, quant from file type, native context,
  remembered while the file is unchanged.
- **Model details** (`GET /admin/model-info`, S-9.17) for local models,
  without aliases.
- **The library** (`GET /admin/library`, S-9.7) and the Local page.
- **Chat** (`chat.rs` `choose`): exact name only; no `model` uses the only
  model, else the only running one.
- No new library is expected.

## What is in your mock, in a sketch, or needs a new sketch

Nothing. The spec gives aliases no screen (they are set in gateway.toml or
through the admin routes), and the Local page already shows what S-20.9
and S-20.10 ask. An aliases screen goes on the later list.

## Scope by spec ID

- **The list:** S-9.1 (the order: entries, then other local models in the
  library's order; a trailing `/`; the 500 `blocking_task_failed` instead
  of an empty body), S-9.2 (`id` as the public name; `kind` `embedding` by
  S-9.16's file rules; `quant`, `native_context`), S-9.4 (alias entries
  with `alias_for`; the unique-`id` rule across names, public names and
  aliases), S-9.22 (the bare `org/repo` entry), S-6.21's part (an embedding
  model found by its file says `never`), S-9.16's "use by the model list".
- **Names in requests:** S-9.9 (the model server started with
  `--alias <public name>`, question 1; public names in requests), S-9.10
  (steps 1 to 5, the log line saying which model a name matched, the alias
  pointing at nothing), S-9.11 (each row for the routes that exist: chat,
  `GET /v1/models/{id}`, the load, unload and load-progress routes, model
  details, model chat template; other rows come with their routes), S-9.12
  (aliases in effect, taking effect at apply), S-9.13 (forgiving names and
  "quant missing"), S-9.14 (labels for every library model, as forgiving
  names need), S-9.15, S-4.1 (section 9's matching on chat; a known model
  found on disk that is not loaded gets S-10.3's 503, not 404; the
  "missing `model`" rule counting every model a request could name).
- **New answers:** S-9.6 (`GET /v1/models/{id}`, its two 404s; S-1.18's
  and S-3.2's parts for it), S-9.19 (`GET /admin/model-chat-template`),
  S-9.18 (model details for a Hugging Face repo not on the computer, with
  S-17.5's token rule; S-3.8's, S-17.3's, S-17.5's, S-17.6's and S-17.7's
  parts for it), S-9.17's alias part.
- **Load routes:** forgiving names for S-10.5, S-10.8 and S-10.22 (key or
  cookie).
- **Workshop and the Harness client:** C-5.2 checked with alias and bare
  repo entries in the list (the Harness client accepts the list, one entry
  per `id`).
- **Required in every feature (R-7, D-108):** the cross-site check on each
  new route (S-3.18, tested); no settings file is written (aliases are
  already staged and saved by 37a, S-2.33); the time limits: S-9.18's
  15-second limit on Hugging Face's model API and the file list's own
  limits (S-17: 15 seconds to connect, 60 per read), and the library's
  existing wait for a hung disk on the chat template read.
- **Docs (38a):** the new routes' descriptions and examples
  (`cargo xtask docs`), the page's generated types.

**Not in 10** (their lines stay in not-yet-built.txt): "would it load"
(S-9.20, S-9.21: feature 11, as the menu says); LM Studio's
`publisher/model` names (S-9.23: feature 22's); `max_context` (needs the
fitting plan, feature 13); `images` true (feature 19); live-transcription
entries (S-9.1, S-9.3, C-5.1: feature 32); `recommended_sampling`
(feature 16); `load_settings` beyond the context (features 11 and 12);
loading the model a request names (S-10.2, feature 11) and downloads on
request (S-18, feature 23); the name rows of routes not built yet
(S-9.11: features 14, 15, 21, 18); the remembered download folders
(S-9.7, feature 23).

## The milestones, in build order

Each is one helper, test-first (tests named by spec ID, for example
`s9_13_a_missing_quant_lists_the_available_ones`), with inside tests and,
where the behaviour is visible from outside, outside tests in
`gateway-conformance` using the fake model server and the fake Hugging
Face only. No browser tests (no page change). Five milestones, against
the menu's "large (3)": smaller pieces, each reviewed.

Code placement (decision 504): no new code area.

### 16.33, feature 10 (a): the list
- `id` is the public name for a model named by its location; the model
  server is started with `--alias <public name>` and chat's body gets that
  name (question 1); `/admin/status`'s `models` follows the list.
- The order: `[[local_model]]` entries in the file's order, then the other
  local models in the library's order.
- `kind` `embedding` by S-9.16's file rules, `quant` and `native_context`,
  all read when the model loads and kept with it (decision 506); S-6.21's
  `never` for such a model.
- `GET /v1/models/` answers like `GET /v1/models`; a list that cannot be
  built is 500 `blocking_task_failed`, never an empty body (decision 507).

### 16.34, feature 10 (b): aliases and the name matcher
- The aliases in effect, read at start-up and at each apply (S-9.12).
- One matcher for S-9.10's steps 1 to 4, with S-9.11's table saying which
  forms each route takes, used by chat, the load, unload and load-progress
  routes and model details; it matches against the models the Gateway
  already knows, reading nothing from disk (decision 505).
- Chat: an alias or public name reaches its model; the model server gets
  the model's server name; the log says which model the name matched; an
  alias whose model matches nothing is 404 naming that model; a model
  found on disk that is known but not loaded gets S-10.3's 503; a missing
  `model` counts every model a request could name (S-4.1).
- Alias entries in the list (S-9.4) with `alias_for`; one entry per `id`
  (a model's own name wins over a public name; an alias wins over a public
  name).

### 16.35, feature 10 (c): forgiving names
- S-9.13's keys (a model's own, its repo's, its folder's) and lookup, with
  S-9.14's labels for every library model and the preferred member.
- Step 5 for requests with the key or the cookie only: chat and the load,
  unload and load-progress routes; never for keyless callers.
- "Quant missing": 404 with the available quants (decision 508).
- Outside tests: letter case, a missing quant, a `:latest` tag, a wrong
  quant, a keyless request getting 404.

### 16.36, feature 10 (d): one model, the bare repo entry, the chat template
- `GET /v1/models/{id}` (S-9.6): `{id}` may hold `/`; exact name, alias or
  public name; the list's own entry; the two 404s; keyless from this
  computer (S-3.2); a trailing `/` after the id dropped (decision 509).
- The bare `org/repo` entry (S-9.22), placed right after its quant's entry
  (decision 510), accepted in requests as public names are.
- `GET /admin/model-chat-template` (S-9.19): the file header's template,
  `null` when missing, over 512 KiB, or not a local model; 400s for a
  missing `model` and an online model; reachable with the key from any
  computer the listener admits (S-3.4).
- The Harness client test: the list with aliases and a bare repo entry is
  accepted (C-5.2).

### 16.37, feature 10 (e): asking about a Hugging Face repo, and the build to try
- `GET /admin/model-info` for a repo-shaped name that is no local model
  (S-9.18): the repo's file list (S-17, the existing listing) for `gguf`
  and `vision`; Hugging Face's model API, 15 seconds at most, for
  `embedding`; any failure reads as `false`; S-17.5's token rule (the
  caller's header, else the owner's token only with the cookie, else none);
  both lookups run side by side (decision 511). Tested with the fake
  Hugging Face only, including a slow one and the token sent or not.
- Model details by alias (S-9.17's alias part).
- not-yet-built.txt: S-9.4, S-9.6, S-9.12, S-9.13, S-9.15, S-9.18, S-9.19,
  S-9.22 go if fully built; the S-9.1, S-9.2, S-9.9, S-9.10, S-9.11,
  S-9.14, S-9.16, S-9.17, S-4.1, S-6.21, S-1.18, S-3.2, S-3.8, S-10.5,
  S-10.8, S-10.22 and S-17.x lines keep only what other features owe.
- The release build for you to try.

## Proposed decisions (numbered after the swap installer's 497 to 503)

504. **No new code area:** the matcher goes in `library` (beside
     `target.rs`, which already matches names for the load routes, as a
     new `library/names.rs`), the aliases in effect in `settings`, the list
     stays in `llama/models/list.rs`, the new routes beside their
     neighbours.
505. **Requests match against the models the Gateway already knows,** as
     the library last found them; no folder is scanned for a request
     (S-9.10: "Nothing is read from disk to match a name"). A model file
     added while the Gateway runs is matched once the library next looks
     (start-up, the Local page, a download or a removal). The load routes
     keep their own fresh look, as built in 22.
506. **The list's file facts are read when the model loads** (embedding,
     quant, native context) and kept with the loaded model, so the list
     never reads a file (S-9.1).
507. **A list that cannot be built is 500 `blocking_task_failed`,**
     `listing models failed: <reason>`, replacing today's quiet empty body.
508. **"Quant missing" comes right after the body is read on chat,** since
     section 5's earlier checks are not built yet; it moves after them when
     feature 15 builds them (S-9.13 says it comes "only when no earlier
     check answers first").
509. **`/v1/models/` (nothing after the slash) is the whole list;** one
     trailing `/` after an id is dropped before matching.
510. **The bare `org/repo` entry sits right after its quant's entry;** the
     spec gives no place. Easy to change.
511. **S-9.18's two lookups run side by side,** each with its own limit (the
     file list's 15 seconds to connect and 60 per read; the model API's 15
     seconds in all), and at most 8 MiB of each answer is read; more reads
     as `false`. Easy to change.

## Questions for the owner

1. **Which name the model server is started with.** S-1.7 says
   `--alias <model name>`; S-9.9 says `--alias <public name>`. They differ
   only for a model loaded from a file found on disk, whose name is its
   full path. Today the Gateway uses the full path, so a chat reply's
   `model` field can carry the path to any caller, keyless ones included,
   which S-3.9 tries to avoid. Options: (a) the public name, as S-9.9 says;
   (b) the full name, as S-1.7 says. Recommend: (a), and a new
   SPEC-QUESTIONS.md row so the spec side makes S-1.7 match.
2. **Models put on disk while the Gateway runs** become reachable by name
   only once the library next looks (decision 505), because the spec says a
   name is matched without reading the disk. Recommend: accept; a
   background look every few minutes goes on the later list.
3. **Feature 10 in five milestones** instead of the menu's three: the same
   work, in smaller pieces so each review is short. Recommend: accept.

## Things to watch (nothing to build; the spec settles them)

- **Workshop's model picker will show more rows:** an alias appears as its
  own row, and a Hugging Face model appears twice (`org/repo:Q4_K_M` and
  `org/repo`). This is what S-9.4 and S-9.22 ask.
- **A model loaded from a file now shows its short name** in Workshop
  instead of its path; two files with the same short name show once (the
  loaded one wins).
- **`org/repo` on model details** for a repo whose quants are on the
  computer but not loaded is asked of Hugging Face (S-9.18 runs when no
  local model matches; forgiving names are not used on that route).
- **Forgiving names never reach online models,** and keyless callers never
  get them: a keyless program must use exact names, aliases or public
  names.
- **The embedding word lists and the quant ranking** carry the spec's
  "only source is Studio" flag for the later legal check (already built
  in 22).
- **The list stays small:** each alias and bare repo entry adds about
  300 bytes; the 48 KiB and 64 KiB rules (S-9.5) already cover it.

## Later list (proposed for LATER.md)

- An aliases screen on the page (the spec has none).
- A background look for model files added while the Gateway runs.
- Forgiving names on model details and on keyless requests (the spec says
  no).

## How you try it (after 16.37)

**Before you start:** quit the Runvil tray icon, then swap in the new
Gateway (the swap installer, or `SWAP-IN-NEW-GATEWAY.cmd` until it is
ready).

**A second name for a model (an alias):**
1. Copy `%USERPROFILE%\.runvil\gateway.toml` to your desktop as a safe copy.
2. Open the original in Notepad and add these three lines at the end. Put
   your model's exact name in place of `unsloth/Qwen3-8B-GGUF:Q4_K_M`
   (the Local page shows it):
   ```
   [[alias]]
   name = "my-model"
   model = "unsloth/Qwen3-8B-GGUF:Q4_K_M"
   ```
   Save and close.
3. Start Workshop and load the model. The model list now has `my-model`
   beside it. Pick `my-model` and chat as usual: you get the same model.
4. To undo, put your safe copy back.

**Short names:** a model you loaded from a file now shows in Workshop by its
short name (for example `Qwen3-8B-Q4_K_M`), not its full folder path. A
model you downloaded also shows a second time under its plain name, without
the quant (`unsloth/Qwen3-8B-GGUF`).

**Asking about a model you have not downloaded:**
1. Open the Gateway's Settings page in your browser, as usual.
2. In the address bar, keep everything up to and including the port number,
   then type after it
   `/admin/model-info?model=unsloth/Qwen3-8B-GGUF:Q4_K_M` (any Hugging Face
   model you have not downloaded) and press Enter.
3. The page shows a short block of text. `"gguf": true` means the Gateway
   can run that model; `"vision": true` means it can look at pictures;
   `"embedding": true` means it is a model for searching text, not for
   chat. Nothing is downloaded. If you are offline, all three say `false`.

## Done: 10 part a (milestone 16.33)

What the Gateway now does:
- `GET /v1/models` lists a model loaded from a file found on disk by its
  short public name (`Hand-Q4_K_M`), never its path, keyless callers
  included; `/admin/status`'s `models` follows the list.
- Local models come in the library's order: the `[[local_model]]` entries
  in the file's order, then the other local models (read from memory, never
  the disk).
- One entry per `id`: a file's public name that another model has as its
  own name (a local model, even one not loaded, or an online model) is
  left out; of several files with one public name, the loaded one first in
  the library's order stays.
- Each local entry gains `quant` and `native_context` when known (left out
  above 48 KiB, S-9.5), and a model without a `kind` key that its file
  shows to be an embedding model is listed `kind: "embedding"`,
  `thinking: "never"`, `parallel_tool_calls: false`. These are read once,
  when the model loads (decision 506), and kept across an apply.
- `GET /v1/models/` answers the same list; a list that cannot be built is
  500 `blocking_task_failed`, `listing models failed: <reason>`, never an
  empty body.
- So Workshop keeps working with those names, chat now also reaches a model
  by the public name the list shows (S-9.10 step 4, against the models the
  Gateway already knows; the model server still gets the model's own name,
  and the log says which model the name matched).
- `--alias` is unchanged (owner question B1 is still open): the model
  server still gets the full name, so a chat reply's `model` can still
  carry a file's path.
- After review: chat's own errors (not loaded, loading, failed, cannot
  reach the model server, mid-stream) name a file found on disk by its
  public name and show no path; `/admin/status`'s `loading_models` gives
  public names (S-10.24); a model downloaded or found in the Hugging Face
  cache lists the quant of its own name (`org/repo:QUANT`) before the
  header's file type (S-9.16).

Files: `llama/models/list.rs`, `library/target.rs`, `llama/loads.rs`,
`download.rs`, `http/error.rs`, `routes.rs`, `fields.rs`, `launched.rs`,
`llama/models.rs`, `llama/load.rs`, `library/facts.rs`, new
`library/names.rs` (the library's order), `library.rs`, `chat.rs`,
`progress/routes.rs`, the list example, `docs/openapi.json`, the page's
generated types; tests in `list-tests.rs`, `names-tests.rs`,
`facts-tests.rs`, `fields-tests.rs`, `launched-tests.rs`, `chat-tests.rs`,
the route lists of the access, keyless, cross-site and route tests, and
the outside test `gateway-conformance/tests/models/list_names.rs`.

Left: aliases and the full matcher (16.34), forgiving names (16.35),
`GET /v1/models/{id}` and the bare `org/repo` entry (16.36), the `--alias`
name once question B1 is answered.

## Done: 10 part (milestone 16.34)

What the Gateway now does:
- `[[alias]]` entries are in effect: read at start-up and taken at each
  apply (S-9.12, S-2.26), spaces around `name` and `model` removed.
- One name matcher (`library/names.rs`) for S-9.10's steps 1 to 4 with
  S-9.11's forms: an exact name (online models first), a location code
  (load, unload and load-progress routes only), an alias (chat and model
  details; letter case and spaces ignored; its model found by exact or
  public name only), then a file's public name, the loaded one first. It
  reads nothing from disk. It replaces 16.33's `Models::reached` and the
  library's own lookup, so chat, the load routes and model details match
  names the same way.
- Chat: an alias reaches its model (an alias of an online model goes to
  its provider); the model server still gets the model's own name (`--alias`
  unchanged, question B1 still open); the log says which model a name
  matched; an alias whose model matches nothing is 404 naming that model,
  by its public name when it is a path; a model the library found on disk
  but never loaded answers 503 `model_not_loaded` instead of 404 (S-4.1,
  S-10.3); a missing `model` counts every model a request could name (the
  library's, the loaded ones and the online ones).
- The list (S-9.4): one entry per alias whose model is listed, after the
  online models, a copy of its model's entry with `alias_for` (left out
  above 48 KiB, S-9.5); an alias wins over a file's public name (any letter
  case). `/admin/status`'s `models` stays the local ids (accepted decision).
- Model details (`GET /admin/model-info`) take an alias (S-9.17's alias
  part, brought forward from 16.37): an alias of an online model is 400
  `model_not_local`; an alias whose model matches nothing is 404 naming
  that model. The load routes take no alias.

Files: new `settings/alias.rs`, `chat/choose.rs` (split out of `chat.rs`),
`settings.rs`, `library.rs`, `library/names.rs`, `library/target.rs`,
`library/routes.rs`, `llama/models/list.rs`, `llama/models/routes.rs`,
`progress/routes.rs`, `startup/services.rs`, `settings/apply/effects.rs`,
`docs/openapi.json` and the page's generated types (`alias_for`); tests in
`settings/alias-tests.rs`, `library/names-tests.rs`, `chat/choose-tests.rs`
(the two chat-choice tests moved there from `chat-tests.rs`),
`list-tests.rs`, `models-tests.rs`, and the new outside test
`gateway-conformance/tests/models/aliases.rs`.

Left: forgiving names (16.35), `GET /v1/models/{id}` and the bare
`org/repo` entry (16.36), the Hugging Face repo question (16.37), the
`--alias` name once question B1 is answered.

## Done: 10 part (milestone 16.35)

What the Gateway now does:
- Forgiving names (S-9.10 step 5, S-9.13), tried last, after exact
  names, location codes, aliases and public names. Only for requests with
  the key or the sign-in cookie, on chat and on the load, unload and
  load-progress routes; never keyless, never on model details or the list.
  A name is compared trimmed, in any letter case, with `\` read as `/`,
  against the library's models as last found (nothing read from disk):
  - a model's own keys: its name, its file's full path, its file's name
    without `.gguf`;
  - a repo's keys (`org/repo`, `repo`, from an `org/repo:QUANT` source or a
    `models--org--repo/snapshots` path): all its models form a group;
  - a folder of the models folder holding a file found on disk (not
    directly in it): its full path, its name, and `<parent>/<name>` when
    the parent is not the models folder. Scan folders are not built yet.
  A group answers with its preferred quant (S-9.14); after a `:`, the
  member with that quant label, else for a tag such as `:latest` the
  preferred one.
- "Quant missing": a quant that looks like one (S-9.14, now built) but is
  not on the computer is 404 `model_not_found`, `The model '<name>' is
  downloaded, but the quant '<quant>' is not. Available quants: ...`
  (decision 508: right after the body is read on chat). The message only
  repeats the caller's own text and quant labels, never a library path
  (accepted decision).
- Every library model has a quant label (S-9.14) for this.
- `--alias` is unchanged (owner question B1).

Files: new `library/forgiving.rs` (keys, lookup, "quant missing", the
library's keys from memory), `library/names.rs` (step 5 in the one
matcher), `library/target.rs`, `library.rs`, `download/label.rs` ("looks
like a quant"), `chat.rs`, `chat/choose.rs`, `llama/loads.rs`,
`llama/models/list.rs`; tests in `library/forgiving-tests.rs`,
`library/names-tests.rs`, `library/target-tests.rs`,
`chat/choose-tests.rs`, `download/label-tests.rs`, and the new outside test
`gateway-conformance/tests/models/forgiving.rs`. No route or page type
changed.

Left: `GET /v1/models/{id}` and the bare `org/repo` entry (16.36), the
Hugging Face repo question (16.37), the folder keys of scan folders (with
scan folders), the `--alias` name once question B1 is answered.

## Done: 10 part (milestone 16.36)

What the Gateway now does:
- Decision 512: a model's server is started with `--alias <public name>`
  and each request to it carries that name (S-9.9, S-4.2), so a chat
  reply's `model` is a file's short name (`Hand-Q4_K_M`), streamed or not,
  whether the chat named it by its short or its old full name. Models
  named in the settings keep their own names.
- `GET /v1/models/{id}` (S-9.6): `{id}` may hold `/`; `%XX` is decoded
  (`+` kept), one trailing `/` dropped (decision 509). It takes exact
  names, aliases (any letter case, giving the alias entry) and public
  names, never forgiving names or location codes; it answers the very
  entry the list shows. A name no model has: 404 `does not exist`; a model
  the Gateway knows that is not listed now (not loaded, loading, died):
  404 `is not ready to answer now`, a path the caller typed named by its
  short name. Keyless callers on this computer may use it (S-3.2).
- A Hugging Face repo's plain name (S-9.22): when the preferred quant
  (S-9.14) of the models named `org/repo:QUANT` is listed, the list also
  has `org/repo` right after it (decision 510), a copy with that quant in
  `quant`. `org/repo` is matched at step 4 for every caller, on every
  route that takes public names, and reaches the preferred quant even when
  it is not loaded (then answering as an unloaded model does). Names that
  count: not a location, not `ollama/...`, each repo part S-9.18's shape
  (a `[[local_model]]` named so counts too). `/admin/status`'s `models`
  leaves the plain-name entry out, as it does aliases.
- `GET /admin/model-chat-template?model=` (S-9.19): the header's
  `tokenizer.chat_template` of the model's first file, read without
  loading it (the library's wait for a slow disk, one read per file);
  `null` when the file is not on disk, has none, it is over 512 KiB, or
  the name is no local model; 400 `malformed_request` for a missing
  `model`, 400 `model_not_local` for an online model or its alias. Exact
  name, alias or public name; no forgiving names. Any computer with the key
  or the cookie (S-3.4); the cross-site check applies.
- Model details now also take a repo's plain name (its preferred quant's
  details), since it is a public name there too (S-9.11): so 16.37's
  question to Hugging Face runs for `org/repo` only when no quant of it is
  on the computer.

Files: `llama/server/command.rs` (`server_name`), `chat.rs`,
`library/names.rs` (`repo_of`, step 4), `llama/models/list.rs`, new
`llama/models/one.rs`, `llama/models/routes.rs`, `library/gguf.rs`, new
`library/template.rs`, `library.rs`, `library/routes.rs`, two examples,
`docs/openapi.json`, the page's generated types, not-yet-built.txt; tests
in `command-tests.rs`, `names-tests.rs`, `list-tests.rs`, new
`one-tests.rs`, `gguf-tests.rs`, new `library/template-tests.rs`,
`library-tests.rs`, the route, keyless, cross-site and access tests, and
the outside tests `models/one_model.rs`, `models/chat_template.rs`,
`models/short_alias.rs` (new), `forgiving.rs`, `routes.rs`, `access.rs`,
`security/cross_site.rs`. `conformance/tests/models.rs` was split: its
test of thinking and context moved to `models/entry_context.rs`.

Left: the Hugging Face repo question (16.37); the folder keys of scan
folders (with scan folders).

## Done: 10 part (milestone 16.37)

What the Gateway now does:
- `GET /admin/model-info` for a name shaped `org/repo` or `org/repo:QUANT`
  (each part, the quant too, letters, digits, `-`, `_`, `.`, not `.` or
  `..`; accepted decision 1) that matches no local model asks Hugging Face
  without downloading anything (S-9.18). The repo's file list gives `gguf`
  and `vision` (a `.gguf` file whose path holds `mmproj`); the model API
  (`/api/models/<org>/<repo>`, 15 seconds in all, at most 8 MiB read) gives
  `embedding` (its tags or `pipeline_tag`). Both run side by side; any
  failure reads as `false`. The answer: `name`, `native_context`,
  `size_bytes` and `load_settings` `null`, `quant` the `QUANT` part or
  `null`, `downloaded` and `loaded` `false` (`recommended_sampling` left out,
  OVERNIGHT-DECISIONS.md 8).
- The order is pinned: a repo with any quant on the computer is answered
  from the preferred local one (16.36) and nothing is asked; only a name
  that matches nothing local is asked. An alias is never asked (accepted
  decision 4); other names stay 404.
- The token is S-17.5's (the caller's header, else the owner's token only
  with the sign-in cookie, else none), on both lookups; a bad header is 400
  before anything is sent, checked only when Hugging Face is asked
  (accepted decision 2). A refused token is read again without it (S-17.6),
  one record per question. No token reaches an answer or the log.
- The file list keeps its existing limits (16 MiB per page, 100,000
  entries; accepted decision 3), and after review has the same 15 seconds
  in all, every page together, so the whole question ends within 15
  seconds (proposed decision: the spec gives no overall limit for it); a
  list cut off reads as `false`.
- The route's description and its `X-Runvil-HF-Token` header are in the API
  document; the page's types now allow `name` and `load_settings` to be
  `null` (the page reads neither).

Files: new `hf/question.rs` (the two lookups), new `library/repo.rs` (the
shape and the repo's details), `library/routes.rs`, `library.rs`,
`library/names.rs` (the shared part check), `hf.rs`,
`download/hub/refused.rs` (comments), `docs/openapi.json`,
`web/src/types/api-2.ts`, not-yet-built.txt; the fake Hugging Face's new
`page_wait_for` (a slow model page); tests in new `hf/question-tests.rs`,
new `library/repo-tests.rs`, `docs-tests.rs`, `library-tests.rs`, and the
new outside test `gateway-conformance/tests/hf/repo_question.rs`.

Left of feature 10: the folder keys of scan folders (with scan folders).
What other features owe stays in not-yet-built.txt (S-9.18's and S-9.17's
`recommended_sampling`, feature 16; ModelScope as the source, S-17.1).
