# Advanced testing with production code

These checks exercise the Gateway's stream splitter and speech-session
registry directly. The focused test target includes their source modules;
there is no second implementation standing in for production code.

| Technique | Question answered | Concrete benefit |
| --- | --- | --- |
| Property testing with Proptest | Do arbitrary bytes and valid Unicode events survive arbitrary network chunking? | Shrinking produces small reproductions for lost bytes, changed events, and incorrect parser resets. |
| Coverage-guided fuzzing with Bolero/libFuzzer | Can malformed or truncated input violate those same properties? | Invalid UTF-8, split delimiters, and truncated events exercise the real parser without needing a server. |
| Loom | Can competing admissions, disconnects, and cleanup drops corrupt the session count? | Explores the production registry's instrumented locks and ownership transfer. |
| Finite-state verification | Does the incremental delimiter recognize exactly the specified event endings? | Exhaustively checks every reachable state pair and every next byte, protecting the linear-time parser rewrite. |

## Run the demonstrations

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

This uses libFuzzer coverage instrumentation with a fixed seed, input-size
limit, iteration budget, and time budget. It uses the dev profile so the
Gateway's test safeguard remains enabled. `NONE` disables the optional
memory sanitizer, not coverage guidance or assertion checking. For an
AddressSanitizer run, use a compatible nightly toolchain with
`--toolchain nightly --sanitizer address` instead. A seed helps replay a
campaign; a saved failing input is the reliable regression across tool
versions and corpus changes. Keep crashes and minimize them before adding
regression cases. A short clean campaign is evidence, not a proof of safety.

The validation campaign completed 10,000 executions in seven seconds with
no failure, starting from LF, CRLF, invalid-UTF-8, and truncated-event seed
files. Its generated corpus remained small; the 4 KiB maximum is a limit,
not a claim that every length or event shape was explored. The ordinary
property tests and the separate fragmented-input comparison exercise larger
inputs as well.

## What changed and why

The old splitter searched the whole pending event on every chunk and
shifted remaining bytes after each extracted event. A long event arriving
one byte at a time therefore needed quadratic work. The splitter now
updates a small delimiter state once per byte and transfers each completed
event's buffer without shifting later events. Retained incomplete data is
still proportional to the unfinished event: this change does not introduce
an event-size limit.

An optimized local comparison used a 16 KiB unfinished event, delivered one
byte at a time, five repetitions, and checked that both implementations
returned the original bytes. It measured 4.42 seconds before and 0.45
milliseconds after. These are observations from one machine, not pass/fail
thresholds or a general throughput claim.

The shutdown regression reproduced an actual slot leak before the fix:
the registry counted one session after its runtime was dropped, when it
should count zero. Cleanup previously released the slot only at the end of
its async body. It now owns the registration guard before its first poll;
completion or cancellation drops that guard exactly once. Existing tests
still require a live runtime to retain a closed session's slot until its
running passes finish.

## What the checks establish

The property oracle scans event endings independently, checks emitted
events against the specification, reconstructs every original byte, and
checks reset after taking an incomplete event. Structured cases separately
check Unicode and multiline `data:` values. Fuzzing uses the same byte and
chunk oracle, including one-byte fragmentation.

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
Tokio scheduling. The separate Tokio shutdown regression tests the actual
async adapter, including cancellation before its first poll. Existing
stream and socket tests remain necessary for transport behavior.

An independent review found a weakness in the initial reset property:
ordinary text following `take()` erased stale delimiter state before the
assertion could detect it. The property now immediately feeds a line feed,
and explicit regressions cover both partial delimiters.

As a sensitivity check, a temporary copy of the registry deliberately
released its lock between checking capacity and incrementing the count.
Loom rejected it by admitting two contenders into the last slot. This was
an intentionally introduced defect, not a claim that production had that
race. The working tree retains the atomic check and increment.

A second temporary mutation removed the parser's reset in `take()`.
Proptest rejected it and shrank the input to `[10]` (one line feed), with
an empty chunk-size list. The fixed parser passes that regression.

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

The focused runner passes nine ordinary tests and four Loom scenarios.
The workspace nextest run was interrupted after 2,844 of 4,078 selected
tests ran: 2,792 passed and 52 failed, including six interrupted tests.
All new ordinary tests passed in that run. Unchanged failures include
Windows junction fixtures invoking `cmd /C mklink` on Linux. Conformance
launches also fail when the test safeguard identifies the redirected home
as the real home. The safeguard was not changed or bypassed. The remaining
1,234 selected tests were not run; this is not a green workspace result.

Formatting and focused Clippy checks pass, including the Loom-only code.
Workspace Clippy with warnings denied stops on unchanged unused imports in
installer and tooling tests. Workspace documentation stops on unchanged
links to Windows-only installer modules. Structural checks pass 159 tests;
the remaining ID check fails because the sibling `gateway-spec` checkout
is missing. `cargo deny check` cannot run because `cargo-deny` is not
installed. The declared licenses of all 35 added dependency packages were
checked against the allowed list, but that does not replace cargo-deny's
full dependency-policy and advisory checks.
