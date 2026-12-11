# Who owns the Gateway's state

The Gateway keeps its running state in one shared place, `Gate`
(`crates/gateway/src/http/gate.rs`). The rule:

- Each subject's state has exactly one owner: one `Gate` field, owned by one
  area (module).
- It is changed only through that owner's own methods, never by another area
  reaching into it.
- Each file written through the safe writer (`safe_write`) has one writer,
  and that writer's writes happen one at a time under one lock.

A check in `cargo test -p xtask` (`crates/xtask/src/ownership.rs`) reads this
file: it fails when a `Gate` field is missing from Table A (or listed here
but gone from `Gate`), and when a source file that writes through `safe_write`
is missing from Table B (or listed here but no longer writing). It checks the lists, not
the words in the other columns; keep those true by hand.

## Table A: every `Gate` field

"When it changes": at apply = replaced or updated by an apply (S-2.9,
`settings/apply/effects.rs`); at restart = fixed at start; not a setting =
no setting changes it.

| Field | Owner (module) | What it holds | When it changes |
|---|---|---|---|
| `port` | http | The port listening | at restart |
| `key` | settings | The bearer key | at restart |
| `named_keys` | auth::named_keys | The named keys (own file, own lock) | not a setting (changed by its routes) |
| `session` | auth | This run's sign-in secret | not a setting |
| `check_host` | http | Whether the Host check applies | at restart |
| `trust_loopback` | http | Whether this computer may skip the key | at restart |
| `progress` | progress | The progress summary: the text of the running thing that began last (a load, a download, an apply, the speech load, a llama.cpp install), idle when none runs (S-10.23). Each holds a `Task` from `Progress::begin`, can change only its own text and ends only its own entry, on drop too, so a panic or early return cannot leave it busy. Also the command queue (`progress::queue::Queue`, S-18.36): each download job, apply and the speech load holds a `Slot` from `Queue::add` (a job's is kept in the job and dropped when its thread ends, an apply's in the apply's work, the speech load's in its load), changed only through `add`, `Slot::start`, `Slot::commit` and the slot's drop; the cancel routes only read it (`Queue::at`) and ask the command's owner to cancel (an apply's cancel is its own `Flag`, decided once against its commit) | not a setting |
| `models` | llama::models | The local models' states, and whether the start-up profile began each one's latest load (`started_up`, in memory only, S-10.3). Also the one default embedding helper's mark (`Entry.helper`, its fixed layers; in memory only, forgotten when the Gateway stops, S-15.37): set once by `Models::add_helper_once`, called by `Loads::add_helper` (the only adder, first request that needs it, under the states' lock so requests arriving together get one helper); its entry in the model list (`library`) is added there too, kept by `Library::set_local_models` across applies, and never written to any settings file. An apply drops it (`Loads::apply_embedding`, via `Models::drop_helper` and `Library::remove_helper`) when the embedding model, its download or `embedding_device` changed (S-15.37), then `Loads::unload_replaced_helper` unloads it with force; a configured entry of its name makes it ordinary (`Models::unmark_helper`). A marked model occupies no room (S-10.13). Each ready entry's `Upstream` holds its chat template's text beside the parsed `Template`, and `words`, the model's control words (S-5.23): built once by the first chat (`chat::on_request::words_of`, through `OnceLock`), shared by every clone of the handle, and gone with the entry when the model unloads or restarts | at apply (known models, listings); `started_up` is set by each load's begin, not a setting |
| `stop` | startup::stop | Where `POST /shutdown` asks to stop | not a setting |
| `chat` | chat | The chat relay (online models, web search, limits) | at apply |
| `system` | system | The computer and its cards | not a setting |
| `library` | library | Every local model, aliases, scan folders. The model list also holds the default embedding helper's entry (in memory only, never written to a settings file, S-15.37): `Loads::add_helper` is the only writer of it (`Library::add_helper`, once), and `Library::set_local_models` keeps it across applies (unless a configured entry of the same name takes its place); `Loads::apply_embedding` takes it off at an apply that changes the embedding model or device (`Library::remove_helper`) | at apply (the configured entries; the helper's entry is kept) |
| `hf` | hf | Hugging Face through the Gateway (own token) | at apply |
| `request_limit` | http | Largest request body | at apply |
| `allowed_sites` | http::sites | Websites allowed to call from a browser | at apply |
| `loads` | llama::loads | Loading and unloading models (limits, hold, the `[local]` loading keys in effect, which decide how room is made for a load and whether idle unload applies, and the one kept save of conversations, `Saves`, held in the loader: replaced at an idle unload, deleted at every load (the default embedding helper's load takes only a save of its own and leaves another model's, S-10.19), every unload route call, an apply that turns keeping or idle unload off, and clearing `gateway_runtime`). Also `[local] embedding_model` as written (`embedding_model`, replaced at apply, S-15.36, S-15.37), read by the helper's routes and by `add_helper`; `embedding_device` is one of the `[local]` loading keys in effect | at apply (`set_loading`: `max_loaded_models`, `co_residency`, `load_on_request`, the idle keys and `embedding_device`; `embedding_model` by `set_embedding_model`; read at start too; it also deletes the kept save by the S-10.20 rule) |
| `downloads` | downloads | The download manager | not a setting |
| `llama` | llama::manage | The program's own llama.cpp | not a setting |
| `profiles` | settings::profiles | Defined profile names, running profile, saved selection | at apply (defined names, `set_defined`); the running profile at restart |
| `view` | settings::view | The settings file the settings routes read | at apply (`applied`) |
| `log_level` | log | How much the log records | at apply |
| `sheets` | download::sheet | The Runvil cloud model sheet | at apply (file address) |
| `logs` | log::sources | The logs the log routes read | not a setting |
| `monitor` | log::monitor | The request monitor | at apply (on or off) |
| `speed` | llama::speed | The speed lines' interval | at apply |
| `tunnel` | tunnel | The public address through Cloudflare | at apply (stopped when turned off) |
| `speech` | speech | Live transcription | not a setting |

## Table B: every file written through `safe_write`, and its one writer

Other files (logs, downloads and their part and pin files, the program's
llama.cpp files, the discovery file, the owner-only store files) are written
by their own area only and are not in this table.

Paths are under `crates/gateway/src`. Every writer replaces whole-then-rename
(S-2.33, `settings/safe_write.rs`), except where it only creates a new file.

| File | Writes | Lock that keeps writes one at a time |
|---|---|---|
| `settings/apply.rs` | The settings file, and the saved-secrets file (with its `.previous`), at apply | The settings edits lock (`Edits`, `settings/live.rs`, via `view.edits().run`) |
| `settings/stage/files.rs` | The staged files beside the settings file (base record, staged text) | The same edits lock |
| `settings/store.rs` | The saved-secrets file (`save`), its staged `.next` and `.previous` copies, and the secrets key file (`link_new`, never replaced) | Start-up / edits lock |
| `settings/first_run.rs` | The settings file on first run, created only if absent | Start-up, before serving; never replaces |
| `startup/config_file.rs` | `gateway.state.toml` on first run, created only if absent | Start-up, before serving; never replaces |
| `settings/profiles.rs` | Writes or deletes `gateway.state.toml` (the profile selection; a switch to no profile deletes it), by `Selection::switch` | `Selection`'s own `writing` mutex |
| `settings/change_log.rs` | The settings change log | `ChangeLog`'s state mutex |
| `auth/named_keys.rs` | The named keys file | `NamedKeys::writing()` mutex |
| `download/sheet.rs` | The local copy of the cloud model sheet | One download at a time (`running`) |
| `llama/server.rs` | A model's chat template file, before it loads | A process-wide owner registry in the same file (one lock). Each start of a model numbers itself and becomes the file's owner as it writes; a stop or let-go deletes the file only while it is still the owner. A slow stop of an old server therefore never deletes the file a newer start of the same model wrote, in either order (fixed in 23.2) |

## Apply and switching profiles

Do they ever write the same file? No.

- An apply writes the settings file and the staged and saved-secrets files,
  under the edits lock. It only reads `gateway.state.toml` (for the review's
  "active profile" row, `settings/stage/review.rs`).
- A switch writes or deletes only `gateway.state.toml`, under its own mutex.
- Both write the whole file then rename it (S-2.33), so a reader sees the old
  file or the new one, whole.

One overlap remains: a switch checks the profile is defined, an apply removes
that profile, then the switch saves. That leaves a saved selection naming an
undefined profile: the same state as "switch, then apply removes it". It is
already handled: the next start boots with no profile and a warning
(`profiles::choose`, C-12.2). So no fix is needed.
