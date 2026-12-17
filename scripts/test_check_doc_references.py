import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import check_doc_references as docs


def make_root(directory):
    root = Path(directory)
    (root / "docs" / "agents").mkdir(parents=True)
    (root / "crates" / "compute" / "src").mkdir(parents=True)
    (root / "scripts").mkdir()
    (root / "mise.toml").write_text(
        '[tasks.build]\nrun = "true"\n[tasks.parity-command]\nrun = "true"\n'
    )
    (root / "reference-versions.json").write_text(
        json.dumps({"python": "3.12", "oci_cli": "3.98.0", "sdk": "2.194.0"})
    )
    (root / "crates" / "compute" / "src" / "lib.rs").write_text("")
    (root / "scripts" / "tool.py").write_text("")
    (root / "README.md").write_text("# Roci\n\n## Development\n")
    (root / "AGENTS.md").write_text(
        "# Guide\n\nSee [development](README.md#development), "
        "`crates/compute/src/lib.rs`, `scripts/*.py`, "
        "[upstream](https://example.invalid/never-fetched), "
        "`target/fast/roci`, and `mise run parity-command '<command>'`.\n\n"
        "```sh\nmise run build && echo done | tee target/log.txt\n```\n"
    )
    return root


class DocReferenceTests(unittest.TestCase):
    def check(self, root, text, name="AGENTS.md"):
        (root / name).write_text(text)
        return docs.check(root)

    def test_valid_references_pass(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            self.assertEqual(docs.check(root), [])

    def test_deleted_module_reference_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(root, "See `crates/compute/src/gone.rs`.\n")
            self.assertEqual(len(errors), 1)
            self.assertIn("missing-path", errors[0])
            self.assertIn("AGENTS.md:1", errors[0])

    def test_broken_link_and_anchor_are_distinct(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(
                root,
                "[gone](docs/nope.md)\n[anchor](README.md#no-such-heading)\n",
            )
            self.assertEqual(len(errors), 2)
            self.assertIn("broken-link", errors[0])
            self.assertIn("broken-anchor", errors[1])

    def test_misspelled_task_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(root, "Run `mise run biuld` first.\n")
            self.assertEqual(len(errors), 1)
            self.assertIn("unknown-task", errors[0])

    def test_version_pin_mismatch_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(
                root, "Compatible with OCI CLI 3.99.0 on Python 3.11.\n"
            )
            self.assertEqual(len(errors), 2)
            self.assertTrue(all("version-pin" in error for error in errors))

    def test_glob_placeholder_external_and_pipeline_pass(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(
                root,
                "`scripts/*.py` and `crates/<group>/src/lib.rs` and "
                "[x](https://example.invalid/a) and `$HOME/bin/roci`.\n\n"
                "```sh\ncat data/x.tsv | awk '{print $1}' > target/out.txt\n```\n",
            )
            self.assertEqual(errors, [])

    def test_empty_glob_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(root, "See `scripts/*.rb`.\n")
            self.assertEqual(len(errors), 1)
            self.assertIn("empty-glob", errors[0])

    def test_historical_deleted_path_is_not_flagged(self):
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            errors = self.check(
                root, "The old adapter (`src/gone.rs`) is deleted.\n"
            )
            self.assertEqual(errors, [])

    def test_cli_exit_codes_and_no_execution(self):
        script = Path(__file__).parent / "check_doc_references.py"
        with tempfile.TemporaryDirectory() as directory:
            root = make_root(directory)
            marker = root / "executed"
            (root / "AGENTS.md").write_text(
                f"```sh\ntouch {marker}\n```\nRun `mise run nope`.\n"
            )
            failed = subprocess.run(
                [sys.executable, str(script), "--root", str(root)],
                capture_output=True,
                text=True,
            )
            self.assertEqual(failed.returncode, 1)
            self.assertIn("unknown-task", failed.stderr)
            self.assertFalse(marker.exists())
            (root / "AGENTS.md").write_text("Run `mise run build`.\n")
            ok = subprocess.run(
                [sys.executable, str(script), "--root", str(root)],
                capture_output=True,
                text=True,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)


if __name__ == "__main__":
    unittest.main()
