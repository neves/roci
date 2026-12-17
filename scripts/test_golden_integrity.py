import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import golden_integrity as golden

CASE = {
    "id": "iam-region-list-one",
    "argv": ["iam", "region", "list"],
    "request": {"path": "/20160918/regions", "reply": [{"name": "us-ashburn-1"}]},
    "stdout": "authentic\n",
    "stderr": "",
    "exitCode": 0,
}
IDENTITY = "tests/cases/iam-region-list.json#iam-region-list-one"


def texts(case=CASE, **overrides):
    data = json.dumps([{**case, **overrides}])
    return {"tests/cases/iam-region-list.json": data}


def capture_returning(stdout="authentic\n"):
    def capture(case):
        return {
            "exitCode": 0,
            "stdout": stdout,
            "stderr": "",
            "requests": [
                {"method": "GET", "path": "/20160918/regions", "headers": {}}
            ],
            "files": {},
        }

    return capture


ALLOW_NONE = {"removal": set(), "uncapturable": set(), "divergence": set()}


class ClassifyTests(unittest.TestCase):
    def test_categories(self):
        diff = golden.classify(texts(), texts(stdout="changed\n"))
        self.assertEqual(diff["expectation"], [IDENTITY])
        diff = golden.classify(texts(), {"tests/cases/iam-region-list.json": "[]"})
        self.assertEqual(diff["removed"], [IDENTITY])
        diff = golden.classify({"tests/cases/iam-region-list.json": "[]"}, texts())
        self.assertEqual(diff["added"], [IDENTITY])

    def test_formatting_only(self):
        pretty = json.dumps([CASE], indent=4)
        diff = golden.classify(texts(), {"tests/cases/iam-region-list.json": pretty})
        self.assertEqual(diff["formatting"], ["tests/cases/iam-region-list.json"])
        self.assertEqual(diff["expectation"], [])

    def test_generated_tsv_identity(self):
        base = {"tests/generated.tsv": 'iam region list\t{"id":"g","argv":[],"stdout":"a"}\n'}
        proposed = {"tests/generated.tsv": 'iam region list\t{"id":"g","argv":[],"stdout":"b"}\n'}
        diff = golden.classify(base, proposed)
        self.assertEqual(diff["expectation"], ["tests/generated.tsv#iam region list"])


class EvaluateTests(unittest.TestCase):
    def test_wrong_expectation_rejected_by_reference(self):
        # Expectation edited to match a deliberately wrong result:
        # ordinary replay would pass, the reference capture rejects.
        diff = golden.classify(texts(), texts(stdout="wrong\n"))
        errors, evidence = golden.evaluate(diff, ALLOW_NONE, capture_returning())
        self.assertEqual(len(errors), 1)
        self.assertIn("stdout", errors[0])
        self.assertEqual(evidence[0]["result"], "capture-rejected")

    def test_authentic_change_passes(self):
        diff = golden.classify(texts(), texts(stdout="authentic\n"))
        # No diff at all needs no capture.
        errors, _ = golden.evaluate(diff, ALLOW_NONE, None)
        self.assertEqual(errors, [])
        diff = golden.classify(texts(stdout="old\n"), texts())
        errors, evidence = golden.evaluate(diff, ALLOW_NONE, capture_returning())
        self.assertEqual(errors, [])
        self.assertEqual(evidence[0]["result"], "capture-verified")

    def test_unreviewed_deletion_fails_reviewed_passes(self):
        diff = golden.classify(texts(), {"tests/cases/iam-region-list.json": "[]"})
        errors, _ = golden.evaluate(diff, ALLOW_NONE, capture_returning())
        self.assertEqual(len(errors), 1)
        self.assertIn("unreviewed deletion", errors[0])
        allowances = {**ALLOW_NONE, "removal": {IDENTITY}}
        errors, _ = golden.evaluate(diff, allowances, capture_returning())
        self.assertEqual(errors, [])

    def test_uncapturable_needs_review(self):
        case = {**CASE, "stdin": "yes\n"}
        diff = golden.classify(texts(), texts(**{"stdin": "yes\n"}))
        errors, _ = golden.evaluate(diff, ALLOW_NONE, capture_returning())
        self.assertEqual(len(errors), 1)
        self.assertIn("uncapturable", errors[0])
        allowances = {**ALLOW_NONE, "uncapturable": {IDENTITY}}
        errors, evidence = golden.evaluate(diff, allowances, capture_returning())
        self.assertEqual(errors, [])
        self.assertEqual(evidence[0]["result"], "uncapturable-reviewed")
        self.assertTrue(case)

    def test_missing_capture_is_error_not_pass(self):
        diff = golden.classify(texts(), texts(stdout="changed\n"))
        errors, _ = golden.evaluate(diff, ALLOW_NONE, None)
        self.assertEqual(len(errors), 1)


class CliTests(unittest.TestCase):
    def test_missing_base_is_incomplete(self):
        script = Path(__file__).parent / "golden_integrity.py"
        result = subprocess.run(
            [sys.executable, str(script)], capture_output=True, text=True
        )
        self.assertEqual(result.returncode, 2)
        self.assertIn("incomplete", result.stderr)

    def test_unchanged_corpus_needs_no_reference(self):
        script = Path(__file__).parent / "golden_integrity.py"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tests" / "cases").mkdir(parents=True)
            (root / "tests" / "cases" / "iam-region-list.json").write_text(
                json.dumps([CASE])
            )
            result = subprocess.run(
                [
                    sys.executable, str(script),
                    "--base", str(root), "--proposed", str(root),
                    "--reference-python", "/nonexistent/python",
                ],
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("no reference execution needed", result.stdout)


if __name__ == "__main__":
    unittest.main()
