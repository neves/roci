import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import agent_rule_conflicts as rules


def make_root(directory):
    root = Path(directory)
    (root / "docs" / "agents").mkdir(parents=True)
    (root / ".scratch").mkdir()
    (root / "crates" / "compute").mkdir(parents=True)
    (root / "crates" / "session").mkdir(parents=True)
    (root / "mise.toml").write_text(
        '[tasks.ci]\nrun = "true"\n[tasks.test]\nrun = "true"\n')
    (root / "reference-versions.json").write_text(json.dumps(
        {"python": "3.12", "oci_cli": "3.98.0", "sdk": "2.194.0"}))
    (root / "Cargo.toml").write_text(
        '[workspace]\nmembers = [".", "crates/compute", '
        '"crates/session"]\n')
    (root / "README.md").write_text("# Roci\n")
    (root / "AGENTS.md").write_text("# Guide\n")
    return root


def kinds(result, severity=None):
    return [f["kind"] for f in result["findings"]
            if severity is None or f["severity"] == severity]


class AgentRuleConflictTests(unittest.TestCase):
    def test_conflicting_version_pins_cite_both_sources(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nCompatible with OCI CLI 3.98.0.\n")
            (root / "README.md").write_text(
                "# Roci\n\nCompatible with OCI CLI 3.99.0.\n")
            result = rules.report(root)
            conflict = [f for f in result["findings"]
                        if f["kind"] == "version-conflict"]
            self.assertEqual(len(conflict), 1)
            self.assertEqual(conflict[0]["severity"], "required")
            self.assertIn("3.98.0", conflict[0]["message"])
            self.assertIn("3.99.0", conflict[0]["message"])
            self.assertTrue(any("AGENTS.md" in s
                                for s in conflict[0]["sources"]))
            self.assertTrue(any("README.md" in s
                                for s in conflict[0]["sources"]))
            # Integrated reference diagnostic vs the metadata pin.
            self.assertIn("reference-version-pin", kinds(result))

    def test_stale_and_contradictory_ownership(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nVolume attachment behavior belongs in "
                "`crates/compute`.\n")
            (root / "README.md").write_text(
                "# Roci\n\nVolume attachment behavior belongs in "
                "`crates/session`.\n\nLegacy import behavior lives "
                "in `crates/gone`.\n")
            result = rules.report(root)
            self.assertIn("ownership-conflict",
                          kinds(result, "required"))
            stale = [f for f in result["findings"]
                     if f["kind"] == "stale-ownership"]
            self.assertEqual(len(stale), 1)
            self.assertIn("not a workspace member",
                          stale[0]["message"])
            self.assertTrue(any("Cargo.toml" in s
                                for s in stale[0]["sources"]))

    def test_repeated_verification_rule_is_advisory_duplicate(self):
        rule = ("Always run the full offline verification suite "
                "before committing any change to this repository.")
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(f"# Guide\n\n{rule}\n")
            (root / "docs" / "agents" / "notes.md").write_text(
                f"# Notes\n\n{rule}\n")
            result = rules.report(root)
            duplicate = [f for f in result["findings"]
                         if f["kind"] == "exact-duplicate"]
            self.assertEqual(len(duplicate), 1)
            self.assertEqual(duplicate[0]["severity"], "advisory")
            self.assertEqual(len(duplicate[0]["sources"]), 2)
            self.assertEqual(result["summary"]["required"], 0)

    def test_linux_only_exception_and_historical_benchmark(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nUse Python 3.12 for the reference. "
                "Linux-only exception: the namespace harness uses "
                "Python 3.11.\n")
            (root / ".scratch" / "benchmark.md").write_text(
                "# Historical benchmark\n\nMeasured against OCI CLI "
                "3.90.0 on Python 3.10 with `crates/gone` owning "
                "everything.\n")
            result = rules.report(root, [
                root / "AGENTS.md", root / ".scratch" / "benchmark.md"])
            self.assertEqual(result["summary"]["required"], 0,
                             result["findings"])
            self.assertIn("scoped-exception", kinds(result,
                                                    "advisory"))
            self.assertGreaterEqual(
                result["summary"]["scopes"].get("historical", 0), 1)

    def test_matching_facts_in_different_contexts_pass(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\n## Compatibility\n\nTarget OCI CLI "
                "3.98.0 on Python 3.12 with SDK 2.194.0. Volume "
                "behavior belongs in `crates/compute`.\n")
            (root / "README.md").write_text(
                "# Roci\n\n## Development\n\nFor local setup, fetch "
                "the pinned reference (OCI CLI 3.98.0, SDK 2.194.0) "
                "into a Python 3.12 environment first. Volume "
                "behavior belongs in `crates/compute`.\n")
            result = rules.report(root)
            self.assertEqual(result["findings"], [])

    def test_command_template_conflict_and_unknown_task(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nBefore committing, always verify the "
                "change by running `mise run ci` locally.\n")
            (root / "README.md").write_text(
                "# Roci\n\nBefore committing, always verify the "
                "change by running `mise run test` locally. Also "
                "try `mise run nope`.\n")
            result = rules.report(root)
            self.assertIn("command-conflict",
                          kinds(result, "required"))
            self.assertIn("reference-unknown-task",
                          kinds(result, "required"))

    def test_candidate_pin_is_not_a_conflict(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nTarget OCI CLI 3.98.0. The candidate "
                "OCI CLI 3.99.0 is under review.\n")
            result = rules.report(root)
            self.assertEqual(result["summary"]["required"], 0,
                             result["findings"])

    def test_reordered_inputs_identical_report(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nTarget OCI CLI 3.98.0. Always run the "
                "full offline verification suite before committing "
                "any change to this repository.\n")
            (root / "README.md").write_text(
                "# Roci\n\nTarget OCI CLI 3.99.0. Always run the "
                "full offline verification suite before committing "
                "any change to this repository.\n")
            files = [root / "AGENTS.md", root / "README.md"]
            forward = rules.render(rules.report(root, files))
            backward = rules.render(
                rules.report(root, list(reversed(files))))
            self.assertEqual(forward, backward)
            self.assertIn("version-conflict", forward)

    def test_outside_root_refused_and_cli_exit_codes(self):
        script = Path(__file__).parent / "agent_rule_conflicts.py"
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            with self.assertRaises(ValueError):
                rules.report(root, [Path(directory).parent / "x.md"])
            (root / "AGENTS.md").write_text(
                "# Guide\n\nTarget OCI CLI 3.99.0.\n")
            failed = subprocess.run(
                [sys.executable, str(script), "--root", str(root)],
                capture_output=True, text=True)
            self.assertEqual(failed.returncode, 1)
            self.assertIn("required:", failed.stdout)
            (root / "AGENTS.md").write_text(
                "# Guide\n\nTarget OCI CLI 3.98.0.\n")
            ok = subprocess.run(
                [sys.executable, str(script), "--root", str(root),
                 "--json"], capture_output=True, text=True)
            self.assertEqual(ok.returncode, 0, ok.stderr)
            self.assertEqual(
                json.loads(ok.stdout)["summary"]["required"], 0)


if __name__ == "__main__":
    unittest.main()
