#!/usr/bin/env python3
"""Verify a staged release archive as a clean installation.

Extracts the archive into a temporary directory (whose path contains
spaces), with a fresh home and a restricted PATH, then runs the
installed executable by absolute path from an unrelated directory:
version, nested help, a validation failure, and a signed loopback
request with disposable credentials. The harness never falls back to
a developer-installed binary: every invocation uses the extracted
path, and a missing or nonexecutable archive member fails the check.

Usage:
    python3 scripts/verify_clean_install.py ARCHIVE --platform PLATFORM \
        --expected-version VERSION

Platforms match scripts/package-release.sh: linux-x64, linux-arm64,
linux-x64-musl, linux-arm64-musl, darwin-x64, darwin-arm64,
windows-x64. Nothing is published or installed into system locations;
all state lives in a temporary directory that is removed on exit.
"""

import argparse
import base64
import hashlib
import http.server
import json
import os
import platform as host_platform
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import threading
from pathlib import Path

# platform -> (binary name, expected architecture, object format)
PLATFORMS = {
    "linux-x64": ("roci", "x86_64", "elf"),
    "linux-arm64": ("roci", "arm64", "elf"),
    "linux-x64-musl": ("roci", "x86_64", "elf"),
    "linux-arm64-musl": ("roci", "arm64", "elf"),
    "darwin-x64": ("roci", "x86_64", "macho"),
    "darwin-arm64": ("roci", "arm64", "macho"),
    "windows-x64": ("roci.exe", "x86_64", "pe"),
}

ELF_MACHINES = {0x3E: "x86_64", 0xB7: "arm64"}
MACHO_CPUS = {0x01000007: "x86_64", 0x0100000C: "arm64"}
PE_MACHINES = {0x8664: "x86_64", 0xAA64: "arm64"}


class CleanInstallError(Exception):
    pass


def detect_architecture(data):
    """Return (format, architecture) for ELF, Mach-O, or PE bytes."""
    if data[:4] == b"\x7fELF":
        if len(data) < 20:
            raise CleanInstallError("truncated ELF header")
        endian = "<" if data[5] == 1 else ">"
        machine = struct.unpack(endian + "H", data[18:20])[0]
        return "elf", ELF_MACHINES.get(machine, f"elf-machine-{machine:#x}")
    if data[:4] in (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe"):
        cpu = struct.unpack("<I", data[4:8])[0]
        return "macho", MACHO_CPUS.get(cpu, f"macho-cpu-{cpu:#x}")
    if data[:4] in (b"\xfe\xed\xfa\xcf", b"\xfe\xed\xfa\xce"):
        cpu = struct.unpack(">I", data[4:8])[0]
        return "macho", MACHO_CPUS.get(cpu, f"macho-cpu-{cpu:#x}")
    if data[:2] == b"MZ":
        if len(data) < 0x40:
            raise CleanInstallError("truncated PE header")
        offset = struct.unpack("<I", data[0x3C:0x40])[0]
        if data[offset:offset + 4] != b"PE\0\0":
            raise CleanInstallError("missing PE signature")
        machine = struct.unpack("<H", data[offset + 4:offset + 6])[0]
        return "pe", PE_MACHINES.get(machine, f"pe-machine-{machine:#x}")
    raise CleanInstallError("unrecognized executable format")


def extract_archive(archive, platform_name, destination):
    """Extract and validate archive members; return the binary path."""
    binary_name, expected_arch, expected_format = PLATFORMS[platform_name]
    try:
        tar = tarfile.open(archive, "r:gz")
    except (tarfile.TarError, OSError) as error:
        raise CleanInstallError(f"cannot open archive: {error}") from error
    with tar:
        members = {member.name: member for member in tar.getmembers()}
        expected = {binary_name, "data/NOTICE"}
        if set(members) != expected:
            raise CleanInstallError(
                f"archive members {sorted(members)} != expected "
                f"{sorted(expected)}")
        for name, member in members.items():
            if not member.isfile():
                raise CleanInstallError(f"archive member {name} is not a file")
            source = tar.extractfile(member)
            if source is None:
                raise CleanInstallError(f"cannot read archive member {name}")
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(source.read())
            if os.name != "nt":
                target.chmod(member.mode & 0o777)
    binary = destination / binary_name
    notice = destination / "data" / "NOTICE"
    if not notice.read_bytes().strip():
        raise CleanInstallError("NOTICE is empty")
    if os.name != "nt" and not os.access(binary, os.X_OK):
        raise CleanInstallError(f"{binary_name} is not executable")
    found_format, found_arch = detect_architecture(binary.read_bytes()[:4096])
    if (found_format, found_arch) != (expected_format, expected_arch):
        raise CleanInstallError(
            f"archive targets {found_format}/{found_arch}, expected "
            f"{expected_format}/{expected_arch} for {platform_name}")
    return binary


def restricted_env(home):
    """Environment with fresh home and no developer tools on PATH."""
    env = {
        "HOME": str(home),
        "USERPROFILE": str(home),
        "PATH": os.defpath,
        "TMPDIR": str(home),
        "TEMP": str(home),
        "TMP": str(home),
    }
    if os.name == "nt":
        # The Windows loader needs SystemRoot; it grants no tool access.
        for name in ("SystemRoot", "WINDIR"):
            if name in os.environ:
                env[name] = os.environ[name]
    return env


def run(binary, args, env, cwd, stdin=b""):
    return subprocess.run(
        [str(binary), *args], env=env, cwd=cwd, input=stdin,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60)


def check(condition, message):
    if not condition:
        raise CleanInstallError(message)


def generate_disposable_key(directory):
    """Generate a throwaway RSA key; never a real credential."""
    key = directory / "key.pem"
    ssh_keygen = shutil.which("ssh-keygen")
    if ssh_keygen:
        result = subprocess.run(
            [ssh_keygen, "-q", "-t", "rsa", "-b", "2048", "-m", "PEM",
             "-N", "", "-f", str(key)],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
        if result.returncode == 0 and key.exists():
            return key
    openssl = shutil.which("openssl")
    if openssl:
        result = subprocess.run(
            [openssl, "genrsa", "-out", str(key), "2048"],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120)
        if result.returncode == 0 and key.exists():
            return key
    # Pure-Python fallback (e.g. Windows runners without ssh-keygen on
    # PATH): generate a throwaway 2048-bit RSA key and write PKCS#1 PEM.
    key.write_text(_disposable_rsa_pem())
    return key


def _prime(bits):
    import secrets
    small = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37]
    while True:
        n = secrets.randbits(bits) | (1 << (bits - 1)) | 1
        if any(n % prime == 0 for prime in small):
            continue
        d, r = n - 1, 0
        while d % 2 == 0:
            d //= 2
            r += 1
        for a in small:
            x = pow(a, d, n)
            if x in (1, n - 1):
                continue
            for _ in range(r - 1):
                x = x * x % n
                if x == n - 1:
                    break
            else:
                break
        else:
            return n


def _der_length(length):
    if length < 128:
        return bytes([length])
    encoded = length.to_bytes((length.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(encoded)]) + encoded


def _der_integer(value):
    encoded = value.to_bytes(max(1, (value.bit_length() + 7) // 8), "big")
    if encoded[0] & 0x80:
        encoded = b"\0" + encoded
    return b"\x02" + _der_length(len(encoded)) + encoded


def _disposable_rsa_pem():
    p, q = _prime(1024), _prime(1024)
    if p == q:
        q = _prime(1024)
    n, phi, e = p * q, (p - 1) * (q - 1), 65537
    d = pow(e, -1, phi)
    body = b"".join(_der_integer(value) for value in (
        0, n, e, d, p, q, d % (p - 1), d % (q - 1), pow(q, -1, p)))
    der = b"\x30" + _der_length(len(body)) + body
    encoded = base64.encodebytes(der).decode()
    return ("-----BEGIN RSA PRIVATE KEY-----\n" + encoded
            + "-----END RSA PRIVATE KEY-----\n")


class LoopbackHandler(http.server.BaseHTTPRequestHandler):
    requests = []

    def do_GET(self):
        type(self).requests.append(
            (self.command, self.path, dict(self.headers)))
        body = json.dumps([{
            "name": "us-ashburn-1", "key": "IAD",
            "isHomeRegion": True, "status": "READY",
        }]).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def signed_loopback_request(binary, env, home, cwd):
    """Run iam region list against loopback; return request evidence."""
    oci_dir = home / ".oci"
    oci_dir.mkdir(parents=True, exist_ok=True)
    key = generate_disposable_key(oci_dir)
    config = oci_dir / "config"
    config.write_text(
        "[DEFAULT]\n"
        "tenancy=test-tenancy\n"
        "user=test-user\n"
        "fingerprint=test-fingerprint\n"
        "region=us-ashburn-1\n"
        f"key_file={key}\n")
    if os.name != "nt":
        key.chmod(0o600)
        config.chmod(0o600)
    LoopbackHandler.requests = []
    server = http.server.HTTPServer(("127.0.0.1", 0), LoopbackHandler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        endpoint = f"http://127.0.0.1:{server.server_address[1]}"
        result = run(binary, ["iam", "region", "list", "--no-retry",
                              "--endpoint", endpoint], env, cwd)
    finally:
        server.shutdown()
        server.server_close()
    check(result.returncode == 0,
          f"signed loopback request exited {result.returncode}: "
          f"{result.stderr.decode(errors='replace')[:400]}")
    check(b"us-ashburn-1" in result.stdout,
          "loopback response region missing from stdout")
    check(len(LoopbackHandler.requests) == 1,
          f"expected 1 loopback request, got {len(LoopbackHandler.requests)}")
    method, path, headers = LoopbackHandler.requests[0]
    authorization = next((v for k, v in headers.items()
                          if k.lower() == "authorization"), "")
    check(method == "GET" and path.startswith("/20160918/regions"),
          f"unexpected loopback request {method} {path}")
    check('Signature version="1"' in authorization
          and "test-tenancy/test-user/test-fingerprint" in authorization
          and "signature=" in authorization,
          "loopback request was not signed with the disposable profile")
    return {"method": method, "path": path, "signed": True}


HOST_SYSTEMS = {"elf": "Linux", "macho": "Darwin", "pe": "Windows"}


def require_native(platform_name, system=None, machine=None):
    """Fail as unverified when this host cannot natively run the archive."""
    _, expected_arch, expected_format = PLATFORMS[platform_name]
    system = system or host_platform.system()
    machine = machine or host_platform.machine()
    machine = {"x86_64": "x86_64", "AMD64": "x86_64",
               "arm64": "arm64", "aarch64": "arm64"}.get(machine, machine)
    if system != HOST_SYSTEMS[expected_format] or machine != expected_arch:
        raise CleanInstallError(
            f"unverified: no native {platform_name} runner "
            f"(host is {system} {machine})")


def verify(archive, platform_name, expected_version, native=False):
    """Verify one archive; return a JSON-serializable evidence record."""
    archive = Path(archive)
    if platform_name not in PLATFORMS:
        raise CleanInstallError(f"unknown platform {platform_name}")
    if native:
        require_native(platform_name)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory(prefix="roci clean install ") as tmp:
        root = Path(tmp)
        install = root / "installed product"
        home = root / "fresh home"
        unrelated = root / "unrelated directory"
        for directory in (install, home, unrelated):
            directory.mkdir()
        binary = extract_archive(archive, platform_name, install)
        env = restricted_env(home)
        mode = oct(binary.stat().st_mode & 0o777)

        version = run(binary, ["--version"], env, unrelated)
        check(version.returncode == 0,
              f"--version exited {version.returncode}")
        actual = version.stdout.decode().strip().strip("\r")
        check(actual == expected_version,
              f"version {actual!r} != expected {expected_version!r}")

        help_result = run(
            binary, ["iam", "availability-domain", "list", "--help"],
            env, unrelated)
        check(help_result.returncode == 0,
              f"nested help exited {help_result.returncode}")
        help_text = help_result.stdout.decode(errors="replace")
        for option in ("--compartment-id", "--all", "--from-json"):
            check(option in help_text,
                  f"nested help missing {option} (embedded data?)")

        invalid = run(binary, ["iam", "region", "list",
                               "--no-such-option"], env, unrelated)
        check(invalid.returncode != 0,
              "validation failure unexpectedly exited 0")
        check(bool(invalid.stderr.strip() or invalid.stdout.strip()),
              "validation failure produced no diagnostic")

        # Missing config: fresh home has no profile; the command must
        # fail with a config diagnostic, create nothing, and never read
        # a real profile (HOME/USERPROFILE point at the fresh home).
        missing = run(binary, ["iam", "region", "list", "--no-retry",
                               "--endpoint", "http://127.0.0.1:9"],
                      env, unrelated)
        check(missing.returncode != 0,
              "missing-config invocation unexpectedly exited 0")
        diagnostic = (missing.stdout + missing.stderr).decode(
            errors="replace").lower()
        check("config" in diagnostic,
              "missing-config failure gave no config diagnostic")
        check(not (home / ".oci" / "config").exists(),
              "missing-config invocation created a config file")

        # A sentinel beside the working directory must survive every
        # invocation byte-for-byte (no stray replacement or cleanup).
        sentinel = unrelated / "sentinel file.txt"
        sentinel.write_bytes(b"preserve me\n")

        request = signed_loopback_request(binary, env, home, unrelated)
        check(sentinel.read_bytes() == b"preserve me\n",
              "sentinel file was modified")
        installed = sorted(
            str(path.relative_to(install))
            for path in install.rglob("*") if path.is_file())
        check(installed == sorted([binary.name, "data/NOTICE"]),
              f"install directory changed: {installed}")
        evidence = {
            "platform": platform_name,
            "archive_sha256": digest,
            "binary": binary.name,
            "mode": mode,
            "version": actual,
            "host": f"{host_platform.system()} {host_platform.machine()}",
            "install_path_has_spaces": " " in str(install),
            "signed_loopback_request": request,
            "missing_config_rejected": True,
            "sentinel_preserved": True,
        }
    check(not root.exists(), "temporary installation was not cleaned up")
    evidence["temporary_files_cleaned"] = True
    return evidence


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive")
    parser.add_argument("--platform", required=True, choices=sorted(PLATFORMS))
    parser.add_argument("--expected-version", required=True)
    parser.add_argument("--require-native", action="store_true",
                        help="fail as unverified on a non-native host")
    args = parser.parse_args(argv)
    try:
        evidence = verify(args.archive, args.platform,
                          args.expected_version,
                          native=args.require_native)
    except CleanInstallError as error:
        print(f"clean install verification failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps(evidence, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
