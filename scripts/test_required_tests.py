import subprocess
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import required_tests

SCRIPT = Path(__file__).parent / "required_tests.py"

PASSING = """running 2 tests
test startup_smoke ... ok
test store::tests::refresh_preserves_other_profiles_and_protects_files ... ok
ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified
test result: ok. 2 passed; 0 failed; 1 ignored
"""


def run_wrapper(output, *args):
    code = f"import sys; sys.stdout.write({output!r})"
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args, "--", sys.executable, "-c", code],
        capture_output=True,
        text=True,
    )


class VerifyTests(unittest.TestCase):
    def test_named_tests_and_marker_pass(self):
        errors = required_tests.verify(
            PASSING,
            ["startup_smoke", "refresh_preserves_other_profiles_and_protects_files"],
            ["ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified"],
            2,
        )
        self.assertEqual(errors, [])

    def test_zero_match_rejected(self):
        errors = required_tests.verify(PASSING, ["nonexistent_test"], [], 1)
        self.assertEqual(len(errors), 1)
        self.assertIn("did not execute", errors[0])

    def test_ignored_only_rejected(self):
        output = (
            "test startup_benchmark ... ignored\n"
            "test result: ok. 0 passed; 0 failed; 1 ignored\n"
        )
        errors = required_tests.verify(output, ["startup_benchmark"], [], 1)
        self.assertTrue(any("ignored" in error for error in errors))
        self.assertTrue(any("fewer than" in error for error in errors))

    def test_missing_marker_rejected(self):
        errors = required_tests.verify(PASSING, [], ["NOPE"], 1)
        self.assertEqual(len(errors), 1)
        self.assertIn("marker", errors[0])


class WrapperCliTests(unittest.TestCase):
    def test_success_exit_zero(self):
        result = run_wrapper(PASSING, "--expect", "startup_smoke")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("required tests verified", result.stdout)

    def test_cargo_success_but_missing_test_exits_one(self):
        result = run_wrapper(PASSING, "--expect", "does_not_exist")
        self.assertEqual(result.returncode, 1)
        self.assertIn("did not execute", result.stderr)

    def test_runner_failure_status_preserved(self):
        code = "import sys; print('test x ... FAILED'); sys.exit(101)"
        result = subprocess.run(
            [
                sys.executable, str(SCRIPT), "--expect", "x", "--",
                sys.executable, "-c", code,
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 101)


if __name__ == "__main__":
    unittest.main()
