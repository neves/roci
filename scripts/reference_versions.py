#!/usr/bin/env python3
"""Authoritative pinned reference versions for generation and parity work.

``reference-versions.json`` at the repository root is the single
machine-readable record of the supported Python, Oracle OCI CLI and OCI
Python SDK versions. Preparation and generation tools load it through
this module and fail with a clear error -- before writing any accepted
data -- when the record is malformed, the interpreter is incompatible,
or the installed distributions do not match the exact pins.

A few declarations cannot consume the record and therefore duplicate it:
the Rust ``REFERENCE_VERSION`` constants and client-version strings
(production Rust stays independent of Python), the parity report's
reference block, the mise Python tool pin, and the version statements in
the README preparation steps, ``AGENTS.md`` and ``docs/compatibility.md``.
``check_consistency`` (``python3 scripts/reference_versions.py check``)
verifies every one of those against the record, and that the generation
scripts consume the record instead of hardcoding pins.

Historical snapshots are not active configuration and are deliberately
not checked or rewritten: ``CHANGELOG.md``, ``PLAN.md``, ``.scratch/``
specs and tickets, the README benchmark table, the compatibility
snapshot counts, and recorded parity fixtures and goldens.
"""

import argparse
import json
import re
import sys
from dataclasses import dataclass
from importlib.metadata import PackageNotFoundError, version as _installed_version
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_RECORD = ROOT / "reference-versions.json"
SCHEMA_VERSION = 1
_FIELDS = {"schema_version", "python", "oci_cli", "sdk"}
_PYTHON_PIN = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)$")
_DISTRIBUTION_PIN = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
_DISTRIBUTIONS = {"oci-cli": "oci_cli", "oci": "sdk"}


class ReferenceVersionError(ValueError):
    """The reference record, interpreter or installed pins are unusable."""


@dataclass(frozen=True)
class ReferenceVersions:
    python: str
    oci_cli: str
    sdk: str

    @property
    def python_tuple(self):
        major, minor = self.python.split(".")
        return int(major), int(minor)

    @property
    def pins(self):
        """Exact distribution pins by distribution name."""
        return {"oci-cli": self.oci_cli, "oci": self.sdk}

    @property
    def pip_requirements(self):
        return [f"{name}=={pin}" for name, pin in self.pins.items()]

    def describe(self):
        return (f"Python {self.python}, oci-cli {self.oci_cli}, "
                f"oci (SDK) {self.sdk}")


def _validate(data, source):
    if not isinstance(data, dict):
        raise ReferenceVersionError(
            f"{source}: reference record must be a JSON object")
    missing = sorted(_FIELDS - data.keys())
    unknown = sorted(data.keys() - _FIELDS)
    if missing:
        raise ReferenceVersionError(
            f"{source}: reference record is missing required field(s): "
            + ", ".join(missing))
    if unknown:
        raise ReferenceVersionError(
            f"{source}: reference record has unknown field(s): "
            + ", ".join(unknown))
    if data["schema_version"] != SCHEMA_VERSION or \
            isinstance(data["schema_version"], bool):
        raise ReferenceVersionError(
            f"{source}: unsupported schema_version "
            f"{data['schema_version']!r}; expected {SCHEMA_VERSION}")
    python = data["python"]
    if not isinstance(python, str) or not _PYTHON_PIN.match(python):
        raise ReferenceVersionError(
            f"{source}: python must be an exact major.minor pin such as "
            f"'3.12', got {python!r}")
    for field in ("oci_cli", "sdk"):
        pin = data[field]
        if not isinstance(pin, str) or not _DISTRIBUTION_PIN.match(pin):
            raise ReferenceVersionError(
                f"{source}: {field} must be an exact distribution pin "
                f"such as '3.98.0' (no ranges, prefixes or pre-releases), "
                f"got {pin!r}")
    return ReferenceVersions(python=python, oci_cli=data["oci_cli"],
                             sdk=data["sdk"])


def load_reference_versions(path=None):
    """Load and validate the authoritative reference record."""
    record = Path(path) if path is not None else DEFAULT_RECORD
    try:
        text = record.read_text(encoding="utf-8")
    except OSError as error:
        raise ReferenceVersionError(
            f"cannot read reference record {record}: {error}") from error
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise ReferenceVersionError(
            f"{record}: reference record is not valid JSON: {error}"
        ) from error
    return _validate(data, record)


def check_interpreter(versions, version_info=None):
    """Require the running interpreter to match the pinned Python."""
    info = tuple(version_info) if version_info is not None \
        else sys.version_info
    if info[:2] != versions.python_tuple:
        running = ".".join(str(part) for part in info[:3])
        raise ReferenceVersionError(
            f"reference requires Python {versions.python}, running "
            f"Python {running}; use the pinned reference environment "
            f"(see reference-versions.json) before generating or "
            f"capturing data")


def check_installed(versions, distributions=("oci-cli", "oci"),
                    version_func=None):
    """Require the named distributions to match their exact pins."""
    lookup = version_func or _installed_version
    problems = []
    for name in distributions:
        field = _DISTRIBUTIONS.get(name)
        if field is None:
            raise ReferenceVersionError(
                f"unknown reference distribution {name!r}; expected one "
                f"of {sorted(_DISTRIBUTIONS)}")
        pin = getattr(versions, field)
        try:
            found = lookup(name)
        except PackageNotFoundError:
            problems.append(f"{name} is not installed (expected {pin})")
            continue
        if found != pin:
            problems.append(f"{name} {found} is installed, expected {pin}")
    if problems:
        requirements = " ".join(
            f"'{name}=={versions.pins[name]}'" for name in distributions)
        raise ReferenceVersionError(
            "reference environment does not match "
            "reference-versions.json: " + "; ".join(problems)
            + f"; install the exact pins with: pip install {requirements}")


def require_reference(distributions=("oci-cli", "oci"), check_python=True,
                      path=None, version_info=None, version_func=None):
    """Load the record and verify interpreter and installed pins.

    Generation and preparation tools call this before writing any
    accepted data, so a mismatch fails clearly and writes nothing.
    """
    versions = load_reference_versions(path)
    if check_python:
        check_interpreter(versions, version_info)
    check_installed(versions, distributions, version_func)
    return versions


def require_reference_or_exit(**kwargs):
    """``require_reference`` for scripts: fail as ``SystemExit``."""
    try:
        return require_reference(**kwargs)
    except ReferenceVersionError as error:
        raise SystemExit(str(error)) from error


# Declarations that cannot consume the record and so duplicate it. Each
# pattern captures the duplicated value(s) under the record's field
# names; every match must agree with the record, and at least one match
# must exist so a deleted declaration is caught too.
_DECLARATIONS = (
    ("mise.toml", r'^python\s*=\s*"(?P<python>[^"]+)"'),
    ("AGENTS.md",
     r"compatible with Oracle OCI CLI (?P<oci_cli>\S+) on "
     r"Python (?P<python>\S+)\."),
    ("docs/compatibility.md",
     r"targets \*\*Oracle OCI CLI (?P<oci_cli>\S+) on "
     r"Python (?P<python>\S+)\*\*"),
    ("crates/cli-engine/src/lib.rs",
     r'pub const REFERENCE_VERSION: &str = "(?P<oci_cli>[^"]+)";'),
    ("src/main.rs",
     r'const REFERENCE_VERSION: &str = "(?P<oci_cli>[^"]+)";'),
    ("crates/cli-engine/src/service_error.rs",
     r'"client_version": "Oracle-PythonCLI/(?P<oci_cli>[^"]+)"'),
    ("crates/cli-engine/src/service_error.rs",
     r"Oracle-PythonSDK/(?P<sdk>[^,\"]+)"),
    ("tests/parity/manifest.rs",
     r'"reference": \{"oci_cli": "(?P<oci_cli>[^"]+)", '
     r'"sdk": "(?P<sdk>[^"]+)", "python": "(?P<python>[^"]+)"\}'),
    ("tests/parity/manifest.rs",
     r'assert_eq!\(json\["reference"\]\["oci_cli"\], "(?P<oci_cli>[^"]+)"\)'),
)

# Active consumers that must resolve the record through this module
# rather than hardcode a pin.
_CONSUMERS = (
    "scripts/custom.py",
    "scripts/extract-regions.py",
    "scripts/extract.py",
    "scripts/generate.py",
    "scripts/inventory.py",
    "scripts/inventory_diff.py",
    "scripts/option_diff.py",
    "scripts/candidate_generation.py",
    "scripts/upgrade_report.py",
    "scripts/upgrade_proposal.py",
    "scripts/operations.py",
    "scripts/fuzz.py",
    "scripts/compatibility_report.py",
    "scripts/doctor.sh",
    "scripts/reference_install.py",
    "scripts/upstream_check.py",
)


def check_consistency(root=None, versions=None):
    """Return problems where a duplicated declaration disagrees.

    Historical snapshots (see module docstring) are not scanned.
    """
    root = Path(root) if root is not None else ROOT
    if versions is None:
        versions = load_reference_versions(root / "reference-versions.json")
    problems = []

    def read(relative):
        try:
            return (root / relative).read_text(encoding="utf-8")
        except OSError as error:
            problems.append(f"{relative}: cannot read ({error})")
            return None

    for relative, pattern in _DECLARATIONS:
        text = read(relative)
        if text is None:
            continue
        matches = list(re.finditer(pattern, text, re.MULTILINE))
        if not matches:
            problems.append(
                f"{relative}: expected duplicated reference declaration "
                f"matching /{pattern}/ is missing")
            continue
        for match in matches:
            for field, found in match.groupdict().items():
                expected = getattr(versions, field)
                if found != expected:
                    problems.append(
                        f"{relative}: {field} is {found!r}, but "
                        f"reference-versions.json pins {expected!r}")

    readme = read("README.md")
    if readme is not None:
        for required in ("mise run reference",
                         "python3 scripts/reference_install.py"):
            if required not in readme:
                problems.append(
                    "README.md: reference preparation must document "
                    f"{required!r}, which installs the pins from "
                    "reference-versions.json")
        for hardcoded in re.findall(r"\boci(?:-cli)?==[^\s'\"]+", readme):
            problems.append(
                f"README.md: hardcoded distribution pin {hardcoded!r}; "
                f"use reference-versions.json instead")

    for relative in _CONSUMERS:
        text = read(relative)
        if text is None:
            continue
        if "reference_versions" not in text:
            problems.append(
                f"{relative}: does not resolve reference versions "
                f"through scripts/reference_versions.py")
        for pin in (versions.oci_cli, versions.sdk):
            if pin in text:
                problems.append(
                    f"{relative}: hardcodes reference pin {pin!r}; "
                    f"resolve it from reference-versions.json instead")
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Resolve the pinned reference versions from "
                    "reference-versions.json")
    parser.add_argument("--file", type=Path, default=None,
                        help="reference record to read "
                             "(default: reference-versions.json)")
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("show", help="print the pinned versions (default)")
    sub.add_parser("python", help="print the pinned Python major.minor")
    sub.add_parser("oci-cli", help="print the pinned OCI CLI version")
    sub.add_parser("sdk", help="print the pinned OCI SDK version")
    sub.add_parser("pip-requirements",
                   help="print exact pip requirements for the pins")
    check = sub.add_parser(
        "check", help="verify duplicated declarations match the record")
    check.add_argument("--root", type=Path, default=None,
                       help="repository root to check (default: this one)")
    args = parser.parse_args(argv)
    try:
        versions = load_reference_versions(args.file)
        if args.command == "check":
            root = args.root
            if root is None and args.file is not None:
                root = args.file.resolve().parent
            problems = check_consistency(root, versions)
            if problems:
                for problem in problems:
                    print(f"reference pin mismatch: {problem}",
                          file=sys.stderr)
                return 1
            print(f"reference pins consistent: {versions.describe()}")
            return 0
    except ReferenceVersionError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    if args.command == "python":
        print(versions.python)
    elif args.command == "oci-cli":
        print(versions.oci_cli)
    elif args.command == "sdk":
        print(versions.sdk)
    elif args.command == "pip-requirements":
        print(" ".join(versions.pip_requirements))
    else:
        print(versions.describe())
    return 0


if __name__ == "__main__":
    sys.exit(main())
