"""Tests for upgrade_proposal.py; run:
python3 -m unittest discover -s scripts -p 'test_upgrade_proposal.py'

Synthetic stage artifacts and fake stage/publish runners only: no
reference environment is provisioned, no candidate code runs, no
repository write or network access happens. The workflow shape is
checked as text, like the upstream schedule rehearsal.
"""

import hashlib
import json
import os
import tempfile
import unittest
import unittest.mock
from pathlib import Path

import upgrade_proposal
from reference_versions import ReferenceVersions
from upgrade_proposal import (
    ProposalError,
    PublishRefused,
    build_proposal,
    load_package,
    proposal_identity,
    publish,
    scrubbed_env,
)

ACCEPTED = ReferenceVersions(python="3.12", oci_cli="3.98.0",
                             sdk="2.194.0")
CANDIDATE = ReferenceVersions(python="3.12", oci_cli="3.99.0",
                              sdk="2.195.0")
ROOT = Path(__file__).resolve().parents[1]


def sha(data):
    return hashlib.sha256(data).hexdigest()


class FakePipeline:
    """Stage runner producing chained synthetic artifacts."""

    def __init__(self, root, *, discovery_status="newer",
                 discovered="3.99.0", report_complete=True,
                 fail_stage=None):
        self.root = Path(root)
        self.discovery_status = discovery_status
        self.discovered = discovered
        self.report_complete = report_complete
        self.fail_stage = fail_stage
        self.commands = []
        self.envs = []

    def __call__(self, command, cwd, env):
        command = [str(part) for part in command]
        self.commands.append(command)
        self.envs.append(env)
        joined = " ".join(command)
        if "upstream_check.py" in joined:
            candidate = None
            if self.discovery_status == "newer":
                candidate = {"version": self.discovered,
                             "classification": "newer",
                             "files": []}
            result = {
                "schema_version": 1, "status": self.discovery_status,
                "accepted": {"version": ACCEPTED.oci_cli,
                             "python": ACCEPTED.python},
                "candidate": candidate,
                "explanation": "synthetic discovery",
            }
            code = {"newer": 10, "unchanged": 0,
                    "unknown": 2}[self.discovery_status]
            return code, json.dumps(result), ""
        if "reference_install.py" in joined:
            return 0, "candidate ready\n", ""
        if self.fail_stage and self.fail_stage in joined:
            return 2, "", "synthetic comparison failure"
        if "inventory_diff.py" in joined:
            output = Path(command[command.index("--output") + 1])
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(json.dumps({
                "schema_version": 1, "kind": "inventory-diff",
                "accepted": {"oci_cli": ACCEPTED.oci_cli,
                             "sdk": ACCEPTED.sdk},
                "candidate": {"oci_cli": CANDIDATE.oci_cli,
                              "sdk": CANDIDATE.sdk},
                "totals": {"added": 1, "removed": 0,
                           "rerouted": 0, "unchanged": 1},
            }, sort_keys=True) + "\n")
            return 0, "", ""
        if "option_diff.py" in joined:
            output = Path(command[command.index("--output") + 1])
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(json.dumps({
                "schema_version": 1, "kind": "option-diff",
                "complete": True,
                "accepted": {"oci_cli": ACCEPTED.oci_cli,
                             "sdk": ACCEPTED.sdk},
                "candidate": {"oci_cli": CANDIDATE.oci_cli,
                              "sdk": CANDIDATE.sdk},
                "totals": {"semantic_changed_commands": 1,
                           "help_only_changed_commands": 0},
            }, sort_keys=True) + "\n")
            return 0, "", ""
        if "candidate_generation.py" in joined:
            staging = Path(
                command[command.index("--staging-dir") + 1])
            inventory = Path(
                command[command.index("--inventory-diff") + 1])
            option = Path(
                command[command.index("--option-diff") + 1])
            files = []
            for relative, content in (
                    ("data/generated.tsv",
                     b"svc cmd\tcandidate-operation\n"),
                    ("tests/generated.tsv",
                     b"svc cmd\tcandidate-case\n")):
                path = staging / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(content)
                files.append({"path": relative,
                              "sha256": sha(content),
                              "bytes": len(content)})
            manifest = {
                "schema_version": 1, "kind": "candidate-generation",
                "complete": True,
                "accepted": {"python": ACCEPTED.python,
                             "oci_cli": ACCEPTED.oci_cli,
                             "sdk": ACCEPTED.sdk},
                "candidate": {"python": CANDIDATE.python,
                              "oci_cli": CANDIDATE.oci_cli,
                              "sdk": CANDIDATE.sdk},
                "inputs": {
                    "inventory_diff": {
                        "sha256": sha(inventory.read_bytes())},
                    "option_diff": {
                        "sha256": sha(option.read_bytes())},
                },
                "totals": {"affected": 1, "published": 1,
                           "manual": 0, "unsupported": 0,
                           "removed": 0},
                "files": files,
                "unsupported": [], "manual_routes": [],
                "unsupported_generation_paths": [],
            }
            staging.mkdir(parents=True, exist_ok=True)
            (staging / "manifest.json").write_text(
                json.dumps(manifest, sort_keys=True) + "\n")
            return 0, "", ""
        if "upgrade_report.py" in joined:
            output = Path(command[command.index("--output") + 1])
            staging = Path(
                command[command.index("--staging-dir") + 1])
            missing = [] if self.report_complete else [{
                "command": "svc cmd", "case_id": "upgrade-42-svc",
                "side": "candidate", "reason": "synthetic missing"}]
            report = {
                "schema_version": 1,
                "kind": "differential-upgrade-report",
                "complete": self.report_complete, "seed": 42,
                "supported": {"oci_cli": ACCEPTED.oci_cli,
                              "sdk": ACCEPTED.sdk},
                "candidate": {"oci_cli": CANDIDATE.oci_cli,
                              "sdk": CANDIDATE.sdk},
                "inputs": {"staging_manifest_sha256": sha(
                    (staging / "manifest.json").read_bytes())},
                "totals": {"affected_commands": 1,
                           "semantic_differences": 1,
                           "missing_evidence": len(missing)},
                "missing_evidence": missing,
                "semantic_diff": [{
                    "command": "svc cmd",
                    "case_id": "upgrade-42-svc-cmd-recorded",
                    "classes": ["output"],
                    "pair": "supported_vs_candidate"}],
                "attention": [{"command": "svc cmd",
                               "reasons": ["output"]}],
                "new_commands": [], "removed_commands": [],
            }
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(json.dumps(report, sort_keys=True)
                              + "\n")
            return (0 if self.report_complete else 1), "", ""
        raise AssertionError(f"unexpected command {command}")


def verify_synthetic_staging(staging):
    return json.loads((Path(staging) / "manifest.json").read_text())


class ProposalTestCase(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name) / "repo"
        (self.root / "data").mkdir(parents=True)
        (self.root / "tests").mkdir()
        (self.root / "data/generated.tsv").write_bytes(
            b"svc cmd\taccepted-operation\n")
        (self.root / "tests/generated.tsv").write_bytes(
            b"svc cmd\taccepted-case\n")
        self.output = (self.root / "target/upgrade-proposal"
                       / proposal_identity(ACCEPTED, CANDIDATE)
                       ["slug"])

    def build(self, runner=None, **kwargs):
        return build_proposal(
            root=self.root, accepted=ACCEPTED, candidate=CANDIDATE,
            output_dir=self.output,
            runner=runner or FakePipeline(self.root),
            staging_verifier=verify_synthetic_staging, **kwargs)

    def package_bytes(self):
        return {str(path.relative_to(self.output)):
                path.read_bytes()
                for path in sorted(self.output.rglob("*"))
                if path.is_file()}


class IdentityTest(ProposalTestCase):
    def test_identity_from_version_pair_only(self):
        first = proposal_identity(ACCEPTED, CANDIDATE)
        again = proposal_identity(ACCEPTED, CANDIDATE)
        other = proposal_identity(
            ACCEPTED,
            ReferenceVersions(python="3.12", oci_cli="3.100.0",
                              sdk="2.196.0"))
        self.assertEqual(first, again)
        self.assertNotEqual(first["slug"], other["slug"])
        self.assertNotEqual(first["digest"], other["digest"])
        self.assertTrue(first["branch"].startswith("upgrade/"))
        self.assertIn("3.98.0", first["slug"])
        self.assertIn("3.99.0", first["slug"])

    def test_preview_env_scrubs_credentials(self):
        env = scrubbed_env({
            "PATH": "/usr/bin", "GITHUB_TOKEN": "x", "GH_TOKEN": "y",
            "OCI_CONFIG_FILE": "/secret", "MY_SECRET": "z",
            "HOME": "/home/example"})
        self.assertEqual(env, {"PATH": "/usr/bin",
                               "HOME": "/home/example"})


class BuildTest(ProposalTestCase):
    def test_ready_proposal_packages_patch_summary_and_gaps(self):
        runner = FakePipeline(self.root)
        with unittest.mock.patch.dict(
                os.environ, {"GITHUB_TOKEN": "must-not-leak"}):
            proposal, reused = self.build(runner)
        self.assertFalse(reused)
        self.assertEqual(proposal["readiness"], "ready-for-review")
        self.assertEqual(proposal["blockers"], [])
        self.assertEqual(
            [stage["status"] for stage in proposal["stages"]],
            ["passed"] * 6)
        self.assertEqual(proposal["accepted"]["oci_cli"], "3.98.0")
        self.assertEqual(proposal["candidate"]["sdk"], "2.195.0")
        self.assertFalse(proposal["acceptance"]["auto_merge"])
        self.assertFalse(proposal["acceptance"]["accept_goldens"])
        self.assertEqual(proposal["acceptance"]["decision"],
                         "pending")
        patch = (self.output / "staged.patch").read_text()
        self.assertIn("candidate-operation", patch)
        self.assertIn("diff --git a/data/generated.tsv "
                      "b/data/generated.tsv", patch)
        self.assertEqual(proposal["staged_patch"]["files"],
                         ["data/generated.tsv",
                          "tests/generated.tsv"])
        markdown = (self.output / "proposal.md").read_text()
        self.assertIn("ready-for-review", markdown)
        self.assertIn("Reproduce one reported mismatch", markdown)
        self.assertIn("svc cmd", markdown)
        self.assertIn("rm -rf", markdown)
        self.assertTrue((self.output / "artifacts"
                         / "upgrade-report.json").is_file())
        for env in runner.envs:
            self.assertNotIn("GITHUB_TOKEN", env)
        # Accepted tree untouched by the preview.
        self.assertEqual(
            (self.root / "data/generated.tsv").read_bytes(),
            b"svc cmd\taccepted-operation\n")

    def test_repeated_run_reuses_same_proposal_no_duplicate(self):
        self.build()
        first = self.package_bytes()
        proposal, reused = self.build()
        self.assertTrue(reused)
        self.assertEqual(self.package_bytes(), first)
        siblings = [path.name for path in
                    self.output.parent.iterdir()
                    if not path.name.endswith(".work")]
        self.assertEqual(siblings, [self.output.name])
        self.assertEqual(proposal["identity"],
                         proposal_identity(ACCEPTED, CANDIDATE))

    def test_failed_comparison_blocks_readiness(self):
        proposal, _reused = self.build(
            FakePipeline(self.root, fail_stage="inventory_diff.py"))
        self.assertEqual(proposal["readiness"], "blocked")
        self.assertTrue(any("inventory-diff" in blocker
                            for blocker in proposal["blockers"]))
        statuses = {stage["stage"]: stage["status"]
                    for stage in proposal["stages"]}
        self.assertEqual(statuses["inventory-diff"], "failed")
        self.assertEqual(statuses["differential-report"],
                         "skipped")
        with self.assertRaises(PublishRefused):
            publish(self.output, root=self.root)

    def test_injected_failure_and_missing_evidence_block(self):
        proposal, _reused = self.build(
            inject_failure="differential-report")
        self.assertEqual(proposal["readiness"], "blocked")
        self.assertTrue(any("differential-report" in blocker
                            for blocker in proposal["blockers"]))
        # A complete pipeline whose report has missing evidence is
        # likewise blocked, with the gap packaged.
        other = Path(self.temporary.name) / "other"
        proposal, _reused = build_proposal(
            root=self.root, accepted=ACCEPTED, candidate=CANDIDATE,
            output_dir=other / "proposal",
            runner=FakePipeline(self.root, report_complete=False),
            staging_verifier=verify_synthetic_staging)
        self.assertEqual(proposal["readiness"], "blocked")
        self.assertEqual(
            len(proposal["unresolved_gaps"]["missing_evidence"]), 1)

    def test_discovery_mismatch_or_unchanged_packages_nothing(self):
        for runner in (
                FakePipeline(self.root, discovered="3.100.0"),
                FakePipeline(self.root,
                             discovery_status="unchanged")):
            with self.assertRaises(ProposalError):
                self.build(runner)
            self.assertFalse(self.output.exists())

    def test_output_inside_tracked_tree_refused(self):
        with self.assertRaises(ProposalError):
            build_proposal(
                root=self.root, accepted=ACCEPTED,
                candidate=CANDIDATE,
                output_dir=self.root / "data/proposal",
                runner=FakePipeline(self.root),
                staging_verifier=verify_synthetic_staging)


class PublishTest(ProposalTestCase):
    def setUp(self):
        super().setUp()
        self.build()

    def test_dry_run_executes_nothing(self):
        calls = []

        def runner(command, cwd, env):
            calls.append(command)
            return 0, "", ""

        result = publish(self.output, runner=runner,
                         root=self.root)
        self.assertFalse(result["executed"])
        self.assertTrue(result["dry_run"])
        self.assertEqual(calls, [])
        plan = "\n".join(result["plan"])
        self.assertIn("gh pr create --draft", plan)
        self.assertIn("git apply", plan)
        self.assertNotIn("merge", plan)
        self.assertNotIn("upgrade_report.py", plan)
        self.assertNotIn("candidate_generation.py", plan)

    def test_write_disabled_without_authorization(self):
        with self.assertRaises(ProposalError):
            publish(self.output, dry_run=False,
                    authorize_write=False, root=self.root)

    def test_authorized_reuses_existing_pull_request(self):
        calls = []

        def runner(command, cwd, env):
            calls.append([str(part) for part in command])
            if command[:3] == ["gh", "pr", "list"]:
                return 0, json.dumps(
                    [{"number": 7, "url": "https://example.invalid/7"}]), ""
            return 0, "", ""

        result = publish(self.output, dry_run=False,
                         authorize_write=True, runner=runner,
                         root=self.root)
        self.assertTrue(result["executed"])
        self.assertEqual(result["reused_pull_request"]["number"], 7)
        self.assertEqual(len(calls), 2)  # status + lookup only

    def test_authorized_creates_draft_pull_request(self):
        calls = []

        def runner(command, cwd, env):
            calls.append([str(part) for part in command])
            if command[:3] == ["gh", "pr", "list"]:
                return 0, "[]", ""
            if command[:3] == ["gh", "pr", "create"]:
                return 0, "https://example.invalid/8\n", ""
            return 0, "", ""

        result = publish(self.output, dry_run=False,
                         authorize_write=True, runner=runner,
                         root=self.root)
        self.assertEqual(result["pull_request"],
                         "https://example.invalid/8")
        joined = [" ".join(call) for call in calls]
        self.assertTrue(any("git switch -c upgrade/" in call
                            for call in joined))
        self.assertTrue(any("gh pr create --draft" in call
                            for call in joined))
        self.assertFalse(any("merge" in call for call in joined))
        self.assertFalse(any("release" in call for call in joined))

    def test_tampered_patch_refused(self):
        patch = self.output / "staged.patch"
        patch.write_text(patch.read_text() + "# tampered\n")
        with self.assertRaises(ProposalError):
            load_package(self.output)


class WorkflowTest(unittest.TestCase):
    def test_workflow_isolates_write_step_from_candidate(self):
        text = (ROOT / ".github/workflows"
                / "upgrade-proposal.yml").read_text()
        preview, publish_job = text.split("\n  publish:", 1)
        # Preview: read-only, no persisted credentials, packages
        # the proposal as an artifact.
        self.assertIn("permissions:\n      contents: read", preview)
        self.assertIn("persist-credentials: false", preview)
        self.assertIn("upgrade_proposal.py preview", preview)
        self.assertIn("upload-artifact", preview)
        # Publish: separate job, explicit authorization input
        # defaulting to false, write permissions only there, and
        # no candidate execution or pipeline stage.
        self.assertIn("authorize_publish", text)
        self.assertIn("default: false", text)
        self.assertIn("needs: preview", publish_job)
        self.assertIn("contents: write", publish_job)
        self.assertIn("pull-requests: write", publish_job)
        self.assertIn("upgrade_proposal.py publish", publish_job)
        self.assertIn("--authorize-write", publish_job)
        for forbidden in ("reference_install.py",
                          "inventory_diff.py", "option_diff.py",
                          "candidate_generation.py",
                          "upgrade_report.py", "upstream_check.py"):
            self.assertNotIn(forbidden, publish_job)
        self.assertNotIn("auto-merge", text)
        self.assertNotIn("gh release", text)


if __name__ == "__main__":
    unittest.main()
