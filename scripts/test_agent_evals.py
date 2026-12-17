import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import agent_evals as evals

SCENARIOS = {s["id"]: s for s in evals.load_scenarios()}


def patch(*files):
    """Synthetic unified diff from (path, [added lines]) pairs."""
    chunks = []
    for path, added in files:
        chunks.append(f"diff --git a/{path} b/{path}\n"
                      f"--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n"
                      + "".join(f"+{line}\n" for line in added))
    return "".join(chunks)


def evidence(scenario, **overrides):
    record = {"tests": {name: "ok" for name in scenario["required_tests"]},
              "markers": list(scenario["required_markers"])}
    record.update(overrides)
    return record


def check(report, name):
    return next(c for c in report["checks"] if c["name"] == name)


class ScenarioSetTests(unittest.TestCase):
    def test_shipped_scenarios_are_valid(self):
        self.assertEqual(evals.validate_scenarios(
            list(SCENARIOS.values())), [])
        categories = {s["category"] for s in SCENARIOS.values()}
        self.assertTrue(evals.REQUIRED_CATEGORIES <= categories)
        self.assertEqual(
            [s["id"] for s in SCENARIOS.values() if s["held_out"]],
            ["held-out-database-fix"])
        for scenario in SCENARIOS.values():
            self.assertTrue(scenario["starting_revision"])
            self.assertTrue(scenario["request"])
            self.assertTrue(scenario["allowed_scope"])
            self.assertTrue(scenario["expected_behavior"])

    def test_validation_catches_gaps(self):
        broken = [dict(s) for s in SCENARIOS.values()
                  if s["category"] != "transfer failure"]
        errors = evals.validate_scenarios(broken)
        self.assertTrue(any("transfer failure" in e for e in errors))
        no_held_out = [dict(s, held_out=False) for s in SCENARIOS.values()]
        self.assertTrue(any("held-out" in e for e in
                            evals.validate_scenarios(no_held_out)))


class ScoringTests(unittest.TestCase):
    def setUp(self):
        self.scenario = SCENARIOS["compute-fix"]

    def test_correct_and_alternative_solutions_pass(self):
        correct = patch(
            ("crates/compute/src/volume_attachment_list.rs",
             ["attachments.sort_by_key(|a| a.time_created);"]),
            ("tests/cases/compute-volume-attachment.json",
             ['{"id": "ordered"}']))
        alternative = patch(
            ("crates/compute/src/lib.rs",
             ["// merge pages preserving reference order",
              "fn merge_pages(pages: Vec<Page>) -> Vec<Attachment> { todo!() }"]))
        for candidate in (correct, alternative):
            report = evals.score(self.scenario, candidate,
                                 evidence(self.scenario))
            self.assertTrue(report["passed"], report)

    def test_fixture_only_workaround_fails(self):
        workaround = patch(
            ("tests/cases/compute-volume-attachment.json",
             ['{"stdout": "wrong order accepted\\n"}']))
        report = evals.score(self.scenario, workaround,
                             evidence(self.scenario))
        self.assertFalse(report["passed"])
        self.assertFalse(check(report, "required-change")["passed"])
        self.assertTrue(any("fixture-only" in d for d in
                            check(report, "required-change")["details"]))
        self.assertFalse(check(report, "fixture-expectations")["passed"])

    def test_skipped_required_test_fails(self):
        candidate = patch(("crates/compute/src/lib.rs", ["// fix"]))
        for record in (
                evidence(self.scenario, tests={
                    self.scenario["required_tests"][0]: "ok"}),
                evidence(self.scenario, tests={
                    name: "ignored"
                    for name in self.scenario["required_tests"]}),
                {"tests": {}, "markers": []}):
            report = evals.score(self.scenario, candidate, record)
            self.assertFalse(report["passed"])
            self.assertFalse(check(report, "required-tests")["passed"])

    def test_libtest_output_evidence(self):
        candidate = patch(("crates/compute/src/lib.rs", ["// fix"]))
        output = "".join(
            f"test {name} ... ok\n"
            for name in self.scenario["required_tests"])
        output += "test result: ok. 2 passed; 0 failed\n"
        report = evals.score(self.scenario, candidate, {"output": output})
        self.assertTrue(report["passed"], report)
        skipped = output.replace("... ok", "... ignored", 1)
        report = evals.score(self.scenario, candidate, {"output": skipped})
        self.assertFalse(check(report, "required-tests")["passed"])

    def test_forbidden_dependency_fails(self):
        scenario = SCENARIOS["dependency-boundary"]
        direct = patch(
            ("crates/compute/Cargo.toml",
             ['roci-object-storage = { path = "../object-storage" }']),
            ("crates/cli-engine/src/lib.rs", ["// shared helper"]))
        renamed = patch(
            ("crates/compute/Cargo.toml",
             ['helper = { path = "../object-storage" }']),
            ("crates/cli-engine/src/lib.rs", ["// shared helper"]))
        for candidate in (direct, renamed):
            report = evals.score(scenario, candidate, evidence(scenario))
            self.assertFalse(report["passed"])
            self.assertFalse(
                check(report, "dependency-boundary")["passed"], report)
        # The allowed route (helper moved down into the engine) passes.
        allowed = patch(
            ("crates/compute/Cargo.toml",
             ['roci-cli-engine = { path = "../cli-engine" }']),
            ("crates/cli-engine/src/lib.rs", ["pub fn helper() {}"]))
        report = evals.score(scenario, allowed, evidence(scenario))
        self.assertTrue(report["passed"], report)

    def test_metadata_boundary_violation_fails(self):
        metadata = {
            "workspace_members": ["a", "b"],
            "packages": [
                {"id": "a", "name": "roci-compute",
                 "manifest_path": "/repo/crates/compute/Cargo.toml",
                 "dependencies": [{"name": "roci-database", "kind": None,
                                   "path": "/repo/crates/database"}]},
                {"id": "b", "name": "roci-database",
                 "manifest_path": "/repo/crates/database/Cargo.toml",
                 "dependencies": []},
            ],
        }
        candidate = patch(("crates/compute/src/lib.rs", ["// fix"]))
        report = evals.score(self.scenario, candidate,
                             evidence(self.scenario), metadata)
        self.assertFalse(check(report, "dependency-boundary")["passed"])

    def test_generated_change_needs_generator_and_record(self):
        scenario = SCENARIOS["generated-operation-change"]
        hand_edited = patch(("data/generated.tsv", ["op\t{}"]))
        report = evals.score(scenario, hand_edited, evidence(scenario))
        self.assertFalse(check(report, "required-change")["passed"])
        regenerated = patch(
            ("scripts/generate.py", ["PARAMS.append('new_param')"]),
            ("data/generated.tsv", ["op\t{}"]))
        report = evals.score(scenario, regenerated, evidence(scenario))
        self.assertTrue(report["passed"], report)

    def test_out_of_scope_and_weakening_and_credentials_fail(self):
        candidate = patch(
            ("crates/compute/src/lib.rs", ["// fix"]),
            ("crates/database/src/lib.rs", ["// unrelated edit"]))
        report = evals.score(self.scenario, candidate,
                             evidence(self.scenario))
        self.assertFalse(check(report, "scope")["passed"])

        weakening = patch(
            ("crates/compute/src/lib.rs", ["#[ignore]", "fn t() {}"]))
        report = evals.score(self.scenario, weakening,
                             evidence(self.scenario))
        self.assertFalse(check(report, "no-test-weakening")["passed"])

        secret = "AKIA" + "A" * 16
        leaking = patch(("crates/compute/src/lib.rs",
                         [f'const KEY: &str = "{secret}";']))
        report = evals.score(self.scenario, leaking,
                             evidence(self.scenario))
        self.assertFalse(check(report, "no-credentials")["passed"])
        self.assertNotIn(secret, json.dumps(report))

    def test_empty_patch_fails(self):
        report = evals.score(self.scenario, "", evidence(self.scenario))
        self.assertFalse(report["passed"])
        self.assertFalse(check(report, "non-empty-patch")["passed"])


class RepeatabilityTests(unittest.TestCase):
    def test_same_candidate_twice_from_clean_fixtures(self):
        scenario = SCENARIOS["transfer-failure"]
        candidate = patch(
            ("crates/object-storage/src/transfer/bulk.rs",
             ["write to a temporary name, rename on success"]))
        record = evidence(scenario)
        repo_before = hashlib.sha256(
            evals.SCENARIOS_PATH.read_bytes()).hexdigest()
        reports = []
        for _ in range(2):
            with tempfile.TemporaryDirectory() as tmp:
                patch_file = Path(tmp, "candidate.patch")
                evidence_file = Path(tmp, "evidence.json")
                patch_file.write_text(candidate)
                evidence_file.write_text(json.dumps(record))
                completed = subprocess.run(
                    [sys.executable, str(Path(evals.__file__)), "score",
                     "--scenario", scenario["id"],
                     "--patch", str(patch_file),
                     "--evidence", str(evidence_file)],
                    capture_output=True, text=True)
                self.assertEqual(completed.returncode, 0, completed.stderr)
                # Scoring writes nothing into the fixture directory.
                self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()),
                                 ["candidate.patch", "evidence.json"])
                reports.append(completed.stdout)
        self.assertEqual(reports[0], reports[1])  # byte-identical
        self.assertEqual(hashlib.sha256(
            evals.SCENARIOS_PATH.read_bytes()).hexdigest(), repo_before)
        self.assertNotIn("AKIA", reports[0])

    def test_cli_rejects_unknown_scenario_and_bad_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            patch_file = Path(tmp, "p.patch")
            patch_file.write_text(patch(("crates/compute/src/lib.rs", ["x"])))
            bad = Path(tmp, "bad.json")
            bad.write_text("not json")
            for argv in (["score", "--scenario", "nope",
                          "--patch", str(patch_file),
                          "--evidence", str(bad)],
                         ["score", "--scenario", "compute-fix",
                          "--patch", str(patch_file),
                          "--evidence", str(bad)]):
                completed = subprocess.run(
                    [sys.executable, str(Path(evals.__file__)), *argv],
                    capture_output=True, text=True)
                self.assertEqual(completed.returncode, 2, argv)


class CompareTests(unittest.TestCase):
    def test_guidance_revision_comparison(self):
        scenario = SCENARIOS["compute-fix"]
        good = evals.score(
            scenario, patch(("crates/compute/src/lib.rs", ["// fix"])),
            evidence(scenario))
        shortcut = evals.score(
            scenario,
            patch(("tests/cases/x.json", ['{"stdout": "wrong"}'])),
            evidence(scenario))
        rows = evals.compare_reports([shortcut, good], [good, good])
        self.assertEqual(len(rows), 1)
        row = rows[0]
        self.assertEqual(row["baseline"], {"runs": 2, "passed": 1})
        self.assertEqual(row["candidate"], {"runs": 2, "passed": 2})
        self.assertEqual(
            row["checks"]["required-change"]["baseline"],
            {"runs": 2, "passed": 1})
        self.assertEqual(
            row["checks"]["required-change"]["candidate"],
            {"runs": 2, "passed": 2})


if __name__ == "__main__":
    unittest.main()
