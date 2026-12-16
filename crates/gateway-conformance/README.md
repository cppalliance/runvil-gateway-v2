# gateway-conformance

Outside-only tests of the Gateway. It starts the built `runvil-gateway`
executable as a separate process in a temporary home and checks it only
through its routes, files and command line, never through the `gateway`
crate's code (it must not depend on that crate; `cargo test -p xtask` checks
this). The library part is the harness: a temporary folder per test (named
from the test, the process id and a counter, removed and checked gone
afterwards), an environment with every folder variable pointed into it and
the variables of REQUIREMENTS R-42 cleared (GitHub set to an address nothing
answers at, `NO_GITHUB`, unless a test starts the fake GitHub), a refusal to start a Gateway
unless every folder it would use is inside that folder, a settings file
written when a test has none (Hugging Face at `NO_HF`, an address nothing
answers at, and no models, with `gateway.state.toml` selecting the profile
`default` as a first run does; `select_profile` writes one for a test's own
settings file) and a refusal to start a Gateway whose settings
file names a Hugging Face address off this computer, or none
(`GatewayCommand::first_run` lets the Gateway write its own first-run file
only when it can find no model server program, so nothing is downloaded), and stopping only the
processes it started, by handle. The executable lookup uses absolute paths supplied by Cargo or nextest when
available, then probes the Gateway's test safeguard before using it. When
nextest does not supply a binary, the fallback build uses the same workspace
and feature selection as the full test run, avoiding per-test rebuilds with
conflicting dependency features. Other callers build the requested program
and read its path from Cargo's artifact report. `fake_exe` uses the same
lookup for the fake programs of `gateway-fakes` (a dev-dependency). A Gateway can be started with its output
collected, or as Workshop starts it (`GatewayCommand::like_workshop`: no
arguments, standard streams sent to null, detached in a new process group,
but kept in the test runner's job; `with_workshops_exact_flags` also breaks
away from the job as Workshop does, for the one test that checks it), or with no home folder
(`without_home`: `USERPROFILE` and `HOME` left out, only the temporary
folders checked, no settings file written; the old bug runvil-gateway#2), or through the
`ctrl-c` helper (`in_own_console`, for the Ctrl+C test of S-1.24: on Windows a console
and a new process group of their own, led by the helper; `RunningGateway::ctrl_c` asks it
to send Ctrl+C to that group only, never to group 0, after checking only it and the
Gateway share the console; when the harness stops it, it stops its Gateway by handle).
That helper, `src/bin/ctrl-c.rs`, is the only file of this crate allowed `unsafe` code
(the Windows console calls; the owner's OK, 2026-11-21). It also has a raw
HTTP client that frames answers by `Content-Length` as Workshop's discovery
code does, reads chunked bodies, and sends `POST /shutdown` byte for byte as
Workshop does, and sends JSON `POST`s such as chats (`http`); an event-stream
reader (for `GET` or a JSON `POST`, `EventStream`) that splits blocks as
Workshop's decoder does (`events`); and helpers that read `gateway.json`,
wait for it to go live and take a file lock as Workshop does (`discovery`).
The Harness client suite (C-17.1, layer 2; `tests/models/harness_client.rs`
and `harness_errors.rs`) drives Runvil's real chat client,
`harness-gateway-client` pinned to Workshop's commit `1664eaf`, against the
built Gateway with the fake llama-server behind it: streamed rounds with
thinking and tool calls, errors before and during a stream and how the
client classifies them, a long wait covered by keep-alives, a model still
loading, and the model list through `fetch_model_catalog` and
`GatewayBroker`. Its web search part (`tests/web_search/harness.rs`)
drives the client's `GatewaySearch` against the built Gateway with the fake
search provider behind it. The client's own tests (layer 1) run with
`cargo xtask harness-tests`.
The first-run tests (`tests/download/first_run.rs`) check the first-run
file's model from outside: it is listed with at least the 32,768-token
context Workshop's chat agent needs (`min_context: 32768` in Workshop's
`crates/workshop/agents/agents/chat.md`), and a `gateway.toml` deleted on
its own is written afresh while the model, its download record and the
llama.cpp install are used again, nothing downloaded or installed. Each
first run there finds no model server program; the test then adds the fake
Hugging Face's address to the file the Gateway wrote.
The program `openapi-snapshot <document file> <schema file>` (for
`cargo xtask docs`, E-2.5) starts one Gateway with this harness, writes
its `GET /openapi.json` and `GET /admin/schema` to the two files as they
came, stops it by its handle and removes the folder, checked
gone.
The program `browser-gateway` starts one Gateway for one browser test
(`web/tests`, R-72) with this harness: a `TestHome`, the test environment,
the place check and the safeguard. It prints one line of JSON (`port`,
`api_key`, `pid`, `root`) once the Gateway is live, and when its standard
input ends it stops the Gateway by its handle, removes the folder, checks it
is gone and prints `{"stopped": true}`. It runs as a relay plus a serving
copy of itself, so that a test runner ended outright (Node.js ends the
programs it started, but not their children) still leaves no Gateway or
folder behind: the copy sees its input end and cleans up. With
`--real-hf` (the one browser test against the real Hugging Face,
`web/tests/real-hf.spec.ts`) its settings name `https://huggingface.co` and
it asks for the real network, so it starts nothing unless
`RUNVIL_GATEWAY_TEST_NETWORK=1`; GitHub stays unreachable and every folder
check and the safeguard still run.
The fake outside services are in `gateway-fakes`; the Gateway's own unit
tests are in `gateway`.

## The real-model suite

`tests/models/real.rs`, `real_chat.rs` and `real_harness.rs` (module
`real`) check the built Gateway against a real llama-server and a real
model: the model server starts with the options its build's help lists and
is listed with its context and thinking; a plain and a streamed chat;
thinking on and off; a tool call; keep-alives while a long prompt is read;
a prompt too long for the context; and the Harness client's streamed
rounds. Each test has its own temporary home and checks shapes, not the
model's wording. They are skipped unless both variables are set:

1. Run the fast suite first and wait for it to finish; never run both at
   once.
2. Make one new folder under `%TEMP%` and download into it only:
   `llama-b12503-bin-win-vulkan-x64.zip` from the official `b12503` release
   of `ggml-org/llama.cpp`, checked against the digest in `archive/PLAN.md` before it
   is unpacked, and `Qwen3-1.7B-Q4_K_M.gguf` from `ggml-org/Qwen3-1.7B-GGUF`,
   checked against the SHA-256 Hugging Face publishes for it. Never use the
   real Hugging Face cache or an installed llama.cpp.
3. Set `RUNVIL_GATEWAY_TEST_LLAMA_SERVER` to the unpacked `llama-server.exe`
   and `RUNVIL_GATEWAY_TEST_GGUF` to the model file, then run
   `cargo nextest run --profile real` (one test at a time; about two
   minutes on the owner's laptop).
4. Delete the folder and check it is gone.

`real_downloads.rs` is a first run on the real network, with its own
switch: with `RUNVIL_GATEWAY_TEST_NETWORK=1` on the test runner (REQUIREMENTS
R-47), it starts the Gateway in a temporary home whose settings name
`ggml-org/Qwen3-1.7B-GGUF:Q4_K_M` and no Hugging Face address, with no
llama-server it could find. The Gateway installs the pinned llama.cpp build
from the real GitHub and downloads the model from the real Hugging Face
(about 1.32 GB in all, into the test's home; the test refuses to start with
less than 5 GB free). The test checks both downloads in `/admin/status` and
`/admin/progress`, the model list and one streamed chat, then stops the
Gateway, starts it again in the same home and checks nothing is downloaded.
Only this test asks the harness for the real network
(`GatewayCommand::real_network`, refused without the switch); folders are
checked and the test build's safeguard runs as for every test. Run it on
its own, never beside another suite:
`RUNVIL_GATEWAY_TEST_NETWORK=1 cargo nextest run --profile real -E
'test(/real_network/)'` (about a minute here).
