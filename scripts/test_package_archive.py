#!/usr/bin/env python3
import hashlib
import importlib.util
import os
import pathlib
import stat
import subprocess
import tarfile
import tempfile
import time
import unittest

spec = importlib.util.spec_from_file_location(
    "package_archive", pathlib.Path(__file__).with_name("package_archive.py"))
pkg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pkg)


class PackageArchiveTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = pathlib.Path(self.tmp.name)
        os.environ["SOURCE_DATE_EPOCH"] = "1700000000"

    def tearDown(self):
        os.environ.pop("SOURCE_DATE_EPOCH", None)
        self.tmp.cleanup()

    def stage(self, name, binary=b"#!/bin/sh\necho 0.0.1\n", mtime=None):
        stage = self.dir / name
        (stage / "data").mkdir(parents=True)
        exe = stage / "roci"
        exe.write_bytes(binary)
        exe.chmod(0o777)
        notice = stage / "data" / "NOTICE"
        notice.write_bytes(b"notice\n")
        notice.chmod(0o600)
        if mtime:
            os.utime(exe, (mtime, mtime))
            os.utime(notice, (mtime, mtime))
        return stage

    def package(self, stage, out):
        code = pkg.main(["--output", str(out),
                         "--binary", str(stage / "roci"),
                         "--member", "roci",
                         "--notice", str(stage / "data" / "NOTICE")])
        self.assertEqual(code, 0)
        return out.read_bytes()

    def test_identical_across_directories_and_times(self):
        first = self.package(self.stage("a", mtime=1000),
                             self.dir / "a.tar.gz")
        time.sleep(1.1)
        second = self.package(self.stage("b", mtime=2000000000),
                              self.dir / "b.tar.gz")
        self.assertEqual(hashlib.sha256(first).hexdigest(),
                         hashlib.sha256(second).hexdigest())
        self.assertEqual(first, second)

    def test_members_normalized_and_executable_runs(self):
        archive = self.dir / "a.tar.gz"
        self.package(self.stage("a"), archive)
        with tarfile.open(archive) as tar:
            members = tar.getmembers()
            self.assertEqual([m.name for m in members],
                             ["roci", "data/NOTICE"])
            self.assertEqual(members[0].mode, 0o755)
            self.assertEqual(members[1].mode, 0o644)
            for member in members:
                self.assertEqual((member.uid, member.gid), (0, 0))
                self.assertEqual((member.uname, member.gname), ("", ""))
                self.assertEqual(member.mtime, 1700000000)
            tar.extractall(self.dir / "extracted", filter="data")
        exe = self.dir / "extracted" / "roci"
        self.assertTrue(os.access(exe, os.X_OK))
        self.assertEqual(stat.S_IMODE(exe.stat().st_mode), 0o755)
        out = subprocess.run([str(exe)], capture_output=True, text=True)
        self.assertEqual(out.stdout.strip(), "0.0.1")

    def test_changed_input_changes_digest(self):
        first = self.package(self.stage("a"), self.dir / "a.tar.gz")
        second = self.package(self.stage("b", binary=b"#!/bin/sh\necho 9\n"),
                              self.dir / "b.tar.gz")
        self.assertNotEqual(first, second)

    def test_timestamp_derivation(self):
        self.assertEqual(pkg.stable_timestamp(), 1700000000)
        os.environ["SOURCE_DATE_EPOCH"] = "bogus"
        with self.assertRaises(SystemExit):
            pkg.stable_timestamp()
        del os.environ["SOURCE_DATE_EPOCH"]
        repo = pathlib.Path(__file__).resolve().parent.parent
        self.assertGreater(pkg.stable_timestamp("v0.0.1", repo), 0)


if __name__ == "__main__":
    unittest.main()
