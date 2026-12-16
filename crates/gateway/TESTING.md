# Advanced testing with production code

## Start here

From the repository root, run `cargo xtask test-enhanced`. This runs the
Python runner's contract tests, ordinary Rust properties and regressions,
then Loom, one stage at a time. A failure stops the command and leaves later
stages unrun. Python 3.9 or later and the pinned Rust toolchain are required;
the first Cargo build may fetch dependencies and take several minutes.
No model, browser, nightly toolchain, or fuzzing tool is needed.

| Task | Command |
| --- | --- |
| Run all focused checks | `cargo xtask test-enhanced` |
| List ordinary Rust tests | `cargo xtask test-enhanced --list` |
| Run only concurrency exploration | `cargo xtask test-enhanced --loom` |
| Run only the exhaustive delimiter check | `cargo xtask test-enhanced --filter formal_` |
| Run all checks directly with Python | `python3 crates/gateway/check-robustness.py --all` |

Listing builds the target to obtain its actual test names. Filters matching
no tests and ignored-only selections fail. The command preserves failing
exit codes; the ordinary and Loom builds remain separate so only Loom's
selected test target receives its instrumentation. Passing this command
does not replace the workspace checks in [process.md](../../process.md).

## What is checked

These checks exercise the Gateway's stream splitter and speech-session
registry directly. The focused test target includes their source modules;
there is no second implementation standing in for production code.

| Technique | Question answered | Concrete benefit |
| --- | --- | --- |
| Property testing with Proptest | Do bytes, decoded fields, and repeated parser operations agree with independent models? | Shrinking produces small reproductions for lost bytes, changed values, delayed events, and incorrect resets. |
| Coverage-guided fuzzing with Bolero/libFuzzer | Can malformed or truncated input violate those same properties? | Invalid UTF-8, split delimiters, and truncated events exercise the real parser without needing a server. |
| Loom | Can competing admissions, disconnects, and cleanup drops corrupt the session count? | Explores the production registry's instrumented locks and ownership transfer. |
| Finite-state verification | Does the incremental delimiter recognize exactly the specified event endings? | Exhaustively checks every reachable state pair and every next byte, protecting the linear-time parser rewrite. |

## Run the checks

From the repository root, with Python 3 and the pinned Rust toolchain:

```sh
python3 crates/gateway/check-robustness.py
python3 crates/gateway/check-robustness.py --loom
python3 crates/gateway/check-robustness.py --filter formal_
```

Run these sequentially. The script asks Cargo for the test executable's
actual path. For Loom, it sets `cfg(loom)` only on that target, selecting
Loom's synchronization types in the production registry. It does not
replace Tokio's implementation or enable Loom throughout dependencies.
Before execution it lists the selected tests and rejects an empty selection,
so a misspelled filter cannot produce a successful check. Build, discovery,
and test failures retain their exit status. The runner's subprocess contract
can be checked without Rust or Cargo:

```sh
python3 crates/gateway/check-robustness-tests.py
```

The ordinary tests also run with `cargo test -p gateway --test robustness`
and in the workspace's normal suite. Each generated property uses 512 cases
and fixed seed `0x5eed20261214`; failures print the seed and a shrunk input.
Failure persistence is disabled so ordinary tests never modify source files.
Promote any discovered input into the explicit regression cases.

With `cargo-bolero` installed, run the coverage-guided parser target:

```sh
cargo bolero test sse::tests::s8_1_fuzz_sse -p gateway \
  --profile dev --sanitizer NONE --runs 10000 -S 20261214 \
  --max-input-length 4096 -T 30s \
  --corpus-dir target/fuzz/sse/corpus \
  --crashes-dir target/fuzz/sse/crashes
```

For structured fields, use `sse::tests::s8_1_fuzz_structured_sse` with the
same budgets and separate `target/fuzz/structured-sse/corpus` and
`target/fuzz/structured-sse/crashes` directories. It generates at most 32
fields of 64 payload bytes each, choosing field spellings, LF or CRLF,
and event boundaries. Embedded line breaks become ordinary content so
generated fields reach decoding; arbitrary byte payloads still exercise
invalid UTF-8. The ordinary structured property uses the same oracle.

This uses libFuzzer coverage instrumentation with a fixed seed, input-size
limit, iteration budget, and time budget. It uses the dev profile so the
Gateway's test safeguard remains enabled. `NONE` disables the optional
memory sanitizer, not coverage guidance or assertion checking. For an
AddressSanitizer run, use a compatible nightly toolchain with
`--toolchain nightly --sanitizer address` instead. A seed helps replay a
campaign; a saved failing input is the reliable regression across tool
versions and corpus changes. Keep crashes and minimize them before adding
regression cases. A short clean campaign is evidence, not a proof of safety.

## Production invariants

The splitter updates a small delimiter state once per byte and transfers
each completed event's buffer without shifting later events. Fragmenting a
long event cannot cause repeated scans of its unfinished bytes. Retained
incomplete data is proportional to the unfinished event; there is no
event-size limit in this splitter.

Cleanup owns its registration guard before its first poll. Completion or
cancellation drops that guard exactly once. A live runtime must retain a
closed session's slot until its running passes finish.

## What the checks establish

The byte oracle scans event endings independently, compares emitted events,
and reconstructs every original byte. The structured oracle derives expected
values from generated fields before serialization: empty versus absent data,
one optional separator space, retained tabs and spaces, ignored fields,
case sensitivity, mixed line endings, and invalid UTF-8. It checks both
generated chunking and one-byte fragmentation, with an unfinished tail.

A separate stateful property generates push, take, and inspection operations.
It compares emitted events immediately after every push, emptiness after
every operation, and retained bytes at every take. This detects a parser
that eventually returns the right bytes but delays an event past its boundary.
The generated sequences have at most 64 operations with at most 64 bytes per
push, biased toward delimiters. The raw fuzz target also exercises this
operation oracle. Explicit examples retain partial delimiters, repeated
takes, and empty pushes as ordinary regressions.

The formal check explores the product of the production delimiter state
and a specification retaining the last three relevant bytes. Only carriage
return and line feed distinguish delimiters; other bytes share one class,
but every transition still tries all 256 possible input bytes. The initial
states agree, every reachable transition produces the same answer, and
exploration continues until no new state pair exists. Closure gives an
inductive equivalence argument for arbitrarily long byte sequences, not
merely inputs up to a sampled length. The check visits 71 state pairs and
18,176 transitions. It proves delimiter decisions; allocation failure,
buffer handling, UTF-8 conversion, and the network are outside that proof.

Loom models disconnects and cancelled cleanup as ownership drops. It checks
the real admission, ownership transfer, and release code with Loom locks:
two contenders for the last slot, disconnect racing with reconnect, and
cleanup racing with the old session's destruction. These are finite
scenarios; they do not prove arbitrary thread counts or model TCP and
Tokio scheduling. The Tokio regressions test the actual async adapter:
cancellation before cleanup's first poll and after it has begun waiting,
an interim pass that panics, a blocking final pass that keeps its place,
and cancellation of both pass kinds. Channels establish ordering and
deadlines bound async waits; dropping the release sender unblocks a
blocking pass during assertion unwinding. Existing stream and socket
tests remain necessary for transport behavior.

Sensitivity checks compiled temporary copies of the production modules and
their tests against the built dependencies. Each named regression passed
unchanged before introducing one deliberate defect. All four alterations
compiled and then failed the intended test assertion; a build error or
empty selection was not counted as detection:

| Deliberate defect | Regression that detected it |
| --- | --- |
| Strip all leading whitespace from data values | Structured field examples |
| Leave delimiter state intact after taking pending bytes | Stateful push/take sequence |
| Release registration before cleanup finishes | Interim completion followed by a held final pass |
| Omit cancellation of final passes | Both pass kinds must be cancelled |

These are targeted sensitivity checks, not exhaustive mutation coverage.
The altered copies did not change the working sources. The runner's own
subprocess tests separately reject empty and ignored-only selections and
check build, discovery, execution, and stage-failure propagation.

## Tool references and dependencies

- [Proptest](https://docs.rs/proptest/latest/proptest/): generated strategies
  and shrinking; MIT or Apache-2.0, test-only.
- [Bolero](https://docs.rs/bolero/0.12.0/bolero/): runs the same target under
  libFuzzer; MIT, test-only. This version avoids a dependency conflict with
  the Gateway's TOML parser.
- [Loom](https://docs.rs/loom/0.7.2/loom/): synchronization must use its
  replacement types to be visible to the model; MIT, test-only.

The lightweight formal check uses the standard library and requires no
separate solver. No optional test dependency enters the production build.

## Validation limits in this checkout

`cargo xtask test-enhanced` passes 18 Python runner tests, 16 ordinary Rust
checks, and four Loom scenarios. Formatting, focused Clippy (ordinary and
Loom), and compilation of both fuzz entries pass. No new coverage-guided
campaign was run for this change. The four sensitivity checks above passed.

The unrestricted workspace nextest run was interrupted after 2,854 of 4,092
selected tests ran: 2,803 passed, 45 failed (including six interrupted tests),
and six timed out. The remaining 1,238 selected tests were not run. Existing
failures include Windows junction fixtures on Linux, filesystem-reporting
assumptions, and timing-sensitive checks. Repeated two-minute conformance
timeouts stopped useful progress. An initial sandboxed attempt was stopped
because local socket creation was denied. Neither attempt bypassed the
Gateway's test safeguard. This is not a green workspace result.

Workspace Clippy with warnings denied stops on an unchanged unused import
in an installer test. Workspace documentation stops on unchanged links to
Windows-only installer modules. Structural checks pass 159 tests; the
remaining ID check fails because the sibling `gateway-spec` checkout is
missing. `cargo deny check` cannot run because `cargo-deny` is not installed.
This change adds no dependencies, but the license-policy gate remains
unverified. The full workspace must be green before a push.
