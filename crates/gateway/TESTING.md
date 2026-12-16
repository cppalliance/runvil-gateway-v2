# Advanced testing with production code

## Start here

From the repository root, run `cargo xtask test-enhanced`. This runs the
Python runner's contract tests, parser properties, session cleanup checks,
generated log-worker fault sequences, then Loom, one stage at a time. A failure stops the command and leaves later
stages unrun. Python 3.9 or later and the pinned Rust toolchain are required;
the first Cargo build may fetch dependencies and take several minutes.
No model, browser, nightly toolchain, or fuzzing tool is needed.

| Task | Command |
| --- | --- |
| Run all focused checks | `cargo xtask test-enhanced` |
| List parser tests | `cargo xtask test-enhanced --list` |
| Run session cleanup regressions | `cargo xtask test-enhanced --registry` |
| Generate log-worker fault sequences | `cargo xtask test-enhanced --workers` |
| Run only concurrency exploration | `cargo xtask test-enhanced --loom` |
| Run only the exhaustive delimiter check | `cargo xtask test-enhanced --filter formal_` |
| Run all checks directly with Python | `python3 crates/gateway/check-robustness.py --all` |

Listing builds the target to obtain its actual test names. Filters matching
no tests and ignored-only selections fail. The command preserves failing
exit codes; the ordinary and Loom builds remain separate so only Loom's
selected test target receives its instrumentation. Passing this command
does not replace the workspace checks in [process.md](../../process.md).

## What is checked

These checks exercise the Gateway's stream splitter, speech-session
registry, and log workers directly in their owning libraries:
`gateway-providers`, `gateway-speech`, and `gateway-platform`. The runner compiles native library test targets; there is
no copied production implementation or source-module wrapper.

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
python3 crates/gateway/check-robustness.py --registry
python3 crates/gateway/check-robustness.py --workers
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

The ordinary tests also run with `cargo test -p gateway-providers --lib`
and `cargo test -p gateway-speech --lib`, and in the normal workspace suite. Each parser property uses 512 cases
and fixed seed `0x5eed20261214`; failures print the seed and a shrunk input.
Failure persistence is disabled so ordinary tests never modify source files.
Promote any discovered input into the explicit regression cases.

With `cargo-bolero` installed, run the coverage-guided parser target:

```sh
cargo bolero test sse::property_tests::s8_1_fuzz_sse -p gateway-providers \
  --profile dev --sanitizer NONE --runs 10000 -S 20261214 \
  --max-input-length 4096 -T 30s \
  --corpus-dir target/fuzz/sse/corpus \
  --crashes-dir target/fuzz/sse/crashes
```

For structured fields, use `sse::property_tests::s8_1_fuzz_structured_sse` with the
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

## Generated worker failures

[PR #4](https://github.com/cppalliance/runvil-gateway-v2/pull/4) introduced
`blocking_task_panic_is_reported_distinctly_from_timeout`. The enhanced checks
extend that example with generated sequences of real worker operations.
Proptest varies listing, reading, and exporting; caller completion, timeout,
and cancellation; worker success or panic; and competing export requests.
The expected result follows from these inputs, independently of the worker's
internal error mapping. A failure shrinks to the sequence that exposes it.

Channel gates hold the worker while the caller times out or is cancelled.
An export must remain busy until its worker finishes, including a worker
that panics after its caller has left. Every round also requires a successful
export on the same service afterwards. Read timeouts must preserve the
requested source identity. Independent watchdogs bound observation and release
channels drop during assertion unwinding, so a broken timeout or assertion
cannot leave the test's blocking worker waiting forever.

The ordinary property uses 64 cases of up to eight rounds with fixed seed
`0x5eed20261216`. The same assertions accept byte-decoded sequences for
coverage-guided fuzzing:

```sh
cargo bolero test log::sources::sources_worker_property_tests::s21_9_s21_10_fuzz_worker_fault_sequences \
  -p gateway-platform --profile dev --sanitizer NONE \
  --runs 1000 -S 20261216 --max-input-length 8 -T 30s \
  --corpus-dir target/fuzz/log-workers/corpus \
  --crashes-dir target/fuzz/log-workers/crashes
```

These checks cover workers that have started. They do not model runtime
shutdown or indefinitely blocked operating-system I/O. Injected worker panics
are expected; the property checks the returned classification and recovery.

## Production invariants

The splitter updates a small delimiter state once per byte and transfers
each completed event's buffer without shifting later events. Fragmenting a
long event cannot cause repeated scans of its unfinished bytes. Retained
incomplete data is bounded by the configured event-size limit (16 MiB by
default). Rejecting an oversized event resets delimiter recognition and
pending bytes. LF, CRLF, lone CR, and mixed consecutive line endings are
preserved; a trailing CR waits for the next byte to resolve ambiguity.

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

The formal check explores the product of the incremental delimiter state
and an independent line-break scanner, trying all 256 possible bytes at
every reachable state pair. It checks both emission before a non-LF byte
that resolves a trailing CR and emission after the current byte. Closure
establishes equivalence of delimiter decisions for arbitrary byte sequences.
The proof does not cover allocation, buffer handling, caps, UTF-8 conversion,
or transport; ordinary and generated tests cover those parser operations.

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

Sensitivity checks temporarily introduced two defects in the production log
worker code, one at a time, after the unchanged property passed. Both altered
versions compiled and failed the property; Proptest shrank each failure to a
single operation. The original production source was restored after each run.

| Deliberate defect | Shrunk counterexample |
| --- | --- |
| Report a worker panic as a timeout | List; caller waits; worker panics. The model requires `LogTaskPanicked`, but receives a timeout. |
| Keep the export guard with the caller instead of the worker | Export; caller deadline expires; worker remains held. The export slot is released too early. |

These are targeted sensitivity checks, not exhaustive mutation coverage. The
runner's subprocess checks also reject empty and ignored-only selections and
preserve build, discovery, execution, and stage-failure exit codes.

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

## Validation status

The merged branch passes `cargo xtask test-enhanced`: 19 Python runner
checks, 23 parser checks, seven session cleanup checks, the generated worker
property, and four Loom scenarios. The delimiter check covers 63 reachable
state pairs and 16,128 byte transitions. Workspace Clippy passed with warnings
denied. Both worker sensitivity mutations above were detected and shrank to
single-operation counterexamples.

Bounded coverage-guided campaigns passed: 10,000 raw parser executions,
7,446 structured parser executions, and 102 worker sequences. The latter two
reached their 30-second time budget before the iteration budget. These are
short campaigns, not exhaustive coverage.

Full Linux workspace validation is still in progress at this checkpoint.
The last full run completed 4,096 tests: 4,040 passed, 56 failed, and 26 were
skipped. After correcting native path fixtures and platform-specific
expectations, all 317 selected library, found-library conformance, and scan
configuration tests pass. Workspace Clippy and formatting pass. Cache-row
fixtures now build native paths beneath the machine's temporary directory
with `PathBuf::join`, pass environment values as `OsString`, and never read or
create those synthetic folders. Windows path-syntax checks remain explicit.

This checkpoint is not a green workspace result: remaining conformance and
swap-installer failures still need work, including Linux child-process
cleanup after abrupt Gateway termination. Dependency checks pass after the
Serde patch updates; documentation and web checks are pending.

All 149 structural tests pass with a clean sibling checkout of
[cppalliance/gateway-spec](https://github.com/cppalliance/gateway-spec) at the
pinned commit `04416499b7f6c456f69795b493c2fc24b1677ab3`. This includes the
full spec-ID comparison, rather than only the standalone checks; it verifies
ID accounting, not complete behavioral conformance. Browser and real-model
tests are not part of this verification.
