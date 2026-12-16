#!/usr/bin/env python3
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from performance import BenchmarkError, measure, summarize

SCRIPT = Path(__file__).parent / "performance.py"


def fake_executable(directory, body):
    path = Path(directory) / "fake-roci"
    path.write_text("#!/bin/sh\n" + body)
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return str(path)


def run_cli(*argv):
    return subprocess.run(
        [sys.executable, str(SCRIPT), *argv],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )


class SummarizeTests(unittest.TestCase):
    def test_median_spread_and_percentile(self):
        summary = summarize([10.0, 1.0, 2.0, 3.0, 100.0])
        self.assertEqual(summary["count"], 5)
        self.assertEqual(summary["median_ms"], 3.0)
        self.assertEqual(summary["min_ms"], 1.0)
        self.assertEqual(summary["max_ms"], 100.0)
        self.assertEqual(summary["spread_ms"], 99.0)
        self.assertEqual(summary["p95_ms"], 100.0)

    def test_empty_samples_rejected(self):
        with self.assertRaises(BenchmarkError):
            summarize([])


class StartupTests(unittest.TestCase):
    def test_valid_samples_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 0.0.1\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "5", "--warmups", "2",
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            result = json.loads(proc.stdout)
            self.assertEqual(result["benchmark"], "startup")
            self.assertEqual(len(result["samples_ms"]), 5)
            self.assertEqual(result["summary"]["count"], 5)
            self.assertEqual(result["binary"]["bytes"], os.path.getsize(binary))

    def test_wrong_version_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 9.9.9\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("benchmark failed", proc.stderr)
            self.assertEqual(proc.stdout, "")

    def test_failing_executable_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 0.0.1; exit 3\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("exited 3", proc.stderr)

    def test_stderr_output_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo 0.0.1; echo noise >&2\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("stderr", proc.stderr)

    def test_timeout_rejected_not_fast_sample(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "sleep 5; echo 0.0.1\n")
            proc = run_cli(
                "startup", "--binary", binary, "--expected-version", "0.0.1",
                "--samples", "3", "--warmups", "0", "--timeout", "0.2",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("timed out", proc.stderr)
            self.assertEqual(proc.stdout, "")

    def test_missing_executable_rejected(self):
        proc = run_cli(
            "startup", "--binary", "/nonexistent/roci",
            "--expected-version", "0.0.1", "--samples", "1", "--warmups", "0",
        )
        self.assertEqual(proc.returncode, 1)

    def test_measure_validates_warmups_too(self):
        with self.assertRaises(BenchmarkError):
            measure(
                [sys.executable, "-c", "raise SystemExit(1)"],
                dict(os.environ),
                warmups=1,
                samples=1,
                timeout_s=5,
                validate=lambda proc: (_ for _ in ()).throw(
                    BenchmarkError("bad")
                ) if proc.returncode else None,
            )


class HelpTests(unittest.TestCase):
    def test_wrong_help_page_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(
                tmp, "echo 'Usage: oci [OPTIONS] [COMMAND] [ARGS]...'\n"
                "echo 'oci iam user list'\n",
            )
            proc = run_cli(
                "help", "--binary", binary,
                "--case", "generated iam availability-domain list",
                "--samples", "2", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("missing", proc.stderr)

    def test_misspelled_path_fixture_rejected(self):
        # A binary answering a misspelled path with an error page must not
        # be accepted as the intended help, however fast it exits.
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(
                tmp, "echo \"No such command 'availabilty-domain'\" >&2; exit 2\n",
            )
            proc = run_cli(
                "help", "--binary", binary,
                "--case", "generated iam availability-domain list",
                "--samples", "2", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)

    def test_side_effects_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(
                tmp,
                "mkdir -p \"$HOME/.oci\"; touch \"$HOME/.oci/config\"\n"
                "echo 'Usage: oci [OPTIONS] [COMMAND] [ARGS]...'\n"
                "echo 'oci iam user list'\n",
            )
            proc = run_cli(
                "help", "--binary", binary, "--case", "root",
                "--samples", "2", "--warmups", "1",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("created files", proc.stderr)

    def test_unknown_case_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_executable(tmp, "echo hi\n")
            proc = run_cli(
                "help", "--binary", binary, "--case", "nope",
                "--samples", "1", "--warmups", "0",
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("unknown help case", proc.stderr)


if __name__ == "__main__":
    unittest.main()
