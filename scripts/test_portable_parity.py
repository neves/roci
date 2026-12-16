"""Tests for portable_parity.py; run:
python3 -m unittest discover -s scripts -p 'test_portable_parity.py'
"""

import json
import os
import stat
import tempfile
import unittest
from pathlib import Path

import portable_parity


def fake_binary(directory, body):
    binary = Path(directory) / "roci"
    binary.write_text("#!/bin/sh\n" + body)
    binary.chmod(binary.stat().st_mode | stat.S_IXUSR)
    return binary


class ManifestTests(unittest.TestCase):
    def test_repository_manifest_is_valid(self):
        manifest = portable_parity.load_manifest()
        self.assertGreaterEqual(len(manifest["cases"]), 5)
        for exclusion in manifest["exclusions"]:
            self.assertTrue(exclusion["reason"])
            self.assertTrue(exclusion["scope"])

    def test_empty_selection_fails(self):
        manifest = {"schema_version": 1, "cases": [], "exclusions": []}
        path = Path(tempfile.mkdtemp()) / "manifest.json"
        path.write_text(json.dumps(manifest))
        with self.assertRaises(portable_parity.PortableParityError):
            portable_parity.load_manifest(path)

    def test_unknown_only_id_fails(self):
        manifest = portable_parity.load_manifest()
        with self.assertRaises(portable_parity.PortableParityError):
            portable_parity.select_cases(manifest, ["no-such-case"])

    def test_exclusion_without_reason_fails(self):
        manifest = {
            "schema_version": 1,
            "cases": [
                {"id": "ok", "argv": [], "expect": {"exit": 0}},
                {"id": "bad", "argv": [], "expect": {"exit_nonzero": True}},
            ],
            "exclusions": [{"area": "x", "scope": "y"}],
        }
        path = Path(tempfile.mkdtemp()) / "manifest.json"
        path.write_text(json.dumps(manifest))
        with self.assertRaises(portable_parity.PortableParityError):
            portable_parity.load_manifest(path)


@unittest.skipIf(os.name == "nt", "shell-script fixture binary")
class RunSubsetTests(unittest.TestCase):
    def test_output_mismatch_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_binary(tmp, "echo 9.9.9\n")
            report = portable_parity.run_subset(
                binary, "0.0.1", only=["version"])
        self.assertEqual(report["executed"], ["version"])
        self.assertIn("version", report["failures"])

    def test_matching_version_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = fake_binary(tmp, "echo 0.0.1\n")
            report = portable_parity.run_subset(
                binary, "0.0.1", only=["version"])
        self.assertEqual(report["failures"], {})


if __name__ == "__main__":
    unittest.main()
