#!/usr/bin/env python3
"""Build and run the focused production-code checks, optionally under Loom."""

import argparse
import json
from pathlib import Path
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--loom", action="store_true")
    parser.add_argument("--filter", default="")
    options = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    command = [
        "cargo", "rustc", "--locked", "-p", "gateway", "--test", "robustness",
        "--message-format=json",
    ]
    if options.loom:
        # Instrument only this test target. Setting cfg(loom) on Tokio and
        # other dependencies would change the scope of the model.
        command.extend(["--", "--cfg", "loom"])
    executable = None
    with subprocess.Popen(command, cwd=root, stdout=subprocess.PIPE, text=True) as build:
        for line in build.stdout:
            message = json.loads(line)
            if message.get("reason") == "compiler-message":
                print(message["message"].get("rendered", ""), end="", file=sys.stderr)
            if (message.get("reason") == "compiler-artifact"
                    and message.get("target", {}).get("name") == "robustness"
                    and message.get("executable")):
                executable = message["executable"]
        status = build.wait()
    if status:
        return status
    if executable is None:
        print("Cargo did not produce the robustness test executable", file=sys.stderr)
        return 1
    selected = options.filter or ("loom_" if options.loom else "")
    return subprocess.run([executable, selected, "--nocapture"], cwd=root).returncode


if __name__ == "__main__":
    sys.exit(main())
