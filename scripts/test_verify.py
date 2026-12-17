import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import verify


def result(name, required, outcome):
    return verify.Result(verify.Stage(name, required), outcome)


class AggregateTests(unittest.TestCase):
    def test_all_required_passed_advisory_anything(self):
        results = [result("a", True, verify.PASSED),
                   result("b", True, verify.INAPPLICABLE),
                   result("c", False, verify.FAILED),
                   result("d", False, verify.SKIPPED)]
        self.assertEqual(verify.aggregate(results), 0)

    def test_missing_skipped_failed_required_never_success(self):
        for outcome in (verify.FAILED, verify.MISSING, verify.SKIPPED):
            results = [result("a", True, verify.PASSED),
                       result("b", True, outcome)]
            self.assertEqual(verify.aggregate(results), 1, outcome)


class PlanTests(unittest.TestCase):
    def test_plan_composes_existing_entry_points_once(self):
        plan = verify.build_plan(Path("/repo"))
        names = [s.name for s in plan]
        self.assertEqual(names.count("local-ci"), 1)
        for name in ("prerequisites", "architecture-boundaries",
                     "documentation-references", "generated-pairs",
                     "agent-rules", "agent-evals-validate",
                     "dependency-governance", "golden-integrity"):
            self.assertIn(name, names)
            stage = plan[names.index(name)]
            self.assertTrue(stage.required, name)
            self.assertTrue(stage.reproduce, name)
        for name in ("comment-quality", "live-agent-evaluations",
                     "research-tools"):
            self.assertFalse(plan[names.index(name)].required, name)
        dependency = plan[names.index("dependency-governance")]
        self.assertIn("--offline", dependency.command)

    def test_golden_inapplicable_only_when_corpus_unchanged(self):
        clean = verify.build_plan(Path("/repo"), corpus_changed=False)
        golden = [s for s in clean if s.name == "golden-integrity"][0]
        self.assertIn("Python-free", golden.inapplicable_reason)
        dirty = verify.build_plan(Path("/repo"), corpus_changed=True)
        golden = [s for s in dirty if s.name == "golden-integrity"][0]
        self.assertEqual(golden.inapplicable_reason, "")
        self.assertIsNone(golden.command)  # missing base => missing
        based = verify.build_plan(Path("/repo"), base_ref="origin/main")
        golden = [s for s in based if s.name == "golden-integrity"][0]
        self.assertIn("origin/main", golden.command)


class EvidenceTests(unittest.TestCase):
    LOG = ("9441 of 9441 cases passed, 0 remaining\n"
           "9231 verified leaves, 0 request-only, 12 error-only, "
           "25 engine features, 0 untested\n"
           "9397 pinned leaves, 0 without a manifest entry\n"
           "ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified\n"
           "TOTAL  100 0 100.00% 10 0 100.00% 50 0 100.00%\n")

    def test_parse_and_completeness(self):
        evidence = verify.parse_ci_evidence(self.LOG, {"passed": 9441})
        self.assertEqual(evidence["manifest_cases_total"], 9441)
        self.assertTrue(evidence["token_exercise"])
        self.assertIn("coverage_total_row", evidence)
        self.assertTrue(verify.evidence_complete(evidence))

    def test_manifest_counts_reconcile_from_summary_totals(self):
        log = ("ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified\n"
               "TOTAL  100 0 100.00%\n")
        summary = {"status": "passed", "totals": {
            "cases": 9575, "cases_passed": 9575, "cases_failed": 0,
            "pinned_leaves": 9397, "verified": 9247}}
        evidence = verify.parse_ci_evidence(log, summary)
        self.assertEqual(evidence["manifest_cases_total"], 9575)
        self.assertEqual(evidence["summary_totals_pinned_leaves"], 9397)
        self.assertTrue(verify.evidence_complete(evidence))

    def test_missing_evidence_is_incomplete(self):
        for log in ("", self.LOG.replace("9441 of 9441", "1 of 9441")
                    .replace("0 remaining", "9440 remaining"),
                    self.LOG.replace("pkcs11-signed-loopback-verified",
                                     "absent")):
            self.assertFalse(
                verify.evidence_complete(
                    verify.parse_ci_evidence(log, None)))


class IsolationTests(unittest.TestCase):
    def test_only_approved_settings_cross_into_isolation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            env = {"PATH": "/bin", "HOME": "/home/x",
                   "SECRET_TOKEN": "nope", "AWS_SECRET": "nope"}
            approved = verify.approved_env(env, root)
            self.assertNotIn("SECRET_TOKEN", approved)
            self.assertNotIn("AWS_SECRET", approved)
            self.assertEqual(approved["PATH"], "/bin")

    def test_namespace_failure_never_falls_back(self):
        stage = verify.Stage("local-ci", True)
        calls = []

        def runner(command, **kwargs):
            calls.append(command)
            return subprocess.CompletedProcess(command, 1)

        with tempfile.TemporaryDirectory() as directory:
            outcome = verify.run_local_ci(
                stage, Path(directory),
                {"PATH": "/usr/bin:/bin",
                 "ROCI_TEST_SOFTHSM": __file__},
                runner=runner,
                popen=lambda *a, **k: self.fail("must not run ci.sh"))
        self.assertEqual(outcome.outcome, verify.MISSING)
        self.assertIn("refusing", outcome.detail)
        self.assertEqual(verify.aggregate([outcome]), 1)

    def test_missing_prerequisites_reported(self):
        with tempfile.TemporaryDirectory() as directory:
            problems = verify.prerequisite_problems(
                Path(directory),
                {"ROCI_TEST_SOFTHSM": "/nonexistent/libsofthsm2.so"},
                which=lambda tool: None,
                runner=lambda *a, **k: subprocess.CompletedProcess(a, 1))
            self.assertTrue(any("cargo" in p for p in problems))
            self.assertTrue(any("SoftHSM" in p for p in problems))


if __name__ == "__main__":
    unittest.main()
