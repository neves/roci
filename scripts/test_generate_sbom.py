#!/usr/bin/env python3
import hashlib
import importlib.util
import pathlib
import unittest

spec = importlib.util.spec_from_file_location(
    "generate_sbom", pathlib.Path(__file__).with_name("generate-sbom.py"))
sbom_mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sbom_mod)


def metadata():
    def pkg(name, version="1.0.0", **kw):
        return {"id": f"{name}@{version}", "name": name,
                "version": version, **kw}
    packages = [
        pkg("roci", "0.0.1"),
        pkg("runtime-dep", license="MIT", checksum="a" * 64,
            source="registry+https://github.com/rust-lang/crates.io-index"),
        pkg("build-dep", license="Apache-2.0"),
        pkg("dev-dep"),
        pkg("transitive"),
    ]
    def dep(name, kind):
        return {"name": name, "pkg": f"{name}@1.0.0",
                "dep_kinds": [{"kind": kind, "target": None}]}
    nodes = [
        {"id": "roci@0.0.1", "features": [],
         "deps": [dep("runtime-dep", None), dep("build-dep", "build"),
                  dep("dev-dep", "dev")]},
        {"id": "runtime-dep@1.0.0", "features": ["std"],
         "deps": [dep("transitive", None)]},
        {"id": "build-dep@1.0.0", "features": [], "deps": []},
        {"id": "dev-dep@1.0.0", "features": [], "deps": []},
        {"id": "transitive@1.0.0", "features": [], "deps": []},
    ]
    return {"packages": packages,
            "resolve": {"root": "roci@0.0.1", "nodes": nodes}}


class SbomTests(unittest.TestCase):
    def test_runtime_build_dev_classification(self):
        sbom = sbom_mod.build_sbom(metadata(), "x86_64-unknown-linux-gnu",
                                   "roci-linux-x64.tar.gz", b"archive")
        names = {c["name"]: c for c in sbom["components"]}
        self.assertIn("runtime-dep", names)
        self.assertIn("transitive", names)
        self.assertIn("build-dep", names)
        self.assertNotIn("dev-dep", names)
        self.assertEqual(names["build-dep"]["scope"], "excluded")
        self.assertEqual(names["runtime-dep"]["licenses"],
                         [{"expression": "MIT"}])
        self.assertEqual(sbom_mod.validate(sbom), [])

    def test_digest_binds_artifact(self):
        sbom = sbom_mod.build_sbom(metadata(), "t", "a.tar.gz", b"one")
        digest = sbom["metadata"]["component"]["hashes"][0]["content"]
        self.assertEqual(digest, hashlib.sha256(b"one").hexdigest())
        other = sbom_mod.build_sbom(metadata(), "t", "a.tar.gz", b"two")
        self.assertNotEqual(
            digest,
            other["metadata"]["component"]["hashes"][0]["content"])

    def test_incomplete_inventory_fails(self):
        meta = metadata()
        meta["packages"] = [p for p in meta["packages"]
                            if p["name"] != "transitive"]
        with self.assertRaises(ValueError):
            sbom_mod.build_sbom(meta, "t", "a.tar.gz", b"x")

    def test_validate_rejects_bad_digest(self):
        sbom = sbom_mod.build_sbom(metadata(), "t", "a.tar.gz", b"x")
        sbom["metadata"]["component"]["hashes"] = []
        self.assertTrue(sbom_mod.validate(sbom))

    def test_missing_artifact_fails(self):
        rc = sbom_mod.main(["--target", "x86_64-unknown-linux-gnu",
                            "--artifact", "/nonexistent/roci.tar.gz",
                            "--output", "/nonexistent/out.json"])
        self.assertEqual(rc, 1)


if __name__ == "__main__":
    unittest.main()
