#!/usr/bin/env python3
"""Build and run the focused production-code checks, optionally under Loom."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys


def shell_status(status):
    """Preserve exit codes and report Unix signals using shell conventions."""
    return status if status >= 0 else 128 - status


def run_checks(options, root):
    """Build the requested target, discover matching tests, then run them."""
    if options.workers:
        package, default_filter = "gateway-platform", "worker_property_tests::"
    elif options.loom or options.registry:
        package = "gateway-speech"
        default_filter = "loom_" if options.loom else "realtime_registry::"
    else:
        package, default_filter = "gateway-providers", "sse::"
    target = package.replace("-", "_")
    command = [
        "cargo", "rustc", "--locked", "-p", package, "--lib", "--profile", "test",
        "--message-format=json",
    ]
    if options.loom:
        # Instrument only this test target. Setting cfg(loom) on Tokio and
        # other dependencies would change the scope of the model.
        command.extend(["--", "--cfg", "loom"])
    executable = None
    malformed = False
    with subprocess.Popen(command, cwd=root, stdout=subprocess.PIPE, text=True) as build:
        for line in build.stdout:
            try:
                message = json.loads(line)
                if not isinstance(message, dict):
                    raise ValueError("expected a JSON object")
            except ValueError:
                # Drain the pipe before waiting, including after bad output,
                # so Cargo cannot block on a full stdout buffer.
                malformed = True
                continue
            if message.get("reason") == "compiler-message":
                print(message["message"].get("rendered", ""), end="", file=sys.stderr)
            if (message.get("reason") == "compiler-artifact"
                    and message.get("target", {}).get("name") == target
                    and "lib" in message.get("target", {}).get("kind", [])
                    and message.get("profile", {}).get("test")
                    and message.get("executable")):
                executable = message["executable"]
        status = build.wait()
    if status:
        print(f"Cargo build failed (status {shell_status(status)})", file=sys.stderr)
        return shell_status(status)
    if malformed:
        print("Cargo emitted invalid JSON on stdout", file=sys.stderr)
        return 1
    if executable is None:
        print("Cargo did not produce the robustness test executable", file=sys.stderr)
        return 1
    selected = options.filter or default_filter
    listing = subprocess.run(
        [executable, selected, "--list", "--format", "terse"],
        cwd=root, stdout=subprocess.PIPE, text=True,
    )
    if listing.returncode:
        print(
            f"Test discovery failed (status {shell_status(listing.returncode)})",
            file=sys.stderr,
        )
        return shell_status(listing.returncode)
    names = [line.removesuffix(": test") for line in listing.stdout.splitlines()
             if line.endswith(": test")]
    if not names:
        print(f"No robustness tests match filter {selected!r}", file=sys.stderr)
        return 1
    if options.list:
        print("\n".join(names))
        return 0
    print(f"Running {len(names)} robustness tests (filter {selected!r})", flush=True)
    passed = None
    with subprocess.Popen(
        [executable, selected, "--nocapture"], cwd=root, stdout=subprocess.PIPE, text=True,
    ) as tests:
        for line in tests.stdout:
            print(line, end="", flush=True)
            summary = re.match(r"test result: ok\. (\d+) passed;", line)
            if summary:
                passed = int(summary[1])
        status = shell_status(tests.wait())
    if status:
        print(
            f"Robustness tests failed (status {status})",
            file=sys.stderr,
        )
        return status
    if not passed:
        print("No passing tests were confirmed; ignored-only selections do not count", file=sys.stderr)
        return 1
    return 0


def run_all(root):
    """Stop at the first failed stage; never run competing Cargo commands."""
    stages = [
        ("runner", [sys.executable, str(Path(__file__).with_name("check-robustness-tests.py"))]),
        ("parser", [sys.executable, str(Path(__file__))]),
        ("registry", [sys.executable, str(Path(__file__)), "--registry"]),
        ("workers", [sys.executable, str(Path(__file__)), "--workers"]),
        ("loom", [sys.executable, str(Path(__file__)), "--loom"]),
    ]
    for index, (name, command) in enumerate(stages):
        print(f"[{index + 1}/{len(stages)}] {name}", flush=True)
        status = shell_status(subprocess.run(command, cwd=root).returncode)
        if status:
            print(f"{name} failed (status {status}); later stages were not run", file=sys.stderr)
            return status
    print("All focused checks passed. Full workspace checks are separate.")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--all", action="store_true",
                      help="run runner tests, ordinary checks, then Loom sequentially")
    mode.add_argument("--registry", action="store_true", help="check session ownership and cleanup")
    mode.add_argument("--workers", action="store_true", help="generate log-worker fault sequences")
    mode.add_argument("--loom", action="store_true", help="use Loom synchronization")
    parser.add_argument("--filter", default="", help="select a test-name substring")
    parser.add_argument("--list", action="store_true", help="list matching Rust tests without running them")
    options = parser.parse_args()
    if options.filter.startswith("-"):
        parser.error("--filter must not begin with '-' (it is a test-name substring)")
    if options.all and (options.filter or options.list):
        parser.error("--all cannot be combined with --filter or --list")
    root = Path(__file__).resolve().parents[2]
    try:
        if options.all:
            return run_all(root)
        return run_checks(options, root)
    except OSError as error:
        print(f"Cannot run robustness checks: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("Robustness checks interrupted", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
