#!/usr/bin/env python3
import gzip
import importlib.util
import io
import pathlib
import tarfile
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "reproducibility", pathlib.Path(__file__).with_name("reproducibility.py"))
repro = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repro)


def archive(members, gzip_mtime=0):
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w") as tar:
        for name, content, mtime, mode in members:
            info = tarfile.TarInfo(name)
            info.size = len(content)
            info.mtime = mtime
            info.mode = mode
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            tar.addfile(info, io.BytesIO(content))
    return gzip.compress(raw.getvalue(), mtime=gzip_mtime)


class CompareTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = pathlib.Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def write(self, name, data):
        path = self.dir / name
        path.write_bytes(data)
        return path

    def test_identical(self):
        data = archive([("roci", b"binary", 100, 0o755)])
        report = repro.compare(self.write("a.tgz", data),
                               self.write("b.tgz", data))
        self.assertTrue(report["identical"])
        self.assertEqual(report["classification"], "identical")

    def test_altered_member_is_content(self):
        left = archive([("roci", b"binary", 100, 0o755),
                        ("data/NOTICE", b"notice", 100, 0o644)])
        right = archive([("roci", b"binary!", 100, 0o755),
                         ("data/NOTICE", b"notice", 100, 0o644)])
        report = repro.compare(self.write("a.tgz", left),
                               self.write("b.tgz", right))
        self.assertFalse(report["identical"])
        self.assertEqual(report["classification"], "member-content")

    def test_timestamp_only_is_separate(self):
        left = archive([("roci", b"binary", 100, 0o755)], gzip_mtime=100)
        right = archive([("roci", b"binary", 200, 0o755)], gzip_mtime=200)
        report = repro.compare(self.write("a.tgz", left),
                               self.write("b.tgz", right))
        self.assertEqual(report["classification"], "timestamp-only")

    def test_metadata_and_order_and_gzip(self):
        base = [("roci", b"binary", 100, 0o755),
                ("data/NOTICE", b"notice", 100, 0o644)]
        mode = archive([("roci", b"binary", 100, 0o644), base[1]])
        report = repro.compare(self.write("a.tgz", archive(base)),
                               self.write("b.tgz", mode))
        self.assertEqual(report["classification"], "member-metadata")
        report = repro.compare(self.write("a.tgz", archive(base)),
                               self.write("b.tgz", archive(base[::-1])))
        self.assertEqual(report["classification"], "member-set-or-order")
        report = repro.compare(
            self.write("a.tgz", archive(base, gzip_mtime=100)),
            self.write("b.tgz", archive(base, gzip_mtime=200)))
        self.assertEqual(report["classification"], "gzip-container")

    def test_plain_files(self):
        report = repro.compare(self.write("a", b"same"),
                               self.write("b", b"different"))
        self.assertEqual(report["classification"], "content")


if __name__ == "__main__":
    unittest.main()
