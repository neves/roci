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
from reference_install import ReferenceInstallError, install, mismatches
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
                 installs=None):
        self.base_python = list(base_python)
        self.pip_fails = pip_fails
        self.installs = PINS if installs is None else installs
        self.calls = []

    def __call__(self, command, capture=False):
        self.calls.append(command)
        python, args = Path(command[0]), command[1:]
        if args[:2] == ["-I", "-c"]:  # probe
            venv = python.parent.parent
            state_file = venv / "bin" / ".fake-state.json"
            if state_file.is_file():
                state = json.loads(state_file.read_text(encoding="utf-8"))
                info = {"python": state["python"], "prefix": str(venv),
                        "distributions": {
                            name: state["distributions"].get(name)
                            for name in PINS}}
            else:
                info = {"python": self.base_python, "prefix": "/usr",
                        "distributions": {name: None for name in PINS}}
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
            if self.pip_fails:
                # Interrupted install: one distribution landed.
                state["distributions"] = {"oci-cli": PINS["oci-cli"]}
                write_state(venv, tuple(state["python"]),
                            state["distributions"], state["pip"])
                return 1, "", ""
            state["distributions"] = dict(self.installs)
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


class MainTest(unittest.TestCase):
    def test_check_missing_venv_exits_nonzero(self):
        with tempfile.TemporaryDirectory() as directory:
            code = reference_install.main(
                ["--check", "--venv", str(Path(directory) / "absent")])
        self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main()
