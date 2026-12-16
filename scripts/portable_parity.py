#!/usr/bin/env python3
"""Run the portable parity subset (tests/portable-parity.json).

The same representative cases run against the packaged binary on
Linux, macOS, and Windows (Release workflow build matrix), with
disposable credentials and a loopback-only fixture endpoint. This
subset complements the complete Linux manifest replay; it is not
full parity, and documented platform differences are excluded with
reasons in the manifest instead of being normalized away.

Usage:
    python3 scripts/portable_parity.py --archive ARCHIVE \
        --platform PLATFORM --expected-version VERSION [--only ID ...]
    python3 scripts/portable_parity.py --binary PATH \
        --expected-version VERSION [--only ID ...]

Selected and executed case IDs are compared; an empty selection, an
unknown ID, or an unexpected omission fails the run.
"""

import argparse
import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import verify_clean_install as clean

MANIFEST = Path(__file__).resolve().parents[1] / "tests" / "portable-parity.json"


class PortableParityError(Exception):
    pass


def load_manifest(path=MANIFEST):
    try:
        manifest = json.loads(Path(path).read_text())
    except (OSError, ValueError) as error:
        raise PortableParityError(f"cannot read manifest: {error}") from error
    if manifest.get("schema_version") != 1:
        raise PortableParityError("unsupported portable parity schema")
    cases = manifest.get("cases") or []
    if not cases:
        raise PortableParityError("portable parity selection is empty")
    ids = [case.get("id") for case in cases]
    if len(set(ids)) != len(ids) or not all(ids):
        raise PortableParityError("portable parity case IDs must be unique")
    if not any(case.get("expect", {}).get("exit") == 0 for case in cases):
        raise PortableParityError("subset needs a successful case")
    if not any(case.get("expect", {}).get("exit_nonzero") for case in cases):
        raise PortableParityError("subset needs a failing case")
    for exclusion in manifest.get("exclusions") or []:
        if not exclusion.get("reason") or not exclusion.get("scope"):
            raise PortableParityError(
                f"exclusion {exclusion.get('area')!r} needs reason and scope")
    return manifest


def select_cases(manifest, only=None):
    cases = manifest["cases"]
    if not only:
        return cases
    by_id = {case["id"]: case for case in cases}
    unknown = [case_id for case_id in only if case_id not in by_id]
    if unknown:
        raise PortableParityError(f"unknown portable case IDs: {unknown}")
    selected = [by_id[case_id] for case_id in only]
    if not selected:
        raise PortableParityError("portable parity selection is empty")
    return selected


class FixtureHandler(http.server.BaseHTTPRequestHandler):
    response = (200, b"[]")
    requests = []

    def do_GET(self):
        type(self).requests.append(
            (self.command, self.path, dict(self.headers)))
        status, body = type(self).response
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def write_profile(home):
    oci_dir = home / ".oci"
    oci_dir.mkdir(parents=True, exist_ok=True)
    key = clean.generate_disposable_key(oci_dir)
    config = oci_dir / "config"
    config.write_text(
        "[DEFAULT]\ntenancy=test-tenancy\nuser=test-user\n"
        "fingerprint=test-fingerprint\nregion=us-ashburn-1\n"
        f"key_file={key}\n")
    if os.name != "nt":
        key.chmod(0o600)
        config.chmod(0o600)


def run_case(binary, case, expected_version, root):
    home = root / f"home-{case['id']}"
    home.mkdir()
    if case.get("profile"):
        write_profile(home)
    env = clean.restricted_env(home)
    server = None
    endpoint = "http://127.0.0.1:9"
    if "server" in case:
        FixtureHandler.response = (
            case["server"].get("status", 200),
            json.dumps(case["server"].get("body", [])).encode())
        FixtureHandler.requests = []
        server = http.server.HTTPServer(("127.0.0.1", 0), FixtureHandler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        endpoint = f"http://127.0.0.1:{server.server_address[1]}"
    argv = [arg.replace("{endpoint}", endpoint) for arg in case["argv"]]
    try:
        result = subprocess.run(
            [str(binary), *argv], env=env, cwd=root, input=b"",
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60)
    finally:
        if server is not None:
            server.shutdown()
            server.server_close()
    expect = case.get("expect", {})
    stdout = result.stdout.decode(errors="replace")
    diagnostic = stdout + result.stderr.decode(errors="replace")
    failures = []
    if "exit" in expect and result.returncode != expect["exit"]:
        failures.append(f"exit {result.returncode} != {expect['exit']}")
    if expect.get("exit_nonzero") and result.returncode == 0:
        failures.append("expected nonzero exit")
    if expect.get("stdout_equals_version") \
            and stdout.strip().strip("\r") != expected_version:
        failures.append(f"stdout {stdout.strip()!r} != version")
    for needle in expect.get("stdout_contains", []):
        if needle not in stdout:
            failures.append(f"stdout missing {needle!r}")
    if expect.get("diagnostic_contains") \
            and expect["diagnostic_contains"] not in diagnostic:
        failures.append(
            f"diagnostic missing {expect['diagnostic_contains']!r}")
    if "request" in expect:
        wanted = expect["request"]
        if len(FixtureHandler.requests) != 1:
            failures.append(
                f"expected 1 request, got {len(FixtureHandler.requests)}")
        else:
            method, path, headers = FixtureHandler.requests[0]
            if method != wanted["method"] \
                    or not path.startswith(wanted["path_prefix"]):
                failures.append(f"unexpected request {method} {path}")
            authorization = next(
                (value for name, value in headers.items()
                 if name.lower() == "authorization"), "")
            if wanted.get("signed") and "signature=" not in authorization:
                failures.append("request was not signed")
    return failures


def run_subset(binary, expected_version, only=None, manifest=None):
    manifest = manifest or load_manifest()
    selected = select_cases(manifest, only)
    executed = []
    failures = {}
    with tempfile.TemporaryDirectory(prefix="roci portable parity ") as tmp:
        root = Path(tmp)
        for case in selected:
            case_failures = run_case(
                binary, case, expected_version, root)
            executed.append(case["id"])
            if case_failures:
                failures[case["id"]] = case_failures
    selected_ids = [case["id"] for case in selected]
    if executed != selected_ids:
        raise PortableParityError(
            f"executed {executed} != selected {selected_ids}")
    return {"selected": selected_ids, "executed": executed,
            "failures": failures,
            "exclusions": len(manifest.get("exclusions") or [])}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive")
    parser.add_argument("--platform", choices=sorted(clean.PLATFORMS))
    parser.add_argument("--binary")
    parser.add_argument("--expected-version", required=True)
    parser.add_argument("--only", nargs="*", default=None)
    args = parser.parse_args(argv)
    try:
        if bool(args.archive) == bool(args.binary):
            raise PortableParityError("pass exactly one of --archive/--binary")
        if args.archive:
            if not args.platform:
                raise PortableParityError("--archive requires --platform")
            clean.require_native(args.platform)
            with tempfile.TemporaryDirectory(
                    prefix="roci portable install ") as tmp:
                install = Path(tmp) / "installed product"
                install.mkdir()
                binary = clean.extract_archive(
                    args.archive, args.platform, install)
                report = run_subset(
                    binary, args.expected_version, only=args.only)
        else:
            report = run_subset(
                Path(args.binary), args.expected_version, only=args.only)
    except PortableParityError as error:
        print(f"portable parity failed: {error}", file=sys.stderr)
        return 1
    except clean.CleanInstallError as error:
        print(f"portable parity failed: {error}", file=sys.stderr)
        return 1
    print(json.dumps(report, indent=2, sort_keys=True))
    return 1 if report["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
