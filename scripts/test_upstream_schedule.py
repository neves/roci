"""Tests for upstream_schedule.py; run:
python3 -m unittest discover -s scripts -p 'test_upstream_schedule.py'

Each test rehearses the scheduled workflow locally: the schedule
script is invoked exactly as the workflow invokes it, with recorded
PyPI metadata replayed through the detector's --metadata-file, a
state file standing in for the Actions cache and a report directory
standing in for the uploaded artifact. No network, no repository
write and no candidate code is involved.
"""

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import upstream_schedule

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "upstream_schedule.py"
WORKFLOW = ROOT / ".github" / "workflows" / "upstream-check.yml"
REFERENCE = {
    "schema_version": 1,
    "python": "3.12",
    "oci_cli": "3.98.0",
    "sdk": "2.194.0",
}


def file_entry(version, yanked=False, requires_python=">=3.6"):
    filename = f"oci_cli-{version}-py3-none-any.whl"
    return {
        "filename": filename,
        "packagetype": "bdist_wheel",
        "requires_python": requires_python,
        "yanked": yanked,
        "yanked_reason": "broken" if yanked else None,
        "upload_time_iso_8601": "2026-01-01T00:00:00.000000Z",
        "digests": {"sha256": hashlib.sha256(
            filename.encode()).hexdigest()},
    }


def metadata(releases):
    return json.dumps({
        "info": {"name": "oci-cli",
                 "version": max(releases) if releases else None,
                 "requires_python": ">=3.6"},
        "releases": releases,
    })


UNCHANGED = {"3.98.0": [file_entry("3.98.0")],
             "3.97.0": [file_entry("3.97.0")]}
NEWER = dict(UNCHANGED, **{"3.99.0": [file_entry("3.99.0")]})
NEWER_STILL = dict(NEWER, **{"3.100.0": [file_entry("3.100.0")]})
PRERELEASE = dict(UNCHANGED,
                  **{"3.99.0rc1": [file_entry("3.99.0rc1")]})
WITHDRAWN = dict(UNCHANGED,
                 **{"3.99.0": [file_entry("3.99.0", yanked=True)]})
INCOMPATIBLE = dict(UNCHANGED, **{
    "3.99.0": [file_entry("3.99.0", requires_python=">=3.13")]})
MALFORMED = "{not json"


class ScheduleRehearsalTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        base = Path(self.tmp.name)
        self.state = base / "state" / "state.json"
        self.report = base / "report"
        self.reference = base / "reference-versions.json"
        self.reference.write_text(json.dumps(REFERENCE))
        self.reference_bytes = self.reference.read_bytes()
        self.metadata_file = base / "metadata.json"
        self.step_summary = base / "step-summary.md"
        self.step_output = base / "step-output.txt"

    def run_schedule(self, payload, *extra, reference=None):
        """One workflow attempt; payload is recorded metadata text,
        or None to point at a missing metadata file."""
        if payload is None:
            metadata_path = Path(self.tmp.name) / "missing.json"
        else:
            self.metadata_file.write_text(payload)
            metadata_path = self.metadata_file
        env = dict(os.environ,
                   GITHUB_STEP_SUMMARY=str(self.step_summary),
                   GITHUB_OUTPUT=str(self.step_output))
        completed = subprocess.run(
            [sys.executable, str(SCRIPT),
             "--state-file", str(self.state),
             "--report-dir", str(self.report),
             "--metadata-file", str(metadata_path),
             "--reference-file", str(reference or self.reference),
             *extra],
            capture_output=True, text=True, env=env)
        # The rehearsal must never modify the accepted pins.
        self.assertEqual(self.reference.read_bytes(),
                         self.reference_bytes)
        return completed

    def notices(self, completed):
        return completed.stdout.count("::notice ")

    def state_json(self):
        return json.loads(self.state.read_text())

    def test_unchanged_no_notice_state_without_candidate(self):
        completed = self.run_schedule(metadata(UNCHANGED))
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(self.notices(completed), 0)
        self.assertIn("`unchanged`", completed.stdout)
        state = self.state_json()
        self.assertIsNone(state["candidate_identity"])
        self.assertEqual(state["last_status"], "unchanged")
        result = json.loads(
            (self.report / "result.json").read_text())
        self.assertEqual(result["status"], "unchanged")
        self.assertIn("notice=false", self.step_output.read_text())
        self.assertIn("Upstream OCI CLI check",
                      self.step_summary.read_text())

    def test_repeated_candidate_single_notice(self):
        attempts = [self.run_schedule(metadata(NEWER))
                    for _ in range(3)]
        for completed in attempts:
            self.assertEqual(completed.returncode, 0,
                             completed.stderr)
        self.assertEqual(sum(map(self.notices, attempts)), 1)
        self.assertIn("new candidate", attempts[0].stdout)
        for repeated in attempts[1:]:
            self.assertIn("suppressed", repeated.stdout)
        state = self.state_json()
        self.assertEqual(state["candidate_version"], "3.99.0")
        self.assertEqual(state["last_status"], "newer")
        self.assertTrue(state["candidate_identity"])

    def test_unchanged_then_newer_then_repeat(self):
        first = self.run_schedule(metadata(UNCHANGED))
        second = self.run_schedule(metadata(NEWER))
        third = self.run_schedule(metadata(NEWER))
        self.assertEqual(
            [self.notices(run) for run in (first, second, third)],
            [0, 1, 0])

    def test_different_candidate_notices_again(self):
        self.run_schedule(metadata(NEWER))
        completed = self.run_schedule(metadata(NEWER_STILL))
        self.assertEqual(self.notices(completed), 1)
        self.assertEqual(self.state_json()["candidate_version"],
                         "3.100.0")

    def test_candidate_statuses_notice_once_each(self):
        for releases, status in [(PRERELEASE, "prerelease"),
                                 (WITHDRAWN, "withdrawn"),
                                 (INCOMPATIBLE, "incompatible")]:
            with self.subTest(status=status):
                self.state.unlink(missing_ok=True)
                first = self.run_schedule(metadata(releases))
                second = self.run_schedule(metadata(releases))
                self.assertEqual(first.returncode, 0, first.stderr)
                self.assertEqual(self.notices(first), 1)
                self.assertIn(f"`{status}`", first.stdout)
                self.assertEqual(self.notices(second), 0)

    def test_unchanged_preserves_reported_candidate(self):
        self.run_schedule(metadata(NEWER))
        identity = self.state_json()["candidate_identity"]
        self.run_schedule(metadata(UNCHANGED))
        state = self.state_json()
        self.assertEqual(state["candidate_identity"], identity)
        self.assertEqual(state["last_status"], "unchanged")
        # The same candidate reappearing is still a duplicate.
        completed = self.run_schedule(metadata(NEWER))
        self.assertEqual(self.notices(completed), 0)

    def test_failed_discovery_never_advances_state(self):
        self.run_schedule(metadata(NEWER))
        before = self.state.read_bytes()
        failed = self.run_schedule(MALFORMED)
        self.assertEqual(failed.returncode, 1)
        self.assertIn("::error ", failed.stdout)
        self.assertIn("not advanced", failed.stdout)
        self.assertEqual(self.state.read_bytes(), before)
        # A manual retry with the same candidate stays suppressed:
        # the failure neither advanced nor erased the identity.
        retry = self.run_schedule(metadata(NEWER))
        self.assertEqual(retry.returncode, 0)
        self.assertEqual(self.notices(retry), 0)

    def test_failed_discovery_with_missing_history(self):
        for payload in (MALFORMED, None):
            with self.subTest(payload=payload):
                failed = self.run_schedule(payload)
                self.assertEqual(failed.returncode, 1)
                self.assertIn("::error ", failed.stdout)
                self.assertFalse(self.state.exists())
                result = json.loads(
                    (self.report / "result.json").read_text())
                self.assertEqual(result["status"], "unknown")
        # Recovery after the failures still announces the candidate.
        recovered = self.run_schedule(metadata(NEWER))
        self.assertEqual(recovered.returncode, 0)
        self.assertEqual(self.notices(recovered), 1)

    def test_config_error_is_visible_and_preserves_state(self):
        self.run_schedule(metadata(NEWER))
        before = self.state.read_bytes()
        bad_reference = Path(self.tmp.name) / "bad-reference.json"
        bad_reference.write_text("{broken")
        failed = self.run_schedule(metadata(NEWER),
                                   reference=bad_reference)
        self.assertEqual(failed.returncode, 1)
        self.assertIn("::error ", failed.stdout)
        self.assertIn("detector exit 1", failed.stdout)
        self.assertEqual(self.state.read_bytes(), before)

    def test_renotify_announces_duplicate_on_demand(self):
        self.run_schedule(metadata(NEWER))
        completed = self.run_schedule(metadata(NEWER), "--renotify")
        self.assertEqual(self.notices(completed), 1)

    def test_corrupt_state_warns_and_renotices_once(self):
        self.run_schedule(metadata(NEWER))
        self.state.write_text("{corrupt")
        completed = self.run_schedule(metadata(NEWER))
        self.assertEqual(completed.returncode, 0)
        self.assertIn("::warning ", completed.stdout)
        self.assertEqual(self.notices(completed), 1)
        # State is valid again, so the next repeat is suppressed.
        repeated = self.run_schedule(metadata(NEWER))
        self.assertEqual(self.notices(repeated), 0)


class CandidateIdentityTests(unittest.TestCase):
    def result(self, digest="a" * 64, status="newer",
               version="3.99.0"):
        return {
            "status": status,
            "accepted": {"version": "3.98.0", "python": "3.12",
                         "withdrawn": False},
            "candidate": {
                "version": version,
                "classification": status,
                "files": [{"filename": "oci_cli.whl",
                           "sha256": digest, "yanked": False}],
            },
        }

    def test_identity_is_stable_and_sensitive(self):
        identity = upstream_schedule.candidate_identity
        self.assertEqual(identity(self.result()),
                         identity(self.result()))
        self.assertNotEqual(identity(self.result()),
                            identity(self.result(digest="b" * 64)))
        self.assertNotEqual(
            identity(self.result()),
            identity(self.result(status="withdrawn")))
        self.assertIsNone(identity(
            {"status": "unchanged", "candidate": None}))


class WorkflowShapeTests(unittest.TestCase):
    """Guard the workflow's scope: read-only, bounded, no proposal
    or reference modification, state via cache rather than a
    repository write."""

    @classmethod
    def setUpClass(cls):
        cls.workflow = WORKFLOW.read_text()

    def test_triggers_permissions_and_bounds(self):
        for expected in ("schedule:", "cron:", "workflow_dispatch:",
                         "permissions:\n  contents: read",
                         "timeout-minutes:", "concurrency:",
                         "persist-credentials: false"):
            self.assertIn(expected, self.workflow)

    def test_state_cache_and_report_artifact(self):
        for expected in ("actions/cache/restore@v4",
                         "actions/cache/save@v4",
                         "actions/upload-artifact@v4",
                         "scripts/upstream_schedule.py",
                         "if: always()"):
            self.assertIn(expected, self.workflow)

    def test_no_write_or_proposal_mechanism(self):
        for forbidden in ("contents: write", "pull-requests:",
                          "issues: write", "git push", "git commit",
                          "gh pr", "create-pull-request"):
            self.assertNotIn(forbidden, self.workflow)


if __name__ == "__main__":
    unittest.main()
