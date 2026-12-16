"""Tests for reference_install.py; run:
python3 -m unittest discover -s scripts -p 'test_reference_install.py'

A fake runner simulates interpreters, venv creation and pip against a
state file inside each fake venv, so no network or real installation
is involved.
"""

import json
import tempfile
import unittest
from pathlib import Path

import reference_install
from reference_install import (
    ReferenceInstallError, candidate_metadata_path,
    candidate_venv_path, candidate_versions, install,
    install_candidate, load_candidate_metadata, mismatches,
    require_candidate_ready,
)
from reference_versions import ReferenceVersions

VERSIONS = ReferenceVersions(python="3.12", oci_cli="3.98.0", sdk="2.194.0")
PINS = {"oci-cli": "3.98.0", "oci": "2.194.0"}


def write_state(venv, python=(3, 12, 3), distributions=None, pip=True):
    venv = Path(venv)
    (venv / "bin").mkdir(parents=True, exist_ok=True)
    (venv / "pyvenv.cfg").write_text("home = /usr/bin\n", encoding="utf-8")
    (venv / "bin" / "python").write_text("", encoding="utf-8")
    state = {"python": list(python), "distributions": distributions or {},
             "pip": pip}
    (venv / "bin" / ".fake-state.json").write_text(
        json.dumps(state), encoding="utf-8")
    if distributions:
        (venv / "bin" / "oci").write_text(
            f"#!{venv.resolve()}/bin/python\n", encoding="utf-8")
    return venv


def read_state(venv):
    return json.loads(
        (Path(venv) / "bin" / ".fake-state.json").read_text(
            encoding="utf-8"))


class FakeRunner:
    """Simulate probe / venv / ensurepip / pip commands."""

    def __init__(self, base_python=(3, 12, 3), pip_fails=False,
                 installs=None, incompatible=False):
        self.base_python = list(base_python)
        self.pip_fails = pip_fails
        # None: install exactly the requested requirements, like pip.
        self.installs = installs
        self.incompatible = incompatible
        self.calls = []

    def __call__(self, command, capture=False):
        self.calls.append(command)
        python, args = Path(command[0]), command[1:]
        if python.name == "oci" and args in (["--version"],
                                             ["--help"]):
            state = read_state(python.parent.parent)
            version = state["distributions"].get("oci-cli")
            if args == ["--version"]:
                return 0, f"{version}\n", ""
            return 0, "Usage: oci [OPTIONS] COMMAND [ARGS]...\n", ""
        if args[:2] == ["-I", "-c"]:  # probe
            venv = python.parent.parent
            state_file = venv / "bin" / ".fake-state.json"
            if state_file.is_file():
                state = json.loads(state_file.read_text(encoding="utf-8"))
                info = {"python": state["python"], "prefix": str(venv),
                        "distributions": {
                            name: state["distributions"].get(name)
                            for name in PINS},
                        "installed": [
                            {"name": name, "version": version}
                            for name, version in sorted(
                                state["distributions"].items())]}
            else:
                info = {"python": self.base_python, "prefix": "/usr",
                        "distributions": {name: None for name in PINS},
                        "installed": []}
            return 0, json.dumps(info), ""
        if args[1:3] == ["-m", "venv"]:
            write_state(Path(args[3]), python=tuple(self.base_python))
            return 0, "", ""
        venv = python.parent.parent
        state = read_state(venv)
        if args[1:4] == ["-m", "pip", "--version"]:
            return (0 if state["pip"] else 1), "", ""
        if args[1:3] == ["-m", "ensurepip"]:
            state["pip"] = True
            write_state(venv, tuple(state["python"]),
                        state["distributions"], pip=True)
            return 0, "", ""
        if args[1:4] == ["-m", "pip", "install"]:
            if self.incompatible:
                # pip's resolver rejects the pair; nothing lands.
                return 1, "", ""
            if self.pip_fails:
                # Interrupted install: one distribution landed.
                state["distributions"] = {"oci-cli": PINS["oci-cli"]}
                write_state(venv, tuple(state["python"]),
                            state["distributions"], state["pip"])
                return 1, "", ""
            if self.installs is not None:
                state["distributions"] = dict(self.installs)
            else:
                state["distributions"] = dict(
                    requirement.split("==") for requirement in args
                    if "==" in requirement)
            write_state(venv, tuple(state["python"]),
                        state["distributions"], state["pip"])
            return 0, "", ""  # write_state regenerates bin/oci
        raise AssertionError(f"unexpected command: {command}")

    def installs_made(self):
        return [call for call in self.calls if "install" in call]


class InstallTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.venv = Path(self.directory.name) / "reference"

    def run_install(self, runner, **kwargs):
        return install(self.venv, "/usr/bin/python3.12", VERSIONS,
                       runner=runner, **kwargs)

    def test_fresh_create_installs_pins_and_verifies(self):
        runner = FakeRunner()
        status = self.run_install(runner)
        self.assertIn("(created)", status)
        self.assertEqual(read_state(self.venv)["distributions"], PINS)
        pip = runner.installs_made()
        self.assertEqual(len(pip), 1)
        # Installed with the staging venv interpreter's own pip, with
        # the exact authoritative requirements.
        self.assertIn("staging", pip[0][0])
        self.assertEqual(pip[0][-2:], VERSIONS.pip_requirements)
        shebang = (self.venv / "bin" / "oci").read_text(
            encoding="utf-8").splitlines()[0]
        self.assertEqual(
            shebang, f"#!{self.venv.resolve()}/bin/python")
        leftovers = [p.name for p in self.venv.parent.iterdir()
                     if "staging" in p.name or "previous" in p.name]
        self.assertEqual(leftovers, [])

    def test_matching_environment_is_reused_without_install(self):
        write_state(self.venv, distributions=PINS)
        runner = FakeRunner()
        status = self.run_install(runner)
        self.assertIn("(reused)", status)
        self.assertEqual(runner.installs_made(), [])

    def test_wrong_sdk_is_repaired_in_place(self):
        write_state(self.venv, distributions={
            "oci-cli": "3.98.0", "oci": "2.190.0"})
        runner = FakeRunner()
        status = self.run_install(runner)
        self.assertIn("(repaired)", status)
        self.assertEqual(read_state(self.venv)["distributions"], PINS)
        self.assertTrue(runner.installs_made()[0][0].startswith(
            str(self.venv)))

    def test_partial_environment_is_never_accepted(self):
        write_state(self.venv, distributions={"oci-cli": "3.98.0"})
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "oci is not installed"):
            self.run_install(FakeRunner(), check_only=True)
        # A retry repairs the partial environment.
        status = self.run_install(FakeRunner())
        self.assertIn("(repaired)", status)

    def test_interrupted_fresh_install_leaves_no_target(self):
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "was not accepted"):
            self.run_install(FakeRunner(pip_fails=True))
        self.assertFalse(self.venv.exists())
        self.assertEqual(list(self.venv.parent.iterdir()), [])
        # Retry recovers from empty storage.
        self.assertIn("(created)", self.run_install(FakeRunner()))

    def test_wrong_version_after_install_is_rejected(self):
        runner = FakeRunner(installs={"oci-cli": "3.98.0",
                                      "oci": "2.190.0"})
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "oci 2.190.0 is installed"):
            self.run_install(runner)
        self.assertFalse(self.venv.exists())

    def test_incompatible_python_venv_is_rebuilt(self):
        write_state(self.venv, python=(3, 11, 9), distributions=PINS)
        status = self.run_install(FakeRunner())
        self.assertIn("(created)", status)
        self.assertEqual(read_state(self.venv)["python"], [3, 12, 3])

    def test_unrelated_files_are_never_destroyed(self):
        write_state(self.venv, python=(3, 11, 9), distributions=PINS)
        keep = self.venv / "notes.txt"
        keep.write_text("mine\n", encoding="utf-8")
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "unrelated file.*notes.txt"):
            self.run_install(FakeRunner())
        self.assertEqual(keep.read_text(encoding="utf-8"), "mine\n")

    def test_non_venv_target_is_refused_untouched(self):
        self.venv.mkdir()
        keep = self.venv / "keep.txt"
        keep.write_text("mine\n", encoding="utf-8")
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "not a Python virtual environment"):
            self.run_install(FakeRunner())
        self.assertEqual(keep.read_text(encoding="utf-8"), "mine\n")

    def test_wrong_base_python_fails_before_creating(self):
        runner = FakeRunner(base_python=(3, 13, 0))
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "requires Python 3.12.*3.13.0"):
            self.run_install(runner)
        self.assertFalse(self.venv.exists())
        self.assertEqual(
            [c for c in runner.calls if "venv" in c], [])

    def test_missing_pip_is_bootstrapped_with_ensurepip(self):
        write_state(self.venv, distributions={}, pip=False)
        status = self.run_install(FakeRunner())
        self.assertIn("(repaired)", status)
        self.assertEqual(read_state(self.venv)["distributions"], PINS)

    def test_broken_entry_point_is_force_reinstalled(self):
        write_state(self.venv, distributions=PINS)
        (self.venv / "bin" / "oci").write_text(
            "#!/elsewhere/bin/python\n", encoding="utf-8")
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "outside the venv"):
            self.run_install(FakeRunner(), check_only=True)
        runner = FakeRunner()
        self.assertIn("(repaired)", self.run_install(runner))
        self.assertIn("--force-reinstall", runner.installs_made()[0])

    def test_check_only_missing_environment(self):
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "does not exist"):
            self.run_install(FakeRunner(), check_only=True)


class MismatchTest(unittest.TestCase):
    def test_reports_each_problem(self):
        info = {"python": [3, 11, 0], "prefix": "/elsewhere",
                "distributions": {"oci-cli": None, "oci": "1.0.0"}}
        problems = mismatches(info, Path("/tmp/reference"), VERSIONS)
        self.assertEqual(len(problems), 4)
        self.assertIn("Python 3.11.0", problems[0])

    def test_unusable_interpreter(self):
        self.assertEqual(
            mismatches(None, Path("/tmp/reference"), VERSIONS),
            ["interpreter is missing or does not run"])


CANDIDATE = {"oci-cli": "3.99.0", "oci": "2.195.0"}


class CandidateTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.venv = self.root / "candidate"
        self.accepted = self.root / "reference"

    def run_candidate(self, runner, venv=None, **kwargs):
        return install_candidate(
            self.venv if venv is None else venv,
            "/usr/bin/python3.12", VERSIONS, CANDIDATE["oci-cli"],
            CANDIDATE["oci"], runner=runner, **kwargs)

    def test_candidate_versions_validated_and_accepted_immutable(self):
        versions = candidate_versions(VERSIONS, "3.99.0", "2.195.0")
        self.assertEqual(versions.python, VERSIONS.python)
        self.assertEqual(VERSIONS.oci_cli, "3.98.0")
        for bad in ("3.99", "v3.99.0", ">=3.99.0", "3.99.0rc1", ""):
            with self.assertRaisesRegex(ReferenceInstallError,
                                        "exact X.Y.Z"):
                candidate_versions(VERSIONS, bad, "2.195.0")
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "accepted reference pair"):
            candidate_versions(VERSIONS, "3.98.0", "2.194.0")

    def test_storage_keyed_by_interpreter_and_packages(self):
        versions = candidate_versions(VERSIONS, "3.99.0", "2.195.0")
        path = candidate_venv_path(versions, root=self.root)
        self.assertEqual(
            path, self.root / "target" / "reference-candidates" /
            "py3.12-oci-cli-3.99.0-sdk-2.195.0")
        other_sdk = candidate_versions(VERSIONS, "3.99.0", "2.196.0")
        self.assertNotEqual(path, candidate_venv_path(
            other_sdk, root=self.root))

    def test_fresh_candidate_records_ready_metadata(self):
        write_state(self.accepted, distributions=PINS)
        accepted_before = (self.accepted / "bin" /
                           ".fake-state.json").read_bytes()
        runner = FakeRunner()
        status = self.run_candidate(runner)
        self.assertIn("candidate reference environment ready", status)
        self.assertIn("(created)", status)
        self.assertEqual(read_state(self.venv)["distributions"],
                         CANDIDATE)
        # Accepted environment untouched; candidate used its own pip.
        self.assertEqual((self.accepted / "bin" /
                          ".fake-state.json").read_bytes(),
                         accepted_before)
        pip = runner.installs_made()
        self.assertEqual(pip[0][-2:], ["oci-cli==3.99.0",
                                       "oci==2.195.0"])
        metadata = load_candidate_metadata(self.venv)
        self.assertEqual(metadata["setup_outcome"], "ready")
        self.assertEqual(metadata["requested"],
                         {"python": "3.12", "oci_cli": "3.99.0",
                          "sdk": "2.195.0"})
        self.assertEqual(metadata["accepted"]["oci_cli"], "3.98.0")
        self.assertEqual(metadata["actual"]["python"], "3.12.3")
        self.assertEqual(metadata["actual"]["distributions"],
                         CANDIDATE)
        self.assertIn({"name": "oci", "version": "2.195.0"},
                      metadata["actual"]["dependencies"])
        self.assertEqual(metadata["interpreter"],
                         str(self.venv / "bin" / "python"))
        self.assertEqual(metadata["cli"], str(self.venv / "bin" /
                                              "oci"))
        self.assertEqual(
            metadata["verification"]["version"]["output"], "3.99.0")
        self.assertEqual(
            metadata["verification"]["help"]["exit_code"], 0)
        self.assertIsNone(metadata["error"])
        # The comparison gate accepts exactly this state.
        ready = require_candidate_ready(
            self.venv,
            candidate_versions(VERSIONS, "3.99.0", "2.195.0"),
            runner=FakeRunner())
        self.assertEqual(ready["setup_outcome"], "ready")

    def test_matching_candidate_reused_and_check_writes_nothing(self):
        self.run_candidate(FakeRunner())
        metadata_before = candidate_metadata_path(
            self.venv).read_bytes()
        runner = FakeRunner()
        self.assertIn("(checked;", self.run_candidate(
            runner, check_only=True))
        self.assertEqual(runner.installs_made(), [])
        self.assertEqual(candidate_metadata_path(self.venv).read_bytes(),
                         metadata_before)
        runner = FakeRunner()
        self.assertIn("(reused)", self.run_candidate(runner))
        self.assertEqual(runner.installs_made(), [])

    def test_check_requires_recorded_ready_metadata(self):
        # Environment matches but no metadata was ever recorded.
        write_state(self.venv, distributions=CANDIDATE)
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "metadata .* unavailable"):
            self.run_candidate(FakeRunner(), check_only=True)
        # Failed outcome is not comparable.
        self.run_candidate(FakeRunner())
        metadata = load_candidate_metadata(self.venv)
        metadata["setup_outcome"] = "failed"
        metadata["error"] = "simulated"
        candidate_metadata_path(self.venv).write_text(
            json.dumps(metadata), encoding="utf-8")
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "not ready for comparison"):
            require_candidate_ready(self.venv, runner=FakeRunner())

    def test_drifted_candidate_is_not_comparable(self):
        self.run_candidate(FakeRunner())
        write_state(self.venv, distributions={
            "oci-cli": "3.99.0", "oci": "2.194.0"})
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "no longer matches"):
            require_candidate_ready(self.venv, runner=FakeRunner())

    def test_incompatible_pair_fails_and_preserves_accepted(self):
        write_state(self.accepted, distributions=PINS)
        accepted_before = (self.accepted / "bin" /
                           ".fake-state.json").read_bytes()
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "pip install .* failed"):
            self.run_candidate(FakeRunner(incompatible=True))
        self.assertFalse(self.venv.exists())
        metadata = load_candidate_metadata(self.venv)
        self.assertEqual(metadata["setup_outcome"], "failed")
        self.assertIsNone(metadata["actual"])
        self.assertIn("failed", metadata["error"])
        self.assertEqual((self.accepted / "bin" /
                          ".fake-state.json").read_bytes(),
                         accepted_before)
        self.assertEqual(VERSIONS.oci_cli, "3.98.0")
        with self.assertRaisesRegex(ReferenceInstallError,
                                    "not ready for comparison"):
            require_candidate_ready(self.venv, runner=FakeRunner())
        # Retry with a compatible resolution recovers.
        self.assertIn("(created)", self.run_candidate(FakeRunner()))

    def test_failed_rebuild_preserves_previous_candidate(self):
        # A non-matching candidate is rebuilt in staging, never
        # repaired in place, so failure leaves it byte-identical.
        write_state(self.venv, distributions={
            "oci-cli": "3.99.0", "oci": "2.194.0"})
        before = (self.venv / "bin" / ".fake-state.json").read_bytes()
        with self.assertRaises(ReferenceInstallError):
            self.run_candidate(FakeRunner(pip_fails=True))
        self.assertEqual(
            (self.venv / "bin" / ".fake-state.json").read_bytes(),
            before)
        self.assertEqual(load_candidate_metadata(
            self.venv)["setup_outcome"], "failed")

    def test_candidate_overlapping_accepted_is_refused(self):
        original = reference_install.DEFAULT_VENV
        reference_install.DEFAULT_VENV = self.accepted
        self.addCleanup(
            setattr, reference_install, "DEFAULT_VENV", original)
        write_state(self.accepted, distributions=PINS)
        for target in (self.accepted, self.accepted / "nested"):
            with self.assertRaisesRegex(ReferenceInstallError,
                                        "overlaps the accepted"):
                self.run_candidate(FakeRunner(), venv=target)
        self.assertFalse(candidate_metadata_path(
            self.accepted).exists())
        self.assertEqual(read_state(self.accepted)["distributions"],
                         PINS)


class MainTest(unittest.TestCase):
    def test_check_missing_venv_exits_nonzero(self):
        with tempfile.TemporaryDirectory() as directory:
            code = reference_install.main(
                ["--check", "--venv", str(Path(directory) / "absent")])
        self.assertEqual(code, 1)

    def test_candidate_flags_must_be_paired(self):
        with self.assertRaises(SystemExit) as raised:
            reference_install.main(["--candidate-oci-cli", "3.99.0"])
        self.assertEqual(raised.exception.code, 2)

    def test_candidate_check_missing_env_exits_nonzero(self):
        with tempfile.TemporaryDirectory() as directory:
            venv = Path(directory) / "absent"
            code = reference_install.main(
                ["--check", "--venv", str(venv),
                 "--candidate-oci-cli", "3.99.0",
                 "--candidate-sdk", "2.195.0"])
            # --check writes no metadata.
            self.assertFalse(candidate_metadata_path(venv).exists())
        self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main()
