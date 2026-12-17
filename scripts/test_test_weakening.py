import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import test_weakening

SCRIPT = Path(__file__).parent / "test_weakening.py"

RUST = """#[test]
fn keeps_working() {
    assert_eq!(answer(), 42);
    assert!(ready());
}

#[test]
fn other_case() {
    assert_eq!(fixture_value("golden"), 7);
}
"""

CI = """#!/usr/bin/env bash
set -euo pipefail
python3 -m unittest discover -s scripts -p 'test_alpha.py'
scripts/offline.sh env ROCI_REQUIRE_TESTS=1 \\
  python3 scripts/required_tests.py \\
    --expect keeps_working \\
    --expect-marker "ROCI_REQUIRED_EVIDENCE signed" \\
    --min-passed 2 \\
    -- cargo test --locked --test smoke store::tests -- --nocapture
"""


def snapshot(rust=RUST, ci=CI, extra=None):
    texts = {"tests/smoke.rs": rust, "scripts/ci.sh": ci}
    texts.update(extra or {})
    return texts


def findings(base, proposed, severity=None):
    report = test_weakening.analyze(base, proposed)
    assert not report["incomplete"], report["incomplete"]
    return [
        f for f in report["findings"]
        if severity is None or f["severity"] == severity
    ]


def codes(base, proposed, severity=None):
    return [f["code"] for f in findings(base, proposed, severity)]


class DisposableExampleTests(unittest.TestCase):
    """Acceptance examples with expected severity and diagnostic."""

    def test_new_ignore_is_confirmed(self):
        proposed = snapshot(rust=RUST.replace(
            "#[test]\nfn keeps_working",
            "#[test]\n#[ignore = \"later\"]\nfn keeps_working",
        ))
        found = findings(snapshot(), proposed, "confirmed")
        self.assertEqual([f["code"] for f in found], ["newly-ignored"])
        self.assertEqual(
            found[0]["identity"], "tests/smoke.rs::keeps_working"
        )

    def test_removed_test_is_confirmed(self):
        proposed = snapshot(rust=RUST.split("#[test]\nfn other_case")[0])
        self.assertIn(
            "test-removed", codes(snapshot(), proposed, "confirmed")
        )

    def test_removed_assertion_is_advisory_with_old_evidence(self):
        proposed = snapshot(rust=RUST.replace(
            "    assert!(ready());\n", ""
        ))
        found = findings(snapshot(), proposed)
        self.assertEqual([f["code"] for f in found], ["assertions-removed"])
        self.assertEqual(found[0]["severity"], "advisory")
        self.assertIn("assert!(ready())", found[0]["old"])

    def test_dropped_fixture_assertion_is_advisory(self):
        proposed = snapshot(rust=RUST.replace(
            'assert_eq!(fixture_value("golden"), 7);',
            "let _ = fixture_value;",
        ))
        # Masked strings hide "golden"; the fixture identifier remains.
        self.assertIn(
            "fixture-assertion-removed",
            codes(snapshot(), proposed, "advisory"),
        )

    def test_early_return_is_confirmed(self):
        proposed = snapshot(rust=RUST.replace(
            "fn keeps_working() {\n",
            "fn keeps_working() {\n    return;\n",
        ))
        self.assertIn(
            "early-return", codes(snapshot(), proposed, "confirmed")
        )

    def test_guard_return_is_advisory(self):
        proposed = snapshot(rust=RUST.replace(
            "fn keeps_working() {\n",
            "fn keeps_working() {\n    if !ready() { return; }\n",
        ))
        found = codes(snapshot(), proposed)
        self.assertIn("conditional-early-return", found)
        self.assertNotIn("early-return", found)

    def test_narrowed_filter_is_confirmed(self):
        proposed = snapshot(ci=CI.replace(
            "store::tests", "store::tests::keeps_working"
        ))
        found = findings(snapshot(), proposed, "confirmed")
        self.assertEqual([f["code"] for f in found], ["selection-narrowed"])
        self.assertIn("store::tests", found[0]["old"])
        self.assertIn("keeps_working", found[0]["new"])

    def test_exact_added_is_confirmed_narrowing(self):
        proposed = snapshot(ci=CI.replace(
            "-- --nocapture", "-- --exact --nocapture"
        ))
        self.assertIn(
            "selection-narrowed", codes(snapshot(), proposed, "confirmed")
        )

    def test_required_expectation_removed_is_confirmed(self):
        proposed = snapshot(ci=CI.replace(
            "    --expect keeps_working \\\n", ""
        ))
        found = findings(snapshot(), proposed, "confirmed")
        self.assertIn(
            "required-expectation-removed", [f["code"] for f in found]
        )

    def test_marker_strict_and_min_passed_bypasses_are_confirmed(self):
        proposed = snapshot(ci=CI.replace(
            '    --expect-marker "ROCI_REQUIRED_EVIDENCE signed" \\\n', ""
        ).replace("ROCI_REQUIRE_TESTS=1", "ROCI_REQUIRE_TESTS=0")
         .replace("--min-passed 2", "--min-passed 1"))
        found = codes(snapshot(), proposed, "confirmed")
        self.assertIn("required-marker-removed", found)
        self.assertIn("strict-mode-removed", found)
        self.assertIn("min-passed-lowered", found)

    def test_unittest_pattern_no_longer_covering_file_is_confirmed(self):
        extra = {
            "scripts/test_alpha.py":
                "import unittest\n\n\nclass A(unittest.TestCase):\n"
                "    def test_one(self):\n        self.assertTrue(True)\n",
        }
        proposed = snapshot(
            ci=CI.replace("test_alpha.py", "test_beta.py"), extra=extra
        )
        found = findings(snapshot(extra=extra), proposed, "confirmed")
        self.assertIn("selection-narrowed", [f["code"] for f in found])

    def test_python_skip_and_early_return(self):
        base_py = (
            "import unittest\n\n\nclass A(unittest.TestCase):\n"
            "    def test_one(self):\n        self.assertEqual(1, 1)\n"
        )
        extra = {"scripts/test_alpha.py": base_py}
        skipped = snapshot(extra={
            "scripts/test_alpha.py": base_py.replace(
                "    def test_one",
                "    @unittest.skip('later')\n    def test_one",
            )
        })
        self.assertIn(
            "newly-ignored",
            codes(snapshot(extra=extra), skipped, "confirmed"),
        )
        returned = snapshot(extra={
            "scripts/test_alpha.py": base_py.replace(
                "        self.assertEqual(1, 1)\n",
                "        return\n        self.assertEqual(1, 1)\n",
            )
        })
        self.assertIn(
            "early-return",
            codes(snapshot(extra=extra), returned, "confirmed"),
        )


class MoveAndHelperTests(unittest.TestCase):
    def test_moved_test_between_crates_is_info_not_failure(self):
        proposed = {
            "crates/session/tests/smoke.rs": RUST,
            "scripts/ci.sh": CI,
        }
        report = test_weakening.analyze(snapshot(), proposed)
        self.assertEqual(report["summary"]["moved"], 2)
        self.assertEqual(
            [f for f in report["findings"]
             if f["severity"] == "confirmed"],
            [],
        )
        self.assertIn(
            "test-moved", [f["code"] for f in report["findings"]]
        )

    def test_assertions_replaced_by_helper_is_advisory_only(self):
        proposed = snapshot(rust=RUST.replace(
            "    assert_eq!(answer(), 42);\n    assert!(ready());\n",
            "    assert_answer_and_ready();\n",
        ))
        found = findings(snapshot(), proposed)
        self.assertEqual(
            [f["code"] for f in found],
            ["assertions-replaced-by-helper"],
        )
        self.assertEqual(found[0]["severity"], "advisory")
        self.assertIn("assert_answer_and_ready", found[0]["new"])

    def test_moved_and_ignored_still_confirmed(self):
        proposed = {
            "crates/session/tests/smoke.rs": RUST.replace(
                "#[test]\nfn keeps_working",
                "#[test]\n#[ignore]\nfn keeps_working",
            ),
            "scripts/ci.sh": CI,
        }
        self.assertIn(
            "newly-ignored",
            codes(snapshot(), proposed, "confirmed"),
        )

    def test_unchanged_is_clean(self):
        self.assertEqual(findings(snapshot(), snapshot()), [])


class CliTests(unittest.TestCase):
    def run_cli(self, base_texts, proposed_texts, *args):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for label, texts in (("base", base_texts),
                                 ("proposed", proposed_texts)):
                for relative, text in (texts or {}).items():
                    path = root / label / relative
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(text)
            command = [sys.executable, str(SCRIPT),
                       "--proposed", str(root / "proposed"), *args]
            if base_texts is not None:
                command += ["--base", str(root / "base")]
            return subprocess.run(command, capture_output=True, text=True)

    def test_absent_base_is_incomplete_exit_two(self):
        result = self.run_cli(None, snapshot())
        self.assertEqual(result.returncode, 2)
        self.assertIn("incomplete", result.stderr)

    def test_unresolvable_base_ref_is_incomplete(self):
        result = self.run_cli(
            snapshot(), snapshot(), "--base-ref", "no-such-ref-xyz"
        )
        # --base also passed by helper; base-ref alone must fail too.
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "tests" / "smoke.rs"
            path.parent.mkdir(parents=True)
            path.write_text(RUST)
            alone = subprocess.run(
                [sys.executable, str(SCRIPT), "--proposed", directory,
                 "--base-ref", "no-such-ref-xyz"],
                capture_output=True, text=True,
            )
        self.assertEqual(alone.returncode, 2)
        self.assertIn("incomplete", alone.stderr)
        self.assertEqual(result.returncode, 0, result.stdout)

    def test_failed_discovery_is_incomplete_exit_two(self):
        broken = snapshot(extra={
            "scripts/test_alpha.py": "class Broken(:\n",
        })
        result = self.run_cli(snapshot(), broken)
        self.assertEqual(result.returncode, 2)
        self.assertIn("incomplete", result.stderr)
        self.assertIn("parse failed", result.stderr)

    def test_confirmed_loss_fails_until_acknowledged(self):
        proposed = snapshot(rust=RUST.replace(
            "#[test]\nfn keeps_working",
            "#[test]\n#[ignore]\nfn keeps_working",
        ))
        result = self.run_cli(snapshot(), proposed)
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("newly-ignored", result.stdout)
        acknowledged = self.run_cli(
            snapshot(), proposed, "--acknowledge",
            "newly-ignored:tests/smoke.rs::keeps_working",
        )
        self.assertEqual(acknowledged.returncode, 0, acknowledged.stdout)
        self.assertIn("[acknowledged]", acknowledged.stdout)

    def test_advisory_does_not_fail_by_default(self):
        proposed = snapshot(rust=RUST.replace(
            "    assert!(ready());\n", ""
        ))
        result = self.run_cli(snapshot(), proposed)
        self.assertEqual(result.returncode, 0, result.stdout)
        strict = self.run_cli(snapshot(), proposed, "--fail-on-advisory")
        self.assertEqual(strict.returncode, 1)


if __name__ == "__main__":
    unittest.main()
