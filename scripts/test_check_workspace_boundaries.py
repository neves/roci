import copy
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import check_workspace_boundaries as boundaries


def package(name, deps=()):
    return {
        "id": f"path+file:///repo/{name}#{name}@0.1.0",
        "name": name,
        "manifest_path": f"/repo/{name}/Cargo.toml",
        "dependencies": list(deps),
    }


def dep(name, kind=None, rename=None, optional=False, target=None):
    return {
        "name": name,
        "rename": rename,
        "kind": kind,
        "optional": optional,
        "target": target,
        "path": f"/repo/{name}",
    }


def metadata(*packages):
    return {
        "workspace_members": [item["id"] for item in packages],
        "packages": list(packages),
    }


BASE = metadata(
    package("roci", [dep("roci-compute"), dep("roci-cli-engine")]),
    package("roci-compute", [dep("roci-cli-engine"), dep("roci-oci-core")]),
    package("roci-database", [dep("roci-cli-engine"), dep("roci-oci-core")]),
    package("roci-cli-engine", [dep("roci-command-data"), dep("roci-oci-core")]),
    package("roci-command-data"),
    package("roci-oci-core"),
)


def with_dep(source, dependency):
    data = copy.deepcopy(BASE)
    for item in data["packages"]:
        if item["name"] == source:
            item["dependencies"].append(dependency)
    return data


class BoundaryTests(unittest.TestCase):
    def test_current_shape_passes_with_roles(self):
        roles, errors = boundaries.check(BASE)
        self.assertEqual(errors, [])
        self.assertEqual(roles["roci"], "executable")
        self.assertEqual(roles["roci-compute"], "command group")
        self.assertEqual(roles["roci-cli-engine"], "CLI engine")
        self.assertEqual(roles["roci-oci-core"], "OCI core")

    def test_sibling_import_fails_naming_both_packages_and_rule(self):
        _, errors = boundaries.check(with_dep("roci-compute", dep("roci-database")))
        self.assertEqual(len(errors), 1)
        self.assertIn("roci-compute", errors[0])
        self.assertIn("roci-database", errors[0])
        self.assertIn("groups never import each other", errors[0])
        self.assertIn("roci-cli-engine, roci-oci-core", errors[0])

    def test_reverse_core_dependency_fails(self):
        _, errors = boundaries.check(with_dep("roci-oci-core", dep("roci-cli-engine")))
        self.assertEqual(len(errors), 1)
        self.assertIn("OCI core imports nothing", errors[0])

    def test_renamed_group_dependency_still_resolves_and_fails(self):
        renamed = dep("roci-database", rename="db")
        _, errors = boundaries.check(with_dep("roci-compute", renamed))
        self.assertEqual(len(errors), 1)
        self.assertIn("renamed as db", errors[0])
        self.assertIn("roci-database", errors[0])

    def test_engine_importing_group_fails(self):
        _, errors = boundaries.check(with_dep("roci-cli-engine", dep("roci-compute")))
        self.assertEqual(len(errors), 1)
        self.assertIn("never imports a command group", errors[0])

    def test_allowed_group_to_core_and_transitive_pass(self):
        # compute -> oci-core is already in BASE; oci-core being a
        # transitive dependency of roci via compute is not a direct
        # edge and must not be reported.
        _, errors = boundaries.check(BASE)
        self.assertEqual(errors, [])

    def test_dev_edge_passes_but_build_optional_target_edges_fail(self):
        _, errors = boundaries.check(
            with_dep("roci-compute", dep("roci-database", kind="dev"))
        )
        self.assertEqual(errors, [])
        for dependency in (
            dep("roci-database", kind="build"),
            dep("roci-database", optional=True),
            dep("roci-database", target="cfg(windows)"),
        ):
            _, errors = boundaries.check(with_dep("roci-compute", dependency))
            self.assertEqual(len(errors), 1, dependency)

    def test_unclassified_package_requests_review(self):
        data = copy.deepcopy(BASE)
        extra = package("roci-new-thing", [dep("roci-oci-core")])
        data["packages"].append(extra)
        data["workspace_members"].append(extra["id"])
        _, errors = boundaries.check(data)
        self.assertEqual(len(errors), 1)
        self.assertIn("unclassified workspace package", errors[0])
        self.assertIn("architecture review", errors[0])

    def test_external_dependencies_ignored(self):
        external = dep("serde")
        external["path"] = None
        _, errors = boundaries.check(with_dep("roci-compute", external))
        self.assertEqual(errors, [])

    def test_cli_metadata_file_exit_codes(self):
        script = Path(__file__).parent / "check_workspace_boundaries.py"
        with tempfile.TemporaryDirectory() as directory:
            good = Path(directory) / "good.json"
            good.write_text(json.dumps(BASE))
            bad = Path(directory) / "bad.json"
            bad.write_text(json.dumps(with_dep("roci-compute", dep("roci-database"))))
            ok = subprocess.run(
                [sys.executable, str(script), "--metadata", str(good)],
                capture_output=True,
                text=True,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)
            self.assertIn("boundaries OK", ok.stdout)
            failed = subprocess.run(
                [sys.executable, str(script), "--metadata", str(bad)],
                capture_output=True,
                text=True,
            )
            self.assertEqual(failed.returncode, 1)
            self.assertIn("roci-database", failed.stderr)


if __name__ == "__main__":
    unittest.main()
