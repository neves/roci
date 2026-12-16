"""Tests for reference_versions.py; run:
python3 -m unittest discover -s scripts -p 'test_reference_versions.py'
"""

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
from importlib.metadata import PackageNotFoundError
from pathlib import Path

import compatibility_report
import fuzz
import reference_versions
from reference_versions import (
    ReferenceVersionError,
    check_consistency,
    check_installed,
    check_interpreter,
    load_reference_versions,
    require_reference,
    require_reference_or_exit,
)

ROOT = Path(__file__).resolve().parents[1]
RECORD = {"schema_version": 1, "python": "3.12",
          "oci_cli": "3.98.0", "sdk": "2.194.0"}
# Files the consistency check reads, copied to build mutated trees.
CHECKED_FILES = (
    "reference-versions.json",
    "mise.toml",
    "README.md",
    "AGENTS.md",
    "docs/compatibility.md",
    "crates/cli-engine/src/lib.rs",
    "src/main.rs",
    "crates/cli-engine/src/service_error.rs",
    "tests/parity/manifest.rs",
    "scripts/custom.py",
    "scripts/extract-regions.py",
    "scripts/extract.py",
    "scripts/generate.py",
    "scripts/inventory.py",
    "scripts/inventory_diff.py",
    "scripts/option_diff.py",
    "scripts/operations.py",
    "scripts/fuzz.py",
    "scripts/compatibility_report.py",
    "scripts/doctor.sh",
    "scripts/reference_install.py",
)


def write_record(directory, data):
    path = Path(directory) / "reference-versions.json"
    path.write_text(json.dumps(data), encoding="utf-8")
    return path


class LoadTest(unittest.TestCase):
    def test_repository_record(self):
        versions = load_reference_versions()
        self.assertEqual(versions.python, "3.12")
        self.assertEqual(versions.oci_cli, "3.98.0")
        self.assertEqual(versions.sdk, "2.194.0")
        self.assertEqual(versions.python_tuple, (3, 12))
        self.assertEqual(versions.pins,
                         {"oci-cli": "3.98.0", "oci": "2.194.0"})
        self.assertEqual(versions.pip_requirements,
                         ["oci-cli==3.98.0", "oci==2.194.0"])

    def test_missing_file_and_invalid_json(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(ReferenceVersionError,
                                        "cannot read reference record"):
                load_reference_versions(Path(directory) / "absent.json")
            path = Path(directory) / "reference-versions.json"
            path.write_text("{not json", encoding="utf-8")
            with self.assertRaisesRegex(ReferenceVersionError,
                                        "not valid JSON"):
                load_reference_versions(path)

    def test_missing_and_unknown_fields(self):
        with tempfile.TemporaryDirectory() as directory:
            for field in RECORD:
                data = {k: v for k, v in RECORD.items() if k != field}
                with self.subTest(missing=field):
                    with self.assertRaisesRegex(
                            ReferenceVersionError,
                            f"missing required field.*{field}"):
                        load_reference_versions(
                            write_record(directory, data))
            data = dict(RECORD, candidate="3.99.0")
            with self.assertRaisesRegex(ReferenceVersionError,
                                        "unknown field.*candidate"):
                load_reference_versions(write_record(directory, data))

    def test_schema_and_exact_pin_format(self):
        bad = [
            dict(RECORD, schema_version=2),
            dict(RECORD, schema_version=True),
            dict(RECORD, python="3"),
            dict(RECORD, python="3.12.1"),
            dict(RECORD, python=3.12),
            dict(RECORD, oci_cli=">=3.98.0"),
            dict(RECORD, oci_cli="==3.98.0"),
            dict(RECORD, oci_cli="3.98"),
            dict(RECORD, oci_cli="v3.98.0"),
            dict(RECORD, sdk="2.194.0rc1"),
            dict(RECORD, sdk=" 2.194.0"),
            dict(RECORD, sdk=None),
        ]
        with tempfile.TemporaryDirectory() as directory:
            for data in bad:
                with self.subTest(data=data):
                    with self.assertRaises(ReferenceVersionError):
                        load_reference_versions(
                            write_record(directory, data))


class EnvironmentCheckTest(unittest.TestCase):
    def setUp(self):
        self.versions = load_reference_versions()

    def test_interpreter(self):
        check_interpreter(self.versions, (3, 12, 3))
        for info in ((3, 11, 9), (3, 13, 0), (2, 7, 18)):
            with self.subTest(info=info):
                with self.assertRaisesRegex(
                        ReferenceVersionError,
                        "reference requires Python 3.12, running"):
                    check_interpreter(self.versions, info)

    def test_installed_match_and_partial(self):
        installed = {"oci-cli": "3.98.0", "oci": "2.194.0"}
        check_installed(self.versions, version_func=installed.get)
        check_installed(self.versions, distributions=("oci",),
                        version_func={"oci": "2.194.0"}.get)

    def test_conflicting_and_missing_pins(self):
        installed = {"oci-cli": "3.99.0", "oci": "2.194.0"}
        with self.assertRaisesRegex(
                ReferenceVersionError,
                "oci-cli 3.99.0 is installed, expected 3.98.0"):
            check_installed(self.versions, version_func=installed.get)

        def missing(name):
            raise PackageNotFoundError(name)

        with self.assertRaisesRegex(
                ReferenceVersionError,
                "oci-cli is not installed.*oci is not installed"):
            check_installed(self.versions, version_func=missing)
        with self.assertRaisesRegex(ReferenceVersionError,
                                    "unknown reference distribution"):
            check_installed(self.versions, distributions=("oci-cli2",),
                            version_func=installed.get)

    def test_require_fails_before_writing(self):
        # The consumer pattern: verify first, write accepted data only
        # after verification succeeds.
        with tempfile.TemporaryDirectory() as directory:
            accepted = Path(directory) / "accepted.json"
            with self.assertRaises(SystemExit) as caught:
                require_reference_or_exit(
                    version_info=(3, 11, 0),
                    version_func={"oci-cli": "3.98.0",
                                  "oci": "2.194.0"}.get)
                accepted.write_text("{}", encoding="utf-8")
            self.assertIn("reference requires Python 3.12",
                          str(caught.exception))
            self.assertFalse(accepted.exists())
            versions = require_reference(
                version_info=(3, 12, 0),
                version_func={"oci-cli": "3.98.0",
                              "oci": "2.194.0"}.get)
            self.assertEqual(versions, self.versions)


class ConsumerTest(unittest.TestCase):
    def test_each_consumer_resolves_record(self):
        versions = load_reference_versions()
        for relative in reference_versions._CONSUMERS:
            text = (ROOT / relative).read_text(encoding="utf-8")
            with self.subTest(consumer=relative):
                self.assertIn("reference_versions", text)
                self.assertNotIn(versions.oci_cli, text)
                self.assertNotIn(versions.sdk, text)

    def test_fuzz_pins_come_from_record(self):
        self.assertEqual(fuzz.REFERENCE, load_reference_versions())
        self.assertEqual(fuzz.PINS,
                         {"oci-cli": "3.98.0", "oci": "2.194.0"})

    def test_compatibility_report_defaults_come_from_record(self):
        self.assertEqual(
            compatibility_report._reference_defaults(),
            {"oci_cli": "3.98.0", "sdk": "2.194.0", "python": "3.12"})


class ConsistencyTest(unittest.TestCase):
    def copy_tree(self, directory):
        root = Path(directory)
        for relative in CHECKED_FILES:
            target = root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / relative, target)
        return root

    def test_repository_is_consistent(self):
        self.assertEqual(check_consistency(), [])

    def test_conflicting_duplicated_declarations(self):
        mutations = (
            ("mise.toml", 'python = "3.12"', 'python = "3.11"',
             "mise.toml: python is '3.11'"),
            ("crates/cli-engine/src/lib.rs",
             'REFERENCE_VERSION: &str = "3.98.0"',
             'REFERENCE_VERSION: &str = "3.99.0"',
             "lib.rs: oci_cli is '3.99.0'"),
            ("tests/parity/manifest.rs", '"sdk": "2.194.0"',
             '"sdk": "2.195.0"', "manifest.rs: sdk is '2.195.0'"),
            ("README.md",
             "mise run reference",
             "pip install 'oci-cli==3.99.0'",
             "README.md: hardcoded distribution pin"),
            ("scripts/fuzz.py", "load_reference_versions()",
             '{"oci-cli": "3.98.0"}', "scripts/fuzz.py: hardcodes"),
        )
        for relative, old, new, expected in mutations:
            with self.subTest(relative=relative):
                with tempfile.TemporaryDirectory() as directory:
                    root = self.copy_tree(directory)
                    path = root / relative
                    text = path.read_text(encoding="utf-8")
                    self.assertIn(old, text)
                    path.write_text(text.replace(old, new, 1),
                                    encoding="utf-8")
                    problems = check_consistency(root)
                    self.assertTrue(
                        any(expected in problem for problem in problems),
                        problems)

    def test_missing_declaration_is_a_problem(self):
        with tempfile.TemporaryDirectory() as directory:
            root = self.copy_tree(directory)
            path = root / "src/main.rs"
            path.write_text(
                path.read_text(encoding="utf-8").replace(
                    'const REFERENCE_VERSION: &str = "3.98.0";', ""),
                encoding="utf-8")
            problems = check_consistency(root)
            self.assertTrue(
                any("src/main.rs" in problem and "missing" in problem
                    for problem in problems), problems)


class CliTest(unittest.TestCase):
    def run_cli(self, *args):
        return subprocess.run(
            [sys.executable, str(ROOT / "scripts/reference_versions.py"),
             *args], capture_output=True, text=True, check=False)

    def test_resolve_commands(self):
        cases = {
            (): "Python 3.12, oci-cli 3.98.0, oci (SDK) 2.194.0\n",
            ("python",): "3.12\n",
            ("oci-cli",): "3.98.0\n",
            ("sdk",): "2.194.0\n",
            ("pip-requirements",): "oci-cli==3.98.0 oci==2.194.0\n",
        }
        for args, expected in cases.items():
            with self.subTest(args=args):
                result = self.run_cli(*args)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, expected)

    def test_check_command(self):
        result = self.run_cli("check")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("reference pins consistent", result.stdout)
        with tempfile.TemporaryDirectory() as directory:
            root = ConsistencyTest().copy_tree(directory)
            path = root / "mise.toml"
            path.write_text(path.read_text(encoding="utf-8").replace(
                'python = "3.12"', 'python = "3.13"'), encoding="utf-8")
            result = self.run_cli("check", "--root", str(root))
            self.assertEqual(result.returncode, 1)
            self.assertIn("reference pin mismatch: mise.toml",
                          result.stderr)


if __name__ == "__main__":
    unittest.main()
