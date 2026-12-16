"""Tests for upstream_check.py; run:
python3 -m unittest discover -s scripts -p 'test_upstream_check.py'

Recorded PyPI-shaped metadata is injected through a fake fetcher, so
no network, installation or candidate code is involved.
"""

import hashlib
import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

import upstream_check
from reference_versions import ReferenceVersions
from upstream_check import MetadataError, Version, detect, main

VERSIONS = ReferenceVersions(python="3.12", oci_cli="3.98.0",
                             sdk="2.194.0")


def file_entry(version, yanked=False, requires_python=">=3.6",
               filename=None):
    filename = filename or f"oci_cli-{version}-py3-none-any.whl"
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


def metadata(releases, name="oci-cli"):
    """Recorded PyPI JSON shape from {version: [file, ...]}."""
    try:
        latest = max(releases, key=Version) if releases else None
    except MetadataError:
        latest = None
    return json.dumps({
        "info": {"name": name,
                 "version": latest,
                 "requires_python": ">=3.6"},
        "releases": releases,
    }).encode()


def fetcher_for(payload, calls=None):
    def fetch(url, timeout):
        if calls is not None:
            calls.append((url, timeout))
        if isinstance(payload, BaseException):
            raise payload
        return payload
    return fetch


def run_detect(releases, **kwargs):
    return detect(VERSIONS, fetcher=fetcher_for(metadata(releases)),
                  **kwargs)


ACCEPTED = {"3.98.0": [file_entry("3.98.0")],
            "3.97.0": [file_entry("3.97.0")]}


class VersionOrderingTests(unittest.TestCase):
    def test_pep440_ordering(self):
        ordered = [
            "1.0.dev1", "1.0a1", "1.0a2", "1.0b1", "1.0rc1", "1.0",
            "1.0+abc", "1.0+1", "1.0.post1", "1.0.1", "1.1",
            "2!0.1",
        ]
        shuffled = [ordered[i] for i in
                    (5, 0, 11, 3, 8, 1, 10, 6, 2, 9, 4, 7)]
        self.assertEqual(
            [v.text for v in sorted(map(Version, shuffled))], ordered)

    def test_equivalent_spellings_are_equal(self):
        self.assertEqual(Version("1.0"), Version("1.0.0"))
        self.assertEqual(Version("v1.0-alpha1"), Version("1.0a1"))
        self.assertEqual(Version("1.0-1"), Version("1.0.post1"))
        self.assertTrue(Version("3.99.0rc1").is_prerelease)
        self.assertFalse(Version("3.99.0").is_prerelease)

    def test_unparseable_versions_rejected(self):
        for text in ("", "latest", "1..2", "1.0-", None, 3.98):
            with self.assertRaises(MetadataError, msg=repr(text)):
                Version(text)


class PythonConstraintTests(unittest.TestCase):
    def test_specifiers(self):
        python = Version("3.12")
        for spec, expected in [
                (None, True), ("", True), (">=3.6", True),
                (">=3.8,<4", True), (">=3.13", False),
                ("<3.12", False), ("<=3.12", True),
                ("==3.12.*", True), ("!=3.12.*", False),
                ("==3.12", True), ("~=3.11", True),
                ("~=3.12.1", False), (">=3.9, !=3.12.0", False)]:
            self.assertEqual(
                upstream_check.python_allows(spec, python), expected,
                spec)

    def test_malformed_specifier_rejected(self):
        with self.assertRaises(MetadataError):
            upstream_check.python_allows("=>3.9", Version("3.12"))


class DetectionTests(unittest.TestCase):
    def test_unchanged(self):
        result = run_detect(dict(ACCEPTED))
        self.assertEqual(result["status"], "unchanged")
        self.assertIsNone(result["candidate"])
        self.assertEqual(result["newer_candidates"], [])
        self.assertEqual(result["accepted"]["version"], "3.98.0")

    def test_supported_stable_wins_out_of_order(self):
        # Recorded metadata with out-of-order versions, a newer
        # prerelease, a withdrawn stable and a supported stable:
        # selection is by version ordering, not listing order.
        releases = {
            "3.100.0rc1": [file_entry("3.100.0rc1")],
            "3.97.0": [file_entry("3.97.0")],
            "3.99.1": [file_entry("3.99.1", yanked=True)],
            "3.98.0": [file_entry("3.98.0")],
            "3.99.0": [file_entry("3.99.0"),
                       file_entry("3.99.0", filename="oci_cli-3.99.0.tar.gz")],
            "3.98.1": [file_entry("3.98.1")],
        }
        result = run_detect(releases)
        self.assertEqual(result["status"], "newer")
        candidate = result["candidate"]
        self.assertEqual(candidate["version"], "3.99.0")
        self.assertEqual(candidate["classification"], "newer")
        self.assertEqual(candidate["requires_python"], [">=3.6"])
        self.assertEqual(
            [f["filename"] for f in candidate["files"]],
            ["oci_cli-3.99.0-py3-none-any.whl", "oci_cli-3.99.0.tar.gz"])
        self.assertTrue(all(f["sha256"] for f in candidate["files"]))
        self.assertEqual(
            [(c["version"], c["classification"])
             for c in result["newer_candidates"]],
            [("3.100.0rc1", "prerelease"),
             ("3.99.1", "withdrawn"),
             ("3.99.0", "newer"),
             ("3.98.1", "newer")])
        # Deterministic: same recorded metadata, byte-identical JSON.
        again = run_detect(releases)
        self.assertEqual(json.dumps(result, sort_keys=True),
                         json.dumps(again, sort_keys=True))

    def test_prerelease_only(self):
        result = run_detect({**ACCEPTED,
                             "3.99.0rc1": [file_entry("3.99.0rc1")]})
        self.assertEqual(result["status"], "prerelease")
        self.assertEqual(result["candidate"]["version"], "3.99.0rc1")

    def test_withdrawn_only(self):
        result = run_detect({**ACCEPTED,
                             "3.99.0": [file_entry("3.99.0",
                                                   yanked=True)]})
        self.assertEqual(result["status"], "withdrawn")
        self.assertEqual(result["candidate"]["version"], "3.99.0")
        self.assertEqual(
            result["newer_candidates"][0]["yanked_file_count"], 1)

    def test_empty_release_counts_as_withdrawn(self):
        result = run_detect({**ACCEPTED, "3.99.0": []})
        self.assertEqual(result["status"], "withdrawn")

    def test_partly_yanked_release_is_still_supported(self):
        result = run_detect({**ACCEPTED, "3.99.0": [
            file_entry("3.99.0", yanked=True),
            file_entry("3.99.0", filename="oci_cli-3.99.0.tar.gz")]})
        self.assertEqual(result["status"], "newer")

    def test_incompatible_only(self):
        result = run_detect({**ACCEPTED, "3.99.0": [
            file_entry("3.99.0", requires_python=">=3.13")]})
        self.assertEqual(result["status"], "incompatible")
        self.assertIn(">=3.13", result["explanation"])

    def test_highest_newer_decides_without_supported_stable(self):
        result = run_detect({**ACCEPTED,
                             "3.99.0": [file_entry("3.99.0",
                                                   yanked=True)],
                             "3.100.0a1": [file_entry("3.100.0a1")]})
        self.assertEqual(result["status"], "prerelease")
        self.assertEqual(result["candidate"]["version"], "3.100.0a1")

    def test_accepted_withdrawn_and_nothing_newer(self):
        result = run_detect({
            "3.98.0": [file_entry("3.98.0", yanked=True)]})
        self.assertEqual(result["status"], "withdrawn")
        self.assertTrue(result["accepted"]["withdrawn"])

    def test_accepted_ahead_of_latest_stable_is_unchanged(self):
        result = run_detect({"3.98.0": [file_entry("3.98.0")]})
        self.assertEqual(result["status"], "unchanged")


class UnknownTests(unittest.TestCase):
    """Uncertainty is distinct from 'no update'."""

    def assert_unknown(self, payload, kind):
        result = detect(VERSIONS, fetcher=fetcher_for(payload))
        self.assertEqual(result["status"], "unknown")
        self.assertEqual(result["error"]["kind"], kind)
        self.assertIsNone(result["candidate"])
        self.assertIn("not evidence", result["explanation"])
        return result

    def test_malformed_json(self):
        self.assert_unknown(b"{not json", "malformed")

    def test_malformed_structure(self):
        self.assert_unknown(b'{"info": {"name": "oci-cli"}}',
                            "malformed")
        self.assert_unknown(metadata(dict(ACCEPTED), name="oci"),
                            "malformed")
        self.assert_unknown(metadata({"not-a-version": []}),
                            "malformed")
        self.assert_unknown(metadata({"3.99.0": [{"yanked": False}]}),
                            "malformed")
        self.assert_unknown(metadata({**ACCEPTED, "3.99.0": [
            file_entry("3.99.0", requires_python="=>3.9")]}),
            "malformed")

    def test_timeout(self):
        self.assert_unknown(TimeoutError("slow"), "timeout")
        self.assert_unknown(
            MetadataError("timed out", kind="timeout"), "timeout")

    def test_unavailable(self):
        self.assert_unknown(OSError("connection refused"),
                            "unavailable")
        self.assert_unknown(
            MetadataError("HTTP 503", kind="unavailable"),
            "unavailable")

    def test_accepted_missing_and_nothing_newer_is_unknown(self):
        result = run_detect({"3.97.0": [file_entry("3.97.0")]})
        self.assertEqual(result["status"], "unknown")

    def test_bounded_timeout_is_passed_to_fetcher(self):
        calls = []
        detect(VERSIONS,
               fetcher=fetcher_for(metadata(dict(ACCEPTED)), calls),
               timeout=3.5)
        self.assertEqual(calls, [(upstream_check.PYPI_URL, 3.5)])


class CliTests(unittest.TestCase):
    def run_main(self, argv, fetcher=None):
        stdout = io.StringIO()
        with redirect_stdout(stdout):
            code = main(argv, fetcher=fetcher)
        return code, stdout.getvalue()

    def test_exit_codes_and_json(self):
        cases = [
            (dict(ACCEPTED), 0, "unchanged"),
            ({**ACCEPTED, "3.99.0": [file_entry("3.99.0")]},
             10, "newer"),
            ({**ACCEPTED, "3.99.0rc1": [file_entry("3.99.0rc1")]},
             11, "prerelease"),
            ({**ACCEPTED,
              "3.99.0": [file_entry("3.99.0", yanked=True)]},
             12, "withdrawn"),
            ({**ACCEPTED, "3.99.0": [
                file_entry("3.99.0", requires_python=">=3.13")]},
             13, "incompatible"),
        ]
        for releases, expected_code, expected_status in cases:
            code, output = self.run_main(
                ["--json"],
                fetcher=fetcher_for(metadata(releases)))
            self.assertEqual(code, expected_code, expected_status)
            result = json.loads(output)
            self.assertEqual(result["status"], expected_status)
            self.assertEqual(result["schema_version"], 1)

    def test_unknown_exit_code_and_human_output(self):
        code, output = self.run_main(
            [], fetcher=fetcher_for(TimeoutError("slow")))
        self.assertEqual(code, 2)
        self.assertTrue(output.startswith("unknown: "))

    def test_recorded_metadata_file_modifies_nothing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            recorded = root / "pypi.json"
            recorded.write_bytes(metadata(
                {**ACCEPTED, "3.99.0": [file_entry("3.99.0")]}))
            reference = root / "reference-versions.json"
            reference.write_text(json.dumps({
                "schema_version": 1, "python": "3.12",
                "oci_cli": "3.98.0", "sdk": "2.194.0"}),
                encoding="utf-8")
            before = {path.name: hashlib.sha256(
                path.read_bytes()).hexdigest()
                for path in root.iterdir()}
            code, output = self.run_main([
                "--json", "--metadata-file", str(recorded),
                "--reference-file", str(reference)])
            after = {path.name: hashlib.sha256(
                path.read_bytes()).hexdigest()
                for path in root.iterdir()}
        self.assertEqual(code, 10)
        self.assertEqual(json.loads(output)["status"], "newer")
        self.assertEqual(before, after)

    def test_missing_recorded_file_is_unknown_not_unchanged(self):
        code, output = self.run_main(
            ["--json", "--metadata-file", "/nonexistent/pypi.json"])
        self.assertEqual(code, 2)
        self.assertEqual(json.loads(output)["status"], "unknown")

    def test_bad_reference_record_is_config_error(self):
        with tempfile.TemporaryDirectory() as directory:
            reference = Path(directory) / "reference-versions.json"
            reference.write_text("{}", encoding="utf-8")
            code, _ = self.run_main(
                ["--reference-file", str(reference)],
                fetcher=fetcher_for(metadata(dict(ACCEPTED))))
        self.assertEqual(code, 1)

    def test_unbounded_timeout_rejected(self):
        with self.assertRaises(SystemExit) as caught:
            self.run_main(["--timeout", "3600"],
                          fetcher=fetcher_for(metadata(dict(ACCEPTED))))
        self.assertEqual(caught.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
