# xtask

`cargo xtask test-enhanced` runs the focused runner checks, parser properties,
exhaustive delimiter verification, session cleanup regressions, generated log-worker faults, and Loom,
sequentially. It requires Python 3.9 or later. Arguments select focused
checks, for example `--loom`, `--filter formal_`, or `--list`; see the
[testing guide](../gateway/TESTING.md). It supplements the workspace checks.

The workspace's architecture checks (R-20), run as ordinary tests with
`cargo test -p xtask`; `cargo xtask tidy` prints the same report. The checks:
every crate inherits the workspace lints; only explicit files on an allowlist
contain `unsafe` (never an entire crate); no doctests (`doctest = false` for
every library); internal `gateway-*` library crates expose a flat facade with
no public submodules or stateful public fields; the workspace crate dependency
DAG has no upward or forbidden
edges (Layer 0 `gateway-platform` has zero workspace dependencies, and neither
`gateway-conformance` nor `gateway-fakes` depends on `gateway` or its internal
library crates); and the ID check
(R-36), which compares the IDs defined in `../gateway-spec` (level-3
headings such as `### S-2.17 ...` in SPEC.md, COMPATIBILITY.md and ENHANCEMENTS.md) with the
test names in the workspace and `not-yet-built.txt`, whose header records the
spec commit it was checked against. A plain line there is an ID with no test
yet, and its ID may not be tested; a line `<ID>  partly built: <what is
missing>` is an ID that has a test but is only partly built, and its ID must
be tested and the line must say what is missing. A partly built line comes
off only when the ID is fully built (the owner's rule). `cargo xtask init-not-yet-built` wrote the
first list and refuses to replace it. It checks the code; it does not build or
run the Gateway.

The specification is available at
[cppalliance/gateway-spec](https://github.com/cppalliance/gateway-spec).
Clone it into `../gateway-spec` and check out the commit recorded in
`not-yet-built.txt` to enable the full spec-ID comparison. The checkout must
be clean. Without it, only the standalone test-ID and list checks run.

`cargo xtask harness-tests` runs the Harness client's own tests unchanged
(COMPATIBILITY C-17.1, layer 1): after checking that at least 5 GiB are free
in the temporary folder, it makes a folder there, fetches `runvil-harness` at
exactly the pinned commit (`1664eaf`, a shallow fetch of that one commit),
runs `cargo test -p harness-gateway-client --locked` in it with its own
`CARGO_TARGET_DIR` and `CARGO_HOME` inside the folder (every crate it
downloads lands there, not in your own Cargo folder), then deletes the folder
and checks it is gone. It first deletes `rgw-harness-tests-<pid>` folders
that an interrupted run left in the temporary folder, when that process is
no longer running. It builds with this workspace's pinned toolchain
(`RUSTUP_TOOLCHAIN`), not the checkout's own pin (1.99), so no other
toolchain is installed. It needs the network and compiles much of Runvil,
so it is not one of the checks before a push; never run it at the same time
as the fast or real-model suite.

`cargo xtask docs` (chunk 38a, E-2.5) refreshes `docs/openapi.json` and the
settings schema `docs/config.schema.json` (E-2.3) from a test Gateway (the conformance helper `openapi-snapshot`) and writes the
page's types, `web/src/types/api.ts` and `routes.ts`, from it. `cargo test
-p xtask` checks every operation in the committed copy (a unique
snake_case name, a description, a tag, examples and its marks,
E-2.2) and that `web/src/types` is what the generator makes; the generated
folder imports nothing.

`cargo xtask web-check` runs the page's checks (`web/`): no file outside a screen's or
part's folder (`web/src/screens/<name>/`, `web/src/parts/<name>/`) imports
it; `web/src/core` never imports `web/src/services` (imports go core,
then services, then screens and parts); `registerScreen` and `registerPart`
are called only in that folder's
`register.ts`, each screen's hash is a plain string and no two screens share
one; every package in `web/package-lock.json` has a license on `deny.toml`'s
allow list and comes from the npm registry, and `web/package.json` pins
exact versions; only `web/tests/harness/fixtures.ts` uses Playwright itself,
every browser test file (`*.spec.ts`) takes `test` from those guarded
fixtures and none uses `test.fail`, no other file names a way to start or
drive a browser, overrides the fixtures or calls `.pause`, test files import
only `node:` modules, Playwright's types and files under `web/tests` or
`web/src`, no Node test (`*.test.ts`) reaches the fixtures, a Node test
in `web/src` imports only `node:` modules and the file beside it, no file
imports a test,
and every test file is one a runner runs (`web/tests/**/*.spec.ts` by
Playwright, `web/tests/**/*.test.ts` and `web/src/**/<name>.test.ts`
beside `<name>.ts` by `npm run test:unit`, which the
pre-push hook runs); and `web/dist` equals a fresh build (`node build.ts`, run
into a temporary folder that is removed and checked gone afterwards). It
needs Node.js and `npm ci` in `web` for the build. The checks that need no
Node.js also run in `cargo test -p xtask`. The ID check also reads the
browser tests' titles (`test("s20_9_...")` in `web/tests/*.spec.ts`).
