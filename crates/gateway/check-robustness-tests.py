#!/usr/bin/env python3
"""Exercise the runner's subprocess contract without compiling Rust."""

import contextlib
import importlib.util
import io
import itertools
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


# Loading the adjacent runner must not create files in the checkout.
sys.dont_write_bytecode = True
SPEC = importlib.util.spec_from_file_location(
    "check_robustness", Path(__file__).with_name("check-robustness.py")
)
RUNNER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RUNNER)
COUNTER = itertools.count()
POPEN = subprocess.Popen

FAKE = '''import json
from pathlib import Path
import sys

root = Path(__file__).parent
config = json.loads((root / "config.json").read_text())
with (root / "calls.jsonl").open("a") as log:
    log.write(json.dumps(sys.argv) + "\\n")
if Path(__file__).stem == "cargo":
    for message in config["messages"]:
        print(message)
    sys.exit(config["build_status"])
if "--list" in sys.argv:
    print(config["listing"])
    sys.exit(config["list_status"])
print(config["summary"])
sys.exit(config["test_status"])
'''


class RunnerTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.gettempdir()) / (
            f"robustness-{self._testMethodName}-{os.getpid()}-{next(COUNTER)}"
        )
        self.root.mkdir()
        self.addCleanup(shutil.rmtree, self.root)
        self.cargo = self.root / "cargo.py"
        self.binary = self.root / "robustness.py"
        self.cargo.write_text(FAKE)
        self.binary.write_text(FAKE)
        self.artifact = {
            "reason": "compiler-artifact",
            "target": {"name": "gateway_providers", "kind": ["lib"]},
            "profile": {"test": True},
            "executable": str(self.binary),
        }
        self.config = {
            "messages": [json.dumps(self.artifact)],
            "build_status": 0,
            "listing": "sse::formal_example: test\nregistry::loom_example: test",
            "list_status": 0,
            "test_status": 0,
            "summary": "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
        }

    def invoke(self, *arguments):
        (self.root / "config.json").write_text(json.dumps(self.config))
        output, errors = io.StringIO(), io.StringIO()

        def launch(command, **options):
            # Route only program names to Python fixtures. The real Popen
            # still exercises pipes, Cargo's JSON, arguments, and exit codes
            # on Windows as well as Unix, without executable shell scripts.
            executable = self.cargo if command[0] == "cargo" else Path(command[0])
            return POPEN([sys.executable, str(executable), *command[1:]], **options)

        with (
            patch.object(sys, "argv", [str(SPEC.origin), *arguments]),
            patch.object(RUNNER.subprocess, "Popen", launch),
            contextlib.redirect_stdout(output),
            contextlib.redirect_stderr(errors),
        ):
            status = RUNNER.main()
        calls_path = self.root / "calls.jsonl"
        calls = [json.loads(line) for line in calls_path.read_text().splitlines()]
        return status, output.getvalue(), errors.getvalue(), calls

    def test_ordinary_run_uses_the_reported_executable(self):
        status, output, errors, calls = self.invoke()
        self.assertEqual(status, 0, errors)
        self.assertIn("Running 2 robustness tests", output)
        self.assertEqual(calls[0][1:], [
            "rustc", "--locked", "-p", "gateway-providers", "--lib", "--profile", "test",
            "--message-format=json",
        ])
        self.assertEqual(calls[1], [str(self.binary), "sse::", "--list", "--format", "terse"])
        self.assertEqual(calls[2], [str(self.binary), "sse::", "--nocapture"])

    def test_registry_selects_the_speech_library_without_loom(self):
        self.artifact["target"]["name"] = "gateway_speech"
        self.config["messages"] = [json.dumps(self.artifact)]
        status, _, errors, calls = self.invoke("--registry")
        self.assertEqual(status, 0, errors)
        self.assertEqual(calls[0][1:], [
            "rustc", "--locked", "-p", "gateway-speech", "--lib", "--profile", "test",
            "--message-format=json",
        ])
        self.assertEqual(calls[1][1], "realtime_registry::")
        self.assertEqual(calls[2][1], "realtime_registry::")

    def test_loom_cfg_applies_only_to_the_selected_target(self):
        self.artifact["target"]["name"] = "gateway_speech"
        self.config["messages"] = [json.dumps(self.artifact)]
        status, _, errors, calls = self.invoke("--loom")
        self.assertEqual(status, 0, errors)
        self.assertEqual(calls[0][-3:], ["--", "--cfg", "loom"])
        self.assertEqual(calls[1][1], "loom_")
        self.assertEqual(calls[2][1], "loom_")

    def test_custom_filter_is_used_for_discovery_and_execution(self):
        status, _, errors, calls = self.invoke("--filter", "formal_")
        self.assertEqual(status, 0, errors)
        self.assertEqual(calls[1][1], "formal_")
        self.assertEqual(calls[2][1], "formal_")

    def test_list_discovers_without_running_tests(self):
        status, output, errors, calls = self.invoke("--list")
        self.assertEqual(status, 0, errors)
        self.assertIn("sse::formal_example", output)
        self.assertEqual(len(calls), 2)

    def test_all_stages_run_sequentially(self):
        with (
            patch.object(RUNNER.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)) as run,
            contextlib.redirect_stdout(io.StringIO()),
        ):
            self.assertEqual(RUNNER.run_all(self.root), 0)
        commands = [call.args[0] for call in run.call_args_list]
        self.assertEqual(len(commands), 5)
        self.assertTrue(commands[0][1].endswith("check-robustness-tests.py"))
        self.assertTrue(commands[1][1].endswith("check-robustness.py"))
        self.assertEqual(commands[2], [*commands[1], "--registry"])
        self.assertEqual(commands[3], [*commands[1], "--workers"])
        self.assertEqual(commands[4], [*commands[1], "--loom"])

    def test_all_stops_at_each_failed_stage(self):
        for failed in range(5):
            with (
                self.subTest(stage=failed),
                patch.object(RUNNER.subprocess, "run", side_effect=[
                    subprocess.CompletedProcess([], 0) for _ in range(failed)
                ] + [subprocess.CompletedProcess([], 23)]) as run,
                contextlib.redirect_stdout(io.StringIO()),
                contextlib.redirect_stderr(io.StringIO()) as errors,
            ):
                self.assertEqual(RUNNER.run_all(self.root), 23)
                self.assertEqual(run.call_count, failed + 1)
                self.assertIn("later stages were not run", errors.getvalue())

    def test_all_rejects_partial_selection(self):
        for selection in (["--filter", "formal_"], ["--list"], ["--loom"], ["--registry"], ["--workers"]):
            with (
                self.subTest(selection=selection),
                patch.object(sys, "argv", [str(SPEC.origin), "--all", *selection]),
                contextlib.redirect_stderr(io.StringIO()),
                self.assertRaises(SystemExit) as failure,
            ):
                RUNNER.main()
            self.assertEqual(failure.exception.code, 2)

    def test_no_matching_tests_is_a_failure(self):
        self.config["listing"] = ""
        status, _, errors, calls = self.invoke("--filter", "typo")
        self.assertEqual(status, 1)
        self.assertIn("No robustness tests match filter 'typo'", errors)
        self.assertEqual(len(calls), 2)

    def test_build_failure_preserves_status_and_diagnostics(self):
        self.config["build_status"] = 101
        self.config["messages"].insert(0, json.dumps({
            "reason": "compiler-message", "message": {"rendered": "compiler error\n"},
        }))
        status, _, errors, calls = self.invoke()
        self.assertEqual(status, 101)
        self.assertIn("compiler error", errors)
        self.assertIn("Cargo build failed", errors)
        self.assertEqual(len(calls), 1)

    def test_discovery_failure_does_not_run_tests(self):
        self.config["list_status"] = 23
        status, _, errors, calls = self.invoke()
        self.assertEqual(status, 23)
        self.assertIn("Test discovery failed", errors)
        self.assertEqual(len(calls), 2)

    def test_test_failure_preserves_status(self):
        self.config["test_status"] = 101
        status, _, errors, calls = self.invoke()
        self.assertEqual(status, 101)
        self.assertIn("Robustness tests failed", errors)
        self.assertEqual(len(calls), 3)

    def test_ignored_only_or_missing_summary_is_not_a_success(self):
        for summary in ("", "test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured;"):
            with self.subTest(summary=summary):
                self.config["summary"] = summary
                status, _, errors, _ = self.invoke()
                self.assertEqual(status, 1)
                self.assertIn("No passing tests were confirmed", errors)

    def test_unrelated_artifact_does_not_replace_the_test_executable(self):
        unrelated = dict(self.artifact, profile={"test": False}, executable="wrong")
        self.config["messages"].append(json.dumps(unrelated))
        status, _, errors, calls = self.invoke()
        self.assertEqual(status, 0, errors)
        self.assertEqual(calls[1][0], str(self.binary))

    def test_missing_artifact_is_a_failure(self):
        self.config["messages"] = []
        status, _, errors, calls = self.invoke()
        self.assertEqual(status, 1)
        self.assertIn("did not produce", errors)
        self.assertEqual(len(calls), 1)

    def test_malformed_build_output_is_a_failure(self):
        for bad_message in ("not JSON", "[]"):
            with self.subTest(message=bad_message):
                self.config["messages"] = [bad_message, json.dumps(self.artifact)]
                status, _, errors, _ = self.invoke()
                self.assertEqual(status, 1)
                self.assertIn("invalid JSON", errors)

    def test_missing_cargo_has_a_concise_diagnostic(self):
        errors = io.StringIO()
        with (
            patch.object(sys, "argv", [str(SPEC.origin)]),
            patch.object(RUNNER.subprocess, "Popen", side_effect=FileNotFoundError("cargo")),
            contextlib.redirect_stderr(errors),
        ):
            self.assertEqual(RUNNER.main(), 1)
        self.assertIn("Cannot run robustness checks: cargo", errors.getvalue())

    def test_filter_cannot_be_interpreted_as_a_test_runner_option(self):
        with (
            patch.object(sys, "argv", [str(SPEC.origin), "--filter=--ignored"]),
            contextlib.redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit) as failure,
        ):
            RUNNER.main()
        self.assertEqual(failure.exception.code, 2)

    def test_signal_status_uses_shell_conventions(self):
        self.assertEqual(RUNNER.shell_status(-15), 143)


if __name__ == "__main__":
    unittest.main()
