"""Tests for verify_clean_install.py; run:
python3 -m unittest discover -s scripts -p 'test_verify_clean_install.py'
"""

import io
import os
import struct
import tarfile
import tempfile
import unittest
from pathlib import Path

import verify_clean_install as clean


def elf(machine=0x3E):
    header = bytearray(64)
    header[:4] = b"\x7fELF"
    header[4] = 2
    header[5] = 1
    struct.pack_into("<H", header, 18, machine)
    return bytes(header)


def macho(cpu=0x0100000C):
    return b"\xcf\xfa\xed\xfe" + struct.pack("<I", cpu) + bytes(24)


def pe(machine=0x8664):
    data = bytearray(0x100)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<H", data, 0x84, machine)
    return bytes(data)


def make_archive(directory, members):
    archive = Path(directory) / "roci-test.tar.gz"
    with tarfile.open(archive, "w:gz") as tar:
        for name, (content, mode) in members.items():
            info = tarfile.TarInfo(name)
            info.size = len(content)
            info.mode = mode
            tar.addfile(info, io.BytesIO(content))
    return archive


class ArchitectureTests(unittest.TestCase):
    def test_detects_each_format_and_architecture(self):
        self.assertEqual(clean.detect_architecture(elf()), ("elf", "x86_64"))
        self.assertEqual(
            clean.detect_architecture(elf(0xB7)), ("elf", "arm64"))
        self.assertEqual(
            clean.detect_architecture(macho()), ("macho", "arm64"))
        self.assertEqual(
            clean.detect_architecture(macho(0x01000007)),
            ("macho", "x86_64"))
        self.assertEqual(clean.detect_architecture(pe()), ("pe", "x86_64"))
        self.assertEqual(
            clean.detect_architecture(pe(0xAA64)), ("pe", "arm64"))

    def test_rejects_unknown_and_truncated(self):
        with self.assertRaises(clean.CleanInstallError):
            clean.detect_architecture(b"not a binary")
        with self.assertRaises(clean.CleanInstallError):
            clean.detect_architecture(b"\x7fELF")


class ExtractTests(unittest.TestCase):
    def extract(self, members, platform_name="linux-x64"):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        archive = make_archive(tmp.name, members)
        destination = Path(tmp.name) / "install"
        destination.mkdir()
        return clean.extract_archive(archive, platform_name, destination)

    def test_extracts_expected_members(self):
        binary = self.extract({
            "roci": (elf(), 0o755),
            "data/NOTICE": (b"notice\n", 0o644),
        })
        self.assertEqual(binary.name, "roci")
        if os.name != "nt":
            self.assertTrue(os.access(binary, os.X_OK))

    def test_missing_binary_fails_without_fallback(self):
        with self.assertRaises(clean.CleanInstallError):
            self.extract({"data/NOTICE": (b"notice\n", 0o644)})

    def test_missing_notice_fails(self):
        with self.assertRaises(clean.CleanInstallError):
            self.extract({"roci": (elf(), 0o755)})

    def test_unexpected_member_fails(self):
        with self.assertRaises(clean.CleanInstallError):
            self.extract({
                "roci": (elf(), 0o755),
                "data/NOTICE": (b"notice\n", 0o644),
                "extra": (b"x", 0o644),
            })

    @unittest.skipIf(os.name == "nt", "POSIX executable bit")
    def test_nonexecutable_binary_fails(self):
        with self.assertRaises(clean.CleanInstallError):
            self.extract({
                "roci": (elf(), 0o644),
                "data/NOTICE": (b"notice\n", 0o644),
            })

    def test_mismatched_architecture_fails(self):
        with self.assertRaises(clean.CleanInstallError):
            self.extract({
                "roci": (elf(0xB7), 0o755),
                "data/NOTICE": (b"notice\n", 0o644),
            }, platform_name="linux-x64")

    def test_mismatched_format_fails(self):
        with self.assertRaises(clean.CleanInstallError):
            self.extract({
                "roci": (macho(), 0o755),
                "data/NOTICE": (b"notice\n", 0o644),
            }, platform_name="linux-arm64")


class NativeRunnerTests(unittest.TestCase):
    def test_native_macos_architectures_pass(self):
        clean.require_native("darwin-arm64", "Darwin", "arm64")
        clean.require_native("darwin-x64", "Darwin", "x86_64")

    def test_unavailable_native_runner_is_unverified(self):
        for platform_name, system, machine in (
                ("darwin-arm64", "Darwin", "x86_64"),
                ("darwin-x64", "Linux", "x86_64"),
                ("windows-x64", "Darwin", "arm64")):
            with self.assertRaises(clean.CleanInstallError) as caught:
                clean.require_native(platform_name, system, machine)
            self.assertIn("unverified", str(caught.exception))


if __name__ == "__main__":
    unittest.main()
