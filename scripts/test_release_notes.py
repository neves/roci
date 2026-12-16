#!/usr/bin/env python3
import importlib.util
import pathlib
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "release_notes", pathlib.Path(__file__).with_name("release_notes.py"))
notes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(notes)


def git(repo, *args):
    subprocess.run(["git", "-C", str(repo), *args], check=True,
                   capture_output=True, text=True)


class ReleaseNotesTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = pathlib.Path(self.tmp.name)
        git(self.repo, "init", "-q", "-b", "main")
        git(self.repo, "config", "user.email", "test@example.invalid")
        git(self.repo, "config", "user.name", "Test")
        self.commit("Initial release packaging", "a.txt")
        git(self.repo, "tag", "v1.0.0")

    def tearDown(self):
        self.tmp.cleanup()

    def commit(self, subject, name):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(subject + "\n")
        git(self.repo, "add", name)
        git(self.repo, "commit", "-q", "-m", subject)

    def draft(self, *extra):
        out = self.repo / "draft.md"
        code = notes.main(["--repo", str(self.repo),
                           "--output", str(out), *extra])
        return code, out.read_text() if out.exists() else ""

    def test_groups_dedupes_and_traces(self):
        self.commit("Implement compute list-vnics", "b.txt")
        self.commit("Expand invalid-input parity testing", "c.txt")
        self.commit("Benchmark executable startup", "d.txt")
        self.commit("Implement compute list-vnics", "e.txt")  # duplicate
        self.commit("Tidy internal helper names", "f.txt")
        code, text = self.draft()
        self.assertEqual(code, 0)
        self.assertIn("### User-visible changes", text)
        self.assertIn("### Compatibility fixes", text)
        self.assertIn("### Performance", text)
        self.assertIn("### Needs review", text)
        self.assertIn("Tidy internal helper names", text)
        self.assertEqual(text.count("Implement compute list-vnics"), 1)
        self.assertIn("duplicate reference(s) removed", text)
        # Every item traces to a commit in the range.
        shas = subprocess.run(
            ["git", "-C", str(self.repo), "log", "--format=%h",
             "v1.0.0..HEAD"], capture_output=True, text=True).stdout.split()
        for line in text.splitlines():
            if line.startswith("- "):
                self.assertTrue(any(sha in line for sha in shas), line)

    def test_deterministic_and_manual_notes_preserved(self):
        self.commit("Add offline command search", "b.txt")
        code, first = self.draft()
        self.assertEqual(code, 0)
        out = self.repo / "draft.md"
        edited = first.replace(
            notes.MANUAL_START + "\n" + notes.MANUAL_END,
            notes.MANUAL_START + "\nCurated highlight.\n" + notes.MANUAL_END)
        out.write_text(edited)
        code, second = self.draft()
        self.assertEqual(code, 0)
        self.assertIn("Curated highlight.", second)
        code, third = self.draft()
        self.assertEqual(second, third)

    def test_empty_range(self):
        code, text = self.draft("--from", "v1.0.0", "--to", "v1.0.0")
        self.assertEqual(code, 0)
        self.assertIn("No changes in this range.", text)

    def test_missing_previous_tag(self):
        git(self.repo, "tag", "-d", "v1.0.0")
        code, _ = self.draft()
        self.assertEqual(code, 2)
        code, _ = self.draft("--from", "v9.9.9")
        self.assertEqual(code, 2)

    def test_merge_heavy_history(self):
        git(self.repo, "checkout", "-q", "-b", "feature")
        self.commit("Add shell completion generation", "b.txt")
        git(self.repo, "checkout", "-q", "main")
        self.commit("Document known limitation for exports", "c.txt")
        git(self.repo, "merge", "-q", "--no-ff", "-m",
            "Merge branch 'feature'", "feature")
        code, text = self.draft()
        self.assertEqual(code, 0)
        self.assertNotIn("Merge branch", text)
        self.assertIn("Add shell completion generation", text)
        self.assertIn("### Known limitations", text)

    def test_refuses_to_overwrite_curated_section(self):
        self.commit("Add roci doctor", "b.txt")
        out = self.repo / "draft.md"
        out.write_text("## 1.1.0\n\n- Curated by hand.\n")
        code, text = self.draft()
        self.assertEqual(code, 2)
        self.assertIn("Curated by hand.", text)


if __name__ == "__main__":
    unittest.main()
