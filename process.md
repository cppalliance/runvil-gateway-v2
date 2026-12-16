# Gateway process rules

These rules apply only to gateway-v2. Code-shape and engineering rules are in
[AGENTS.md](AGENTS.md); clean-room and source-access rules are in
[clean-room.md](clean-room.md).

The owner is not a developer: report briefly and in plain language. Historical
sprint plans live in [archive/](archive/).

## Checks before a change is done

Run each of these from the repository root, one at a time. All must pass
before every push (there is no CI for the MVP):

```sh
cargo nextest run --locked --workspace --all-features
CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets --all-features
cargo fmt --all --check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo deny check
cargo test -p xtask
```

Then the page's checks (`web/`), also one at a
time, from the repository root:

```sh
(cd web && PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm ci)
(cd web && npm run typecheck)
(cd web && npm run test:unit)
cargo xtask web-check
```

**The browser tests (`npm test`) are switched off** (the owner's order,
2026-11-19; KNOWN-PROBLEMS.md): starting Chrome with a fresh profile made
failed Windows sign-ins and locked the account. `web/playwright.config.ts`
refuses to run unless the owner starts one run with
`node test.ts --owner-approved` (that run's own random token, which the
config checks against the mark `test.ts` writes and removes, so
`npx playwright test` and a variable set or left in a window never count;
the real Hugging Face test needs `--real-hf` on the same line;
`web/tests/harness/switch.ts`), refuses UI mode, debug, headed and
`PWDEBUG` and more than one worker even then, and the pre-push hook
runs them last (the owner's order, 2026-11-21). Full runs may run as needed, one Chrome per run with
the alarm on (the owner's order, 2026-11-21); nothing else may start
Chrome. **Never run
any other Playwright command** (`npx playwright codegen`, `open`, `cr`,
`ff`, `wk`, `screenshot`, `pdf`, `show-report`, `show-trace`, `install`
and the like): they start a browser or server without the config, so the
switch and the guard do not apply. The npm scripts expose none of them. A run
starts Chrome once, on one profile prepared in global setup and shared by
every test, and goes on past failing tests: Chrome is started by global
setup in the runner, and each worker, a new one after a failure included,
only connects to it (`web/tests/harness/global-setup.ts`,
`chrome-profile.ts`, `fixtures.ts`). After Chrome closes, the run's
teardown judges the profile; on any doubt (Chrome cut off,
`Local State` missing or unreadable, an answer other than ours or what
Chrome writes when it skips the check) it writes `web/CHROME-ALARM.txt`,
which stops every later run. `web/CHROME-RUN-UNCHECKED.txt` is there while
a run has not finished its checks, so a run cut off also stops the next.
The profile cannot prove that Chrome made no failed sign-in; only the
owner's look at Windows' Security log (Event 4625) can. Never delete either
file without the owner's OK.

- `npm run test:unit` runs the Node tests (`web/tests/**/*.test.ts`, and
  `web/src/**/<name>.test.ts` beside the page's `<name>.ts`) with Node's
  own test runner, without Chrome: the prepared profile and its alarm, the
  harness's small checks, the page registries, and the page's own logic
  (stores, timers, filters, the fit badge, progress). The pre-push hook runs it. A `.test.ts` file never imports the
  browser fixtures; one in `web/src` imports only `node:` modules and the
  file beside it, and no file imports a test.

- `npm ci` installs the exact versions in `web/package-lock.json`;
  `web/.npmrc` runs no install scripts and prefers npm's cache, so it works
  offline after the first run. npm and the installed Google Chrome are tools
  only (the owner's decision, 2026-11-19): nothing from them goes into the
  Gateway, and no browser is ever downloaded.
- `npm run typecheck` is the TypeScript type check (`tsc --noEmit`, strict)
  of the page (`tsconfig.json`) and of the build script and the browser and
  Node tests, those beside the page's files included (`tsconfig.node.json`).
- `cargo xtask web-check`: no file outside a
  screen's or part's folder (`web/src/screens/<name>/`,
  `web/src/parts/<name>/`) imports it; imports go one way, `core` ←
  `services` (shared state, one store per subject) ← screens and parts, so
  `core` never imports `services`; `registerScreen` and `registerPart`
  are called only in that folder's `register.ts`, and no two screens share
  a hash; every package in `package-lock.json` has an allowed license (the
  list in `deny.toml`) and comes from the npm registry, and `package.json`
  pins exact versions; only `web/tests/harness/fixtures.ts` uses
  Playwright itself (other test files `import type` only), every
  `*.spec.ts` takes `test` from those guarded fixtures and none uses
  `test.fail`; no other file names a way to start or drive a browser,
  overrides the fixtures (`.extend`, `.use`) or calls `.pause`; test files
  import only `node:` modules, Playwright's types and files under
  `web/tests` or `web/src` (Node tests may also import `jsdom`, a
  test-only document for checking the cleaning of model cards); no Node test reaches the fixtures; every test file is a `web/tests/**/*.spec.ts`,
  a `web/tests/**/*.test.ts` or a `web/src/**/<name>.test.ts` beside its
  `<name>.ts`, which a runner runs; and a fresh build
  (`node build.ts`, into a temporary folder) equals the committed
  `web/dist`. After changing the page, run
  `npm run build` in `web` and commit `web/dist`.
- `npm test` runs the browser tests (`web/tests/**/*.spec.ts`) with Playwright
  in the installed Chrome. Each test starts the built Gateway through the
  conformance crate's `browser-gateway` program, in its own temporary
  folder with the test safeguard, and stops it and removes the folder
  afterwards; it fails on any request to a host other than the Gateway and
  the stand-in Workshop (`web/tests/harness/standin.ts`, which copies
  Workshop's panel as `web/WORKSHOP-PANEL.md` describes). A browser test's
  title starts with its spec ID like a Rust test's name (`s20_9_...`), and
  the ID check reads those titles too.

`cargo xtask tidy` prints the architecture-check report.

`cargo xtask harness-tests` runs the Harness client's own tests at the pinned
commit in a temporary checkout (C-17.1, layer 1; see `crates/xtask/README.md`).
It is not part of the list above (it compiles much of Runvil); run it on its
own, never beside another suite.

## Spec IDs and `not-yet-built.txt`

- When `../gateway-spec` is checked out beside this repository, the ID check
  reads `SPEC.md` there and verifies its clean git commit against
  `not-yet-built.txt`; when `../gateway-spec` is absent, the check validates
  test ID names and `not-yet-built.txt` standalone.
- A test covering a spec ID starts its name with the ID in lower case, `-`
  and `.` written `_` (`c3_4_launch_with_workshop_lock_held`); one test may
  name several (`c3_3_c3_5_...`).
- `not-yet-built.txt` lists every ID that is not fully built. A plain line
  (`S-4.1`) is an ID with no test yet. A line
  `C-3.5  partly built: <what is still missing>` is an ID that has a test
  but is only partly built.
- When an ID's first test is written and the ID is fully built, remove its
  line. If it is only partly built, turn its line into a `partly built:`
  line that says exactly what is missing. The owner's rule (2026-11-18): a
  partly built line comes off only when the ID is fully built. The list
  only shrinks.
- The ID check fails when a plain line's ID has a test, when a partly built
  line's ID has none, when a partly built line does not say what is
  missing, and when an ID is listed twice.
- When the spec checkout moves to a new commit, the check fails until the new
  and changed IDs are reviewed and the commit in the list's header updated.

## The two test suites

- The fast suite is `cargo nextest run` (the default profile). It needs no
  graphics card, no model and no network.
- The real-model suite is `cargo nextest run --profile real`. It runs only
  tests inside a module named `real` (full names contain `real::`), one test
  at a time, and its tests are skipped unless their `RUNVIL_GATEWAY_TEST_*`
  variables are set. The fast suite leaves them out.
- **Never run the fast suite and the real-model suite at the same time.** Run
  the fast suite, wait for it to finish, then run the real-model suite.
  Together they load a 16 GB laptop enough to make timing-sensitive steps
  fail.

## Test safety

- Tests use only their own temporary folders (`TestHome` in
  `gateway-conformance`, or a per-test folder in the crate's own tests).
- Test builds of `runvil-gateway` contain the test safeguard: it refuses to
  start unless every folder it would use is inside the temporary folder.
- Never set environment variables on a test process; pass them to the
  started Gateway instead.

## Git hooks

Turn the hooks on once per clone:

```sh
git config core.hooksPath .githooks
```

`pre-commit` runs the formatting check; `pre-push` runs the rest of the list
above, then the page's checks.

## Code rules

- Lints are set once in the root `Cargo.toml`; every crate has
  `[lints] workspace = true`.
- Every public item has a doc comment; every crate has a `README.md`.
- Every library, direct and indirect, uses one of the licenses in
  `deny.toml`.

## The spec

- Where documents disagree, DECISIONS.md wins; its priority order is
  compatibility (COMPATIBILITY.md) first, then SPEC.md and ENHANCEMENTS.md.
- The owner's standing rule, in the owner's words: "I want answers that match
  Studio, but I don't want to make design decisions that could be layered on
  later once the software is done, unless they are must-haves from Vinnie."
  You cannot read Studio: follow the spec. Anything extra goes on the
  "later" list, not into the code.
- When something is unclear or two documents disagree, stop and ask the
  owner in plain language. Neither side wins by default. Never edit the
  spec; when code and spec disagree, ask the owner.
- Required now in every feature, whatever stage it belongs to (spec R-7,
  D-108): blocking cross-site requests (S-3.18), saving settings files
  safely (S-2.33), and the time limits on requests and on calls to other
  servers (S-8.5, S-8.3, S-8.6 and each section's own limits).
- Linux (the owner's decision, 2026-12-04): Andrew is porting the Gateway
  to Linux on his own branch, and his sessions may do Linux work. This
  replaces "Linux waits until the owner talks to Andrew".
- The Gateway and Workshop run independently (the owner's principle,
  2026-11-22). Workshop always needs a Gateway, but the Gateway's life does
  not depend on Workshop's: exiting Workshop leaves the Gateway running,
  with its tray icon visible, except Workshop's File > Exit and "Quit Runvil
  and Gateway", which ask it to stop (spec D-142; the owner, 2026-11-26);
  otherwise the owner stops the Gateway from the tray. The
  Gateway can also run headless (no tray), and Workshop could use a
  different Gateway.
- Historical roadmap order and notes live in `archive/ROADMAP-ORDER.md`,
  `archive/ROADMAP-MENU.md`, `archive/HANDOFF.md`, and `archive/LATER.md`.
- The code organization is the owner's to approve; changes to it go to the
  owner before any code. Exception (the owner, 2026-11-21): splitting files
  inside an existing area needs no approval; just mention it in the summary.
  Ask first only for a new top-level area, or for moving code between areas.
- Stop and ask before going on if: the standing rule doesn't settle a
  decision; something could change the owner's own install, files or
  settings; a download is over 3 GB; or a helper is blocked or fails twice
  at the same thing.

## The page and the owner's mock

- The owner's rule (2026-11-21): the design mock (the gist above,
  promptforge_gateway_ui.html) doesn't cover every screen. Whenever a
  feature needs a screen, menu item or control that isn't in the mock,
  first make a simple sketch of it in the mock's style (a page the owner
  can open and click through), show it to the owner, and wait for the
  owner's OK before building that part of the page. Until then, build only
  the parts behind the scenes (routes, settings, checks, tests).

## Working routine

- Words (the owner's, 2026-11-21): a roadmap item (`archive/ROADMAP-MENU.md`) is a
  "feature" (feature 4, feature 6), never a "chunk"; each day or night run
  is a "sprint", numbered from sprint 8 (the day run of 2026-11-21; that
  night's run is sprint 9).
- One conductor session leads. Helpers run one at a time and never start
  helpers of their own.
- A milestone is done only with passing tests and a short note of what the
  Gateway now does.
- After each milestone, a fresh helper that did not write the code reviews
  it and reports; it does not fix. Clear bugs are then fixed test-first.
- Quick tests and real-model tests never run at the same time.
- End with one plain-language summary for the owner.
- Milestones are numbered per sprint (the owner, 2026-11-22): sprint 12's
  are 12.1, 12.2, …; sprint 13's are 13.1, 13.2, …. Each says which feature
  it belongs to. Never call a group of features a "batch": use the
  group's plain name.
- Every status report and summary ends with a short "Waiting for you"
  list (the owner, 2026-11-22): every question waiting on the owner, each
  in one plain line with the recommendation. If there are none, say
  "Nothing waiting for you."
- When a session passes 80% of its context (the owner, 2026-11-29; was
  70%), finish the current step, commit
  and push, and stop.

## Building

- Rust, edition 2024, toolchain pinned in rust-toolchain.toml.
- Every library (direct and indirect) uses only these licenses: BSL-1.0, MIT,
  MIT-0, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause,
  BSD-3-Clause, ISC, Zlib, MPL-2.0, Unicode-3.0, CDLA-Permissive-2.0,
  CC0-1.0, Unlicense, 0BSD. Never AGPL, GPL, LGPL, SSPL or non-commercial.
  Name each new library with its license and reason.
- Tools, not libraries (the owner's OK, 2026-11-19): npm and the installed
  Google Chrome may run on this laptop for building and testing the page,
  instead of Edge. Nothing from them may end up in the Gateway or its page;
  every library that does must still have one of the licenses above. Do not
  download browsers for the tests. If Chrome can't work for the browser
  tests, stop and tell the owner why. Playwright, a test tool, may carry
  bundled code under Blue Oak 1.0.0 and CC-BY-4.0 (the owner's OK,
  2026-11-19), as a tool only; nothing from it ships.
- Browser tests (the owner's order, 2026-11-21; KNOWN-PROBLEMS.md): full
  browser runs may run as needed, always one Chrome per run, with the alarm
  on; both stay in place for good. If the alarm ever goes off, stop all
  browser runs and tell the owner. Nothing else may start Chrome. The owner
  no longer checks the Security log per run.
- llama.cpp only from github.com/ggml-org/llama.cpp official releases; every
  download is checked against its published checksum.
- There is no CI for the MVP. Before every push, the checks in
  [Checks before a change is done](#checks-before-a-change-is-done) pass on
  this laptop.

## Tests

- Every S-, C- and E- ID has a test whose name starts with the ID (for
  example c3_4_launch_with_workshop_lock_held). IDs not built yet are in
  not-yet-built.txt. Lines go only as work is built; the list grows only
  when the spec adds IDs (record the new spec commit at its top). It is
  empty before the final
  release.
- Compatibility (C-) tests check the Gateway only from outside: they start
  the built executable and use only its routes, files and command line. The
  conformance crate never depends on the Gateway's own code. Exceptions,
  tested inside the code plus by hand: the tray, Launch at Login, and the
  installer's speech setting.
- Tests use only temporary folders, made per test and removed afterwards.
  A test that would touch real settings, model, run or log folders, the real
  Hugging Face cache, another app's folder or the Workshop install must fail
  outright.
- Tests must never cause a failed Windows sign-in or trigger Windows
  authentication in any way (the owner's rule, 2026-11-19, after sprint 4's
  browser tests locked the account; KNOWN-PROBLEMS.md). Before any test
  starts a program that might check the Windows password (a browser, for
  example), prove with the owner that it causes no failed sign-in (done for
  the browser tests: the 2026-11-20 7:51 AM check, KNOWN-PROBLEMS.md). Never
  change Windows settings (lockout rules, accounts, passwords, security
  policies) to get around this.
- Test downloads: at most 3 GB, only with at least 5 GB free, into a
  temporary folder that is deleted and checked to be gone.
- A test that fails once and then passes is not just rerun: record which
  test, what it printed and what else was running in the known-problems list.

## Machine safety

- Never touch any installed Runvil, Gateway or Studio, or their folders,
  including the real ~/.runvil, the Workshop install and the Windows
  registry. The owner makes any change to the Workshop install by hand.
- Never delete anything from the Hugging Face cache or from other apps'
  folders.
- Never stop a process you did not start; stop processes by handle or pid,
  never by name. Ask the owner before restarting anything the owner is
  running.
- Never search the whole computer or the whole home folder.

## Git

- Commit or push nowhere but cprevatte/gateway-v2. Commit and push there
  after each milestone.
