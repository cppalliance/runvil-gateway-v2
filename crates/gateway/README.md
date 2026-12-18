# gateway

The Runvil Gateway executable, `runvil-gateway`. It will hold everything the
MVP Gateway does; so far (sprint 3, milestone 3.2) it starts up in the
contract's order, takes `gateway.instance.lock` before touching the log,
keeps `gateway.log` (started and rotated by the lock holder only, keys
hidden from every line, the Gateway's own key by its value and quoted
secrets after every listed name too, S-21.28, S-21.29), writes the first-run
settings file at the contract's place (C-12.1: `--config <PATH>`, then
`RUNVIL_GATEWAY_CONFIG` naming an existing file, then `gateway.toml` beside
the program, in the working folder, and in `<home>/.runvil`; when none exists
it writes `<home>/.runvil/gateway.toml`, starting `config-version = 0`, with a
random key, `trust_loopback = true`, the recommended speech models
`whisper-base-en` and `whisper-small-en` unless the Windows installer
declined them (C-3.11: `HKCU\Software\Runvil\Runvil` value `InstallSTT`
DWORD 0, read only then; with speech declined the profile keeps the
local model and drops only the speech models, the owner's answer A,
OVERNIGHT-DECISIONS.md 120) and the profile
`default`, and
`gateway.state.toml` beside it selecting `default`; it never replaces
either), loads the `.env` file beside the settings file into its environment
(read with dotenvy: a `# note` after a value dropped, `${NAME}` and escapes
worked out inside it, OVERNIGHT-DECISIONS.md 139; variables already set
win) and resolves `${NAME}` in text values, reads and
checks every section and key the spec names (unknown keys and sections,
`config-version`, wrong kinds, ranges, profile rules, names used twice,
aliases, connections; every problem in one log line; a line for each key
accepted with no effect), so a `gateway.toml` written for the old Gateway
keeps working, reads `[server] max_request_mb` (413 above it), reads `[local] cache_dir` (llama.cpp in `<cache_dir>/llama.cpp`,
default `<home>/.runvil`) and `model_storage_dir` (default
`<cache_dir>/models`) and `[hf] cache_dir`, listens on
`127.0.0.1:0`, publishes `gateway.json`, and answers `/health`,
`/v1/models`, `/admin/profiles` (the file's `[[profile]]` names, in order),
`POST /admin/switch-profile` (saves `gateway.state.toml`, or deletes it for
no profile; loads and unloads nothing until the next start),
`/admin/status` (with the running profile, or null), the
`/admin/progress` event stream (heartbeat every 15 s) and `POST /shutdown`,
with the `Host` check, the key check, the error envelope and 404/405 for
anything else. `POST /shutdown`, Ctrl+C and closing its console window
(Windows ends the process a few seconds later) run the same stop: `shutting
down` in the log, event streams end, no new connections, up to 10 seconds
for open ones, `gateway.json` removed if it is still this process's, exit 0.
That order is the spec's (S-1.24), so a console close during a chat or a
download may leave `gateway.json` behind; readers find it stale (C-1.4).
A launch that finds the instance lock held never serves beside the holder:
it waits up to 30 s for the holder's live `gateway.json` and exits 0, or
serves if the lock comes free first (starting and rotating the log then);
on time-out it says why and exits 1. Until it holds the lock it writes to
standard error only and never touches the running Gateway's log; so does a
failure before logging starts (S-1.1, D-105).
Once answering, it looks for llama-server in the background (the
`[local] llama_server_path` setting, `RUNVIL_LLAMA_SERVER`, its own install (a folder with a
`runvil-llama.json` record naming an official backend; a record naming
another, such as the old `cuda-blackwell`, marks the folder as someone
else's, left alone),
`PATH`), after putting back an interrupted install; when it finds none and
its own `llama.cpp` folder is missing or empty, it installs the pinned
official llama.cpp build (`b12503`, Windows x64 Vulkan) from GitHub
(`RUNVIL_GITHUB_API_URL` in tests, used only when it is an address on this
computer: refused in a test build and ignored, with a warning, in a release
build otherwise; files only over https from GitHub's own hosts, redirects
only there and at most 5; through the computer's proxy settings in a
release build, never a proxy in a test build), checked against GitHub's digest, tried
with `--version` and put in place safely, showing the download in
`/admin/progress` and `/admin/status`.
Then, on the same background thread, it downloads the Hugging Face model of
each local model the profile chosen at start names (`--profile`, then
`RUNVIL_PROFILE`, then `gateway.state.toml`; a flag or variable naming an
undefined profile stops the
start, a saved one warns and runs with no profile; the first-run file names
`Qwen/Qwen3-4B-GGUF:Q4_K_M` at a 32,768-token context, with `cache_type_k`
and `cache_type_v` at `q8_0`) from `[hf] base_url` into
`<models folder>/<org>/<repo>`, skipping files already there,
resuming `.part` files, retrying, checking the SHA-256 Hugging Face lists and
writing a download record; while it runs, `/admin/status` lists the model
in `loading_models` and the progress summary says `Downloading <name> <p>%`.
It logs `model "<name>": its file is ready at <path>` and starts llama-server
for it (a GGUF file named as the `source` is started without a download):
on a free loopback port, with a fresh key in `LLAMA_API_KEY`, `-c <context>`
and `--fit on`, then the options its build's help lists (read with
`--help` once per program file, 10-second limit; S-11.13): `--flash-attn
on` (a bare `--flash-attn` when the help shows it takes no value), the
entry's memory formats as `--cache-type-k` and `--cache-type-v` when the help
lists them (or only `-ctk`, `-ctv`; S-11.3, S-11.8: one of S-11.2's formats, any letter case; other text is not passed, and a
value that is not text stops the start; without flash attention a quantized
value format is given as `f16`),
`--metrics` always, `--no-context-shift`, and `--slot-save-path` with
`<home>/.runvil/runtime/llama-slots` (created first; left out on
Windows when that path is not plain ASCII); when the help cannot be read,
only `--flash-attn on`, the memory formats and `--metrics`. It has no console window; its output goes to
`<home>/.runvil/logs/llama-<name>-<port>.log` (S-1.12), and it is tied to the
Gateway's lifetime by a Windows job object. While it starts the model is in
`loading_models` and the summary says `Starting <name>`; once its health
check answers, `/v1/models` lists it with the `context` and `thinking` its
`/props` reports (or the entry sets). A start that fails, hangs (the
`[timeouts]` load limits) or a ready server that dies leaves the model
`failed` and unlisted, with the reason and the last output in the log; the
stop sequence stops every model server. Every model server is in the record
`<home>/.runvil/run/gateway.children.json` (S-1.14, `llama/children.rs`)
from its start until it is stopped or its death is noticed (written
through a temporary file renamed over it). At start-up, after the
llama.cpp repair, the model servers an earlier Gateway left are ended,
but only those provably the recorded process (same id, same non-zero start
time, same program, checked and ended through one handle,
`llama/identity.rs`); entries of another Gateway still running are kept
(S-1.15). A chat naming a model whose server died loads it again first and
goes to the new server (S-1.17); if that chat goes away first, the restart
is abandoned (S-1.19). A chat that could not connect at all is sent once
more; one whose connection broke after it was sent never is (S-1.13).
`POST /v1/chat/completions` (key needed, except from this computer) relays a chat to a ready model's
server: the body must be a JSON object, the model is named exactly (with
no `model`, the only one), and the model server gets only the fields S-5.13
lists, keys in the caller's order, with `chat_template_kwargs` switched for
its chat template's kind of thinking (S-6.13 to S-6.15) and, with `tools`,
`parallel_tool_calls` as the caller sent `true` or `false`, else `true`
(D-116). Its reply, plain or
streamed, is passed on as it arrives. A streamed chat whose reply has not
come within `[timeouts] keepalive_seconds` (default 5) gets 200 and its
event stream at once, with `: keep-alive` while the model server is still
answering, then the reply's stream, or its error as one event and
`data: [DONE]` (S-8.2). In a stream, `: keep-alive` goes
between events after each `keepalive_seconds` of
silence, the model server's own error event is put in the contract's shape
(a 401 or 403 as `authentication_error`, S-8.8) and ends the stream, and a stream that breaks or ends without `[DONE]` ends
with an `upstream_transport` error event. A reply must start within
`[timeouts] first_token_seconds` (default 1200, 0 for none) of the
Gateway taking the request (a model server's prompt-progress events and
comment lines are not its start), and once it has started may not pause
longer than `stream_stall_seconds` (default 120) between pieces,
keep-alives not counting, so reading a long prompt is never cut off by
the stall limit (the owner's answer, OVERNIGHT-DECISIONS.md 64): headers too late are 504 `first_token_timeout` (in an early
stream, its one event and `[DONE]`); later, a stream ends with a
`first_token_timeout` or `stream_stall_timeout` error event and a plain
reply is cut off, and the request to the model server is dropped (S-8.5,
S-8.6). A model server's error answer
keeps its status and message (S-4.18); one that cannot be reached is 502.
A known model not ready yet gets 503 with `Retry-After: 5`:
`model_provisioning` while it downloads (with its percentage),
`model_loading` while it starts or waits its start-up turn,
`model_not_loaded` otherwise; an unknown
one 404 `model_not_found`.
It serves the page (`web/dist`, packed in by `build.rs`) at `/config/`
with the browser protections of S-3.13, to programs on this computer
without a key; `GET /auth?key=<key>` sets the sign-in cookie
`runvil-gateway-session` (HMAC of the key with a secret chosen at each
start), which counts in place of the key from the page itself
(`Sec-Fetch-Site` `same-origin` or `none`). Every request with an
`Origin` header that is neither the Gateway's own address (`http://` or
`https://` and the request's `Host`) nor on `[server] cors_origins` is
refused before its route runs, whatever key or cookie it carries: 403
`authentication_error` `origin_not_allowed`, `Requests from <origin> are
not allowed: add it to server.cors_origins to let that website call the
Gateway.` (S-3.18, `http/trust.rs`; after the `Host`, route and
this-computer checks). Requests without `Origin` (Workshop, the Harness
client, `curl`) are untouched. A listed website (S-3.19, `http/sites.rs`;
matched as written, letter case ignored; replaced at apply) gets its
origin back in `Access-Control-Allow-Origin` with `Vary: Origin`, and its
`OPTIONS` preflight answers 204; it must send the key: the cookie and
loopback trust never apply to it. Every answer carries
`X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`,
`X-Frame-Options: DENY` and `Permissions-Policy` (S-3.20); no other
`Access-Control-*` header ever leaves the Gateway (S-3.12).
Who may connect (C-10.2, S-3.2 to S-3.6, `http.rs`): with `[server]
trust_loopback = true` (the default) a program on this computer with no
`Authorization`, no `x-api-key`, an acceptable `Sec-Fetch-Site` and its own
`Origin` or none may chat with local models, read `/v1/models` and load
the page without a key; every other route answers 401 with S-3.2's message,
and with `trust_loopback = false` everything but `/health` and `/auth`
needs the key or the cookie. Named API keys (S-3.16, `auth/named_keys.rs`):
`POST`/`GET /admin/api-keys` and `DELETE /admin/api-keys/{id}` make, list
and revoke keys (`rvgw-` and 48 hex digits) at once; each opens what the
Gateway's key opens until it expires (401 `This API key has expired.`) or
is revoked; `<home>/.runvil/api-keys.toml` keeps only their SHA-256 hash,
and they are hidden by their shape in logs and the request monitor.
`POST /admin/identity` (S-3.17, `auth/identity.rs`) answers HMAC-SHA256
of a challenge keyed with the Gateway's key, to a program on this
computer with no key, whatever `trust_loopback` says (decision 619).
The public address (S-3.21, S-3.22, `tunnel.rs`): `[server] public_tunnel`
(off by default) runs Cloudflare's `cloudflared` as a quick tunnel to a
loopback listener of its own and reports `state`, `address` and `error`
under `server.public_tunnel` in `GET /admin/config`. Only the Settings page
with its sign-in cookie may stage or apply turning it on (403
`sign_in_required` otherwise; a key may turn it off). The program is
downloaded the first time into `<home>/.runvil/cloudflared/` from
Cloudflare's latest release, checked against the SHA-256 its notes
publish, from GitHub's own hosts only, and checked again against its
recorded checksum before each start; a failure is 500
`apply_reload_failed` and writes nothing.
Through that listener the key is checked first, before any route is
looked for (named keys by their scope), never the cookie or loopback
trust, and there is no preflight; with the key, routes for this computer
give a bare 403, and only the public name is admitted in `Host`. Its origin
passes S-3.18 while it runs. It stops when turned off and at the stop
(S-1.24), and ends with the Gateway however it ends (its own job object).
Repeated wrong keys through it are slowed down (the owner's decisions 620
and 621; `tunnel/tries.rs`, `http/public.rs`). The caller is the address
in Cloudflare's `CF-Connecting-IP` (exactly one, holding an address; IPv6
counted by its /64, IPv4 written as IPv6 as IPv4); a request without a
readable one shares one bucket with all such requests. A failure is the
401 (no key, a wrong, revoked or expired key); a valid key forgets the
caller's failures, so a scope refusal never counts. 5 failures within 10
minutes lock the caller: every request from it, even with the right key,
gets 429 `rate_limit_error` `too_many_wrong_keys` ("Too many wrong API keys
from your address: try again in N seconds.", N also in `Retry-After`)
before its key is looked at, after the `Host` check. The lock lasts 1
minute, doubling each further time up to 60; the doubling is forgotten
after 60 minutes with no failure (counted from the last failure or the
end of the last lock, whichever is later). The table is in memory only,
at most 10,000 callers (the one touched longest ago goes first), and is
emptied when the public address stops or fails. Each lock writes one
warning to gateway.log with the address and the lock's length, never a
key. The main and home-network listeners are unchanged.
Routes for this computer only (S-3.4) give
another computer a bare 403 before the key is looked at. With `[server]
lan_access = true` a second listener takes every IPv4 address at
`lan_port` (default 8090; `startup/home_network.rs`): requests through it
count as from another computer and skip the `Host` check (S-2.28). `--print-url` prints the
Settings URL and `--browser` opens it once serving; a launch beside a live
Gateway opens the page signed in (or prints the URL, or nothing under
`--login`). The page opens through `rundll32.exe
url.dll,FileProtocolHandler <url>` (System32), started outside the
Gateway's job so the browser outlives it. Test builds never open a
browser: they record the URL in `<home>/.runvil/test-opened-urls.txt`
and the program and arguments a release build would start in
`<home>/.runvil/test-opened-commands.txt`.
The command line (C-3.6) also has `--no-tray` (no tray icon) and
`runvil-gateway diagnostics [--config <PATH>]` (S-1.27,
`startup::diagnostics`): a pretty-printed JSON report of the state folder,
the settings file C-12.1 would use, `gateway.log` and its five rotated
copies, `gateway.json` (each `{"path", "exists"}`), whether a Gateway runs
(its `gateway.json` is live) and the version, printed before the log or
any file is touched; it reads no settings and prints no key. There is no
`help` subcommand (C-3.6): `help` is an unknown argument. `--help`,
`--version` and `diagnostics` need no home folder (the old bug
runvil-gateway#2): places under it are then `null`, and test builds'
safeguard checks only the settings files named on the command line or in
`RUNVIL_GATEWAY_CONFIG`; serving still stops, saying on standard error
that the home folder is unknown.
`runvil-gateway --install-llama-cpp [--backend <auto|cpu|cuda|rocm|vulkan|metal>]
[--llama-tag <TAG>] [--confirm-large]` (S-1.6, S-13.16, `llama::command`)
installs llama.cpp into `<cache_dir>/llama.cpp` by the same steps as the
automatic install and exits without serving: 0 when installed, 1 with the
reason otherwise, the old install left in place. Without `--backend` it
uses the choice the install record remembers (S-13.19, S-13.20); a build
over 1 GB needs `--confirm-large` (S-13.10). It prints its steps on
standard output only, takes no lock and never writes `gateway.log` or the
first-run settings file.
On Windows and Linux it shows a tray icon (C-3.9, `startup::tray`) unless
launched with `--no-tray` or `--print-url`; on Linux it is a D-Bus
`org.kde.StatusNotifierItem` with a `com.canonical.dbusmenu` menu on the
session bus, shown once an `org.kde.StatusNotifierWatcher` accepts it,
and the Gateway serves headless when there is no desktop session, when no
watcher appears within 15 seconds of start-up, or when serving stops
while no icon is registered (so a stopped Gateway without a visible tray
icon exits at once instead of waiting for Quit). The menu has a disabled
status line (`Starting` while its start-up work runs, `Running - ready`,
`Running - <progress text>` while busy, `Error - serving stopped` with a
second greyed line giving the reason, such as `Port 52011 is in use`,
which then stays until Quit with Settings greyed, also when the address
cannot be bound at start-up; meanwhile its model servers are stopped and
it lets go of `gateway.json` and the instance lock, once a llama.cpp
install, update or switch still running has ended (at most 10 minutes),
so a fresh Gateway can start, and it leaves by itself as soon as one
does; Quit or leaving exits with a non-zero status, and without a tray
the Gateway exits at once, S-1.28, `startup::stopped`), Workshop (starts
`runvil-workshop.exe` on Windows or `runvil-workshop` on Linux from the
Gateway's folder; disabled when it is not there), Settings (opens the
Settings URL), Launch at Login (ticked when the login entry is there;
Windows writes `"<runvil-gateway.exe>" --login` to the value
`RunvilGateway` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
Linux writes `Exec="<runvil-gateway>" --login` to the XDG autostart entry
`~/.config/autostart/runvil-gateway.desktop`, or under
`$XDG_CONFIG_HOME/autostart/` when that variable is absolute and
non-empty; choosing it writes the entry or removes it, C-3.10,
`startup::registry`) and Quit (the same clean stop as `POST /shutdown`).
Workshop and the browser are started detached (`startup::detached`), in a
new process group with no console on Unix and outside the Gateway's job
object on Windows (the browser through `rundll32.exe`; on Unix the
browser is `xdg-open` on Linux or `open` on macOS, from fixed trusted
system paths), so they stay open after it; on Unix a background thread
reaps them when they exit so short-lived helpers do not stay zombies.
Test builds never show the icon: they log `the tray icon is left out in
test builds (R-41)` and keep a stand-in tray with no icon that stays as
the real one does, and never touch the real registry or XDG autostart
folder: they use an empty stand-in (speech included).
`GET /admin/system` (this computer, key or cookie) reports the processor,
memory, the least free drive among the Gateway's folders (the folder
shown only to the sign-in cookie) and the graphics cards from the model
server's `--list-devices`, detected again when over 5 seconds old.
`GET /admin/library` (this computer, key or cookie) lists the settings
file's models, then the versions the Gateway downloaded into its models
folder; `GET /admin/model-info?model=` reads a model's GGUF header, with
limits, for its vision, embedding, quant and native context. Programs
holding the key see no paths. A downloaded version loads with 32,768 tokens
of context, or its own smaller limit, at 8 bits; when its own limit is
smaller, the load's answer and its library row while loaded carry
`memory_warning`: `This model's own limit is <N> tokens, below the 32,768
that Workshop's chat needs, so Workshop's chat may not accept it.` (S-11.4,
C-5.3; the page does not show it yet).
`GET /admin/hf/search`, `GET /admin/hf/model/{owner}/{name}` and its
`/versions` (this computer, key or cookie) search Hugging Face, give a
model's page, and list a repo's versions with their sizes and what is
already in the models folder. They use the caller's `X-Runvil-HF-Token`,
else the Gateway's own token for the sign-in cookie only, give a search
or model page 30 seconds (the file list S-17.3's 15 and 60), and read
answers within safety limits.
`POST /admin/downloads`, `GET /admin/downloads` and
`DELETE /admin/downloads/{id}` (this computer, key or cookie) start, list
and cancel downloads of one version each into the models folder, with the
repo's projector, resuming, checksums and a free-space check; a finished
download is a model on `GET /admin/library`, a cancelled one leaves its
mark, and the stop marks running ones.
`POST /admin/queue/cancel` and `POST /admin/queue/cancel-pending` (key or
cookie) cancel the command queue's active or `pending[index]` command: a
download, or an apply that has not begun writing; the speech load shows in
`queue` but answers `false`.

Every route also answers in `GET /openapi.json` (E-2.1, chunk 38a): an
OpenAPI 3.1 document made from the routes themselves. Each route's sign-up
(`Route` in `http/registry.rs`) carries a required `doc` (its operation's
name, three to five sentences, section tag, marks, query parameters,
request body and answers, `http/registry/operation.rs`), with example
bodies in an `examples/` folder beside each area's `routes.rs`; body shapes
come from the Rust types through `schemars`. The committed copy is
`docs/openapi.json`; after changing a route, run `cargo xtask docs` to
refresh it and the page's types (`web/src/types`).
`GET /admin/schema` (E-2.3, milestone 16.39; key or cookie) gives the
settings schema: `gateway.toml` in JSON Schema 2020-12, sent as
`application/schema+json`, made by `docs/config_schema.rs` from the key
lists (`settings/keys/`, each key with its words) and each setting's entry
(default, `x-applies`, hand-edit only, secret), with keys kept with no
effect marked. The entry lists (milestone 16.40) are arrays of objects with
their required keys; an entry's key carries its own default and marks in
the key list (`settings/keys/entries.rs`, `keys/local_model.rs`), and its
`x-applies` comes from the review's rule (`stage/review/rows.rs`). A key
without words, or a custom check without its JSON shape, does not build.
Its committed copy is `docs/config.schema.json`, refreshed by the same
command; the configuration bodies in the OpenAPI document refer to it by
address.
`GET /docs` (E-2.4, milestone 16.43) is the page that shows both: the
page's `docs.html` (with its own `docs.js` and `docs.css`, which draw only
the API view and the notices), served with S-3.13's headers and admitted
like `/config/` (this computer only, no key for the page itself; its reads
need the sign-in cookie, decision 520).

Its modules are `startup` (places, finding the settings file, safeguard, command line, start order, the
waiting launch, the stop, the tray, the registry values (Launch at Login, the installer's speech choice), starting programs that outlive the Gateway), `settings` (with `folders`, `protected` (other apps' private folders, system and credential folders, S-2.19), `scan_dirs` (S-19.16 at start-up), `keys`, `schema`, `values`, `rules`, `expand`, `dot_env`, `first_run`), `discovery` (`gateway.json`, the
instance lock, finding another live Gateway), `http` (the registry, dispatcher and checks, errors), `auth` (the
sign-in link and cookie, the named API keys and the identity proof), `web` (the page's files), `chat` (the chat relay), `llama` (finding and installing
llama.cpp; starting, watching and
stopping model servers, their record and leftovers; the models' states and list), `download` (Hugging
Face), `downloads` (the download manager), `system` (the computer and its cards), `hf` (Hugging Face through the
Gateway), `docs` (the OpenAPI document `GET /openapi.json`, made from each
route's description in the registry, and the settings schema
`GET /admin/schema`), `library` (every local model
and its details), `tunnel` (the public address through Cloudflare:
downloading and running `cloudflared`, decision 618), `progress` and `log`. In
test builds (any build with debug assertions, never `cargo build --release`) it first runs the test safeguard
(`startup::safeguard`, R-41): unless every place it would use is inside the
computer's temporary folder, and it can work out the real home folder, it
stops with a `test safeguard` message. The settings files `--config` and
`RUNVIL_GATEWAY_CONFIG` name are judged before any file is looked at, the
settings file chosen next, and the folders the settings place (`[local]
cache_dir`, `model_storage_dir`, `[hf] cache_dir`, the scan folders) once it is read, before
anything is made there. Other apps' folders (LM Studio's, Ollama's and Hermes', from the home
folder, `OLLAMA_MODELS`, `HERMES_HOME` and `LOCALAPPDATA`) are judged with the first places. Outside-only compatibility tests live
in `gateway-conformance` and the fake outside services in `gateway-fakes`,
not here.
