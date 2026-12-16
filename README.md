# gateway-v2

gateway v2

A clean-room rewrite of the Runvil Gateway, in Rust. See [AGENTS.md](AGENTS.md)
for the workspace layout and the checks every change passes, and
[archive/PLAN.md](archive/PLAN.md) for the historical porting plan.

Run the focused enhanced tests with `cargo xtask test-enhanced`. It runs the
test runner's own checks, parser properties, exhaustive delimiter checks,
session cleanup regressions, generated log-worker faults, and Loom sequentially. It needs the pinned Rust
toolchain and Python 3.9 or later; the first build may take several minutes.
See [the testing guide](crates/gateway/TESTING.md) for focused commands and
the limits of each check. This supplements the full workspace checks.
