#!/usr/bin/env python3
"""Repeatable local performance measurements for the roci executable.

Each subcommand builds nothing: it measures an existing binary with fresh
processes, validates every sample's output before accepting its timing, and
prints one JSON document with raw samples, summary statistics and the
context needed to reproduce the result (revision, profile, host, cache
state). A sample that fails validation aborts the run; invalid output can
never appear as a fast successful sample.

See docs/performance.md for the procedure and recorded baselines.
"""

import argparse
import base64
import hashlib
import http.server
import threading
import json
import os
import platform
import statistics
import subprocess
import sys
import tarfile
import tempfile
import time
from pathlib import Path

SCHEMA = 1


class BenchmarkError(Exception):
    """A sample or fixture failed validation; no timing is reported."""


def summarize(samples_ms):
    """Median/spread summary for a non-empty list of millisecond samples."""
    if not samples_ms:
        raise BenchmarkError("no samples to summarize")
    ordered = sorted(samples_ms)
    n = len(ordered)

    def percentile(p):
        # Nearest-rank percentile, deterministic for small samples.
        rank = max(1, -(-p * n // 100))
        return ordered[min(rank, n) - 1]

    return {
        "count": n,
        "min_ms": ordered[0],
        "median_ms": statistics.median(ordered),
        "p95_ms": percentile(95),
        "max_ms": ordered[-1],
        "spread_ms": ordered[-1] - ordered[0],
        "stdev_ms": statistics.pstdev(ordered) if n > 1 else 0.0,
    }


def host_context():
    return {
        "system": platform.system(),
        "release": platform.release(),
        "machine": platform.machine(),
        "python": platform.python_version(),
        "cpu_count": os.cpu_count(),
    }


def binary_context(binary, profile, revision):
    path = Path(binary)
    if not path.is_file():
        raise BenchmarkError(f"executable not found: {binary}")
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    return {
        "path": str(path),
        "bytes": path.stat().st_size,
        "sha256": digest,
        "profile": profile,
        "revision": revision,
    }


def isolated_env(home):
    """Environment with an isolated home and no inherited OCI settings."""
    env = {
        "HOME": str(home),
        "USERPROFILE": str(home),
        "PATH": os.environ.get("PATH", ""),
        "TMPDIR": str(home),
    }
    if "SystemRoot" in os.environ:  # Windows child processes need it.
        env["SystemRoot"] = os.environ["SystemRoot"]
    return env


def run_sample(argv, env, timeout_s):
    """Run one fresh process; return (elapsed_ms, CompletedProcess).

    Raises BenchmarkError on timeout or spawn failure so a hung or missing
    executable is never recorded as a sample.
    """
    start = time.perf_counter()
    try:
        proc = subprocess.run(
            argv,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=timeout_s,
        )
    except subprocess.TimeoutExpired:
        raise BenchmarkError(
            f"sample timed out after {timeout_s}s: {' '.join(map(str, argv))}"
        )
    except OSError as exc:
        raise BenchmarkError(f"cannot execute {argv[0]}: {exc}")
    elapsed_ms = (time.perf_counter() - start) * 1000.0
    return elapsed_ms, proc


def measure(argv, env, *, warmups, samples, timeout_s, validate):
    """Warm up, then collect validated samples. Returns raw sample list."""
    if samples < 1:
        raise BenchmarkError("samples must be at least 1")
    if warmups < 0:
        raise BenchmarkError("warmups must not be negative")
    for _ in range(warmups):
        _, proc = run_sample(argv, env, timeout_s)
        validate(proc)
    raw = []
    for _ in range(samples):
        elapsed_ms, proc = run_sample(argv, env, timeout_s)
        validate(proc)
        raw.append(elapsed_ms)
    return raw


def expected_version(binary):
    """Version string from the workspace Cargo.toml next to the checkout."""
    for parent in [Path.cwd(), *Path(binary).resolve().parents]:
        manifest = parent / "Cargo.toml"
        if manifest.is_file():
            for line in manifest.read_text().splitlines():
                if line.startswith("version = "):
                    return line.split('"')[1]
    raise BenchmarkError("cannot determine expected version from Cargo.toml")


def cmd_startup(args):
    version = args.expected_version or expected_version(args.binary)
    expected_stdout = (version + "\n").encode()

    def validate(proc):
        if proc.returncode != 0:
            raise BenchmarkError(
                f"--version exited {proc.returncode}: {proc.stderr!r}"
            )
        if proc.stdout != expected_stdout:
            raise BenchmarkError(
                f"--version stdout {proc.stdout!r} != {expected_stdout!r}"
            )
        if proc.stderr:
            raise BenchmarkError(f"--version wrote to stderr: {proc.stderr!r}")

    with tempfile.TemporaryDirectory(prefix="roci-bench-home-") as home:
        env = isolated_env(home)
        raw = measure(
            [args.binary, "--version"],
            env,
            warmups=args.warmups,
            samples=args.samples,
            timeout_s=args.timeout,
            validate=validate,
        )
    return {
        "schema": SCHEMA,
        "benchmark": "startup",
        "workload": "--version, process exit",
        "binary": binary_context(args.binary, args.profile, args.revision),
        "host": host_context(),
        "cache_state": (
            "warm: executable and libraries already in the OS page cache "
            "from the build and warm-up runs; no cold-cache claim"
        ),
        "warmups": args.warmups,
        "timeout_s": args.timeout,
        "expected_version": version,
        "samples_ms": raw,
        "summary": summarize(raw),
    }


# Help workloads: (label, argv, expected exit, stream, required fragments).
# The service level renders to stderr with exit 2, matching the reference;
# the others render to stdout with exit 0. Fragments pin the intended page
# (usage heading plus a representative flag/command) so a wrong page is
# rejected even when it exits quickly.
HELP_CASES = [
    (
        "root",
        ["--help"],
        0,
        "stdout",
        ["Usage: oci [OPTIONS] [COMMAND] [ARGS]...", "oci iam user list"],
    ),
    (
        "service iam",
        ["iam", "--help"],
        2,
        "stderr",
        ["Usage: oci iam [OPTIONS] COMMAND [ARGS]...", "availability-domain"],
    ),
    (
        "generated iam availability-domain list",
        ["iam", "availability-domain", "list", "--help"],
        0,
        "stdout",
        [
            "Usage: oci iam availability-domain list [OPTIONS]",
            "--compartment-id",
            "--all",
        ],
    ),
    (
        "custom compute volume-attachment list",
        ["compute", "volume-attachment", "list", "--help"],
        0,
        "stdout",
        [
            "Usage: oci compute volume-attachment list [OPTIONS]",
            "--instance-id",
        ],
    ),
]


def snapshot_tree(root):
    """Relative paths under root, for side-effect detection."""
    return sorted(
        str(path.relative_to(root)) for path in Path(root).rglob("*")
    )


def cmd_help(args):
    cases = HELP_CASES
    if args.case:
        cases = [case for case in HELP_CASES if case[0] == args.case]
        if not cases:
            raise BenchmarkError(f"unknown help case: {args.case}")
    results = []
    with tempfile.TemporaryDirectory(prefix="roci-bench-home-") as home:
        env = isolated_env(home)
        for label, argv, exit_code, stream, fragments in cases:
            byte_counts = []

            def validate(proc, label=label, exit_code=exit_code,
                         stream=stream, fragments=fragments):
                if proc.returncode != exit_code:
                    raise BenchmarkError(
                        f"{label}: exit {proc.returncode} != {exit_code}"
                    )
                rendered = proc.stdout if stream == "stdout" else proc.stderr
                other = proc.stderr if stream == "stdout" else proc.stdout
                if other:
                    raise BenchmarkError(
                        f"{label}: unexpected output on the other stream"
                    )
                text = rendered.decode("utf-8", errors="replace")
                for fragment in fragments:
                    if fragment not in text:
                        raise BenchmarkError(
                            f"{label}: help page missing {fragment!r}"
                        )
                byte_counts.append(len(rendered))

            before = snapshot_tree(home)
            raw = measure(
                [args.binary, *argv],
                env,
                warmups=args.warmups,
                samples=args.samples,
                timeout_s=args.timeout,
                validate=validate,
            )
            after = snapshot_tree(home)
            if after != before:
                raise BenchmarkError(
                    f"{label}: help created files in isolated home: "
                    f"{sorted(set(after) - set(before))}"
                )
            if len(set(byte_counts)) != 1:
                raise BenchmarkError(
                    f"{label}: help byte count varied: {sorted(set(byte_counts))}"
                )
            results.append({
                "case": label,
                "argv": argv,
                "exit_code": exit_code,
                "stream": stream,
                "output_bytes": byte_counts[0],
                "samples_ms": raw,
                "summary": summarize(raw),
            })
    return {
        "schema": SCHEMA,
        "benchmark": "command-resolution",
        "workload": "help rendering (resolution plus rendering, not isolated parser CPU)",
        "binary": binary_context(args.binary, args.profile, args.revision),
        "host": host_context(),
        "cache_state": "warm OS page cache after build and warm-ups",
        "warmups": args.warmups,
        "timeout_s": args.timeout,
        "cases": results,
    }


REGIONS = [{"key": f"R{i}", "name": f"region-{i}-1"} for i in range(45)]
USERS = [
    {"id": f"ocid1.user.oc1..{i}", "name": f"user-{i}"} for i in range(60)
]
PAGE_SIZE = 20
COMPARTMENT = "ocid1.compartment.oc1..benchmark"


def signed_scenarios():
    """Deterministic loopback scenarios: argv builder, pages, expectations.

    Each page is (expected request target, response rows, next-page token).
    """
    region_page = [("/20160918/regions", REGIONS, None)]
    user_pages = []
    for start in range(0, len(USERS), PAGE_SIZE):
        token = f"tok{start // PAGE_SIZE + 2}" if start + PAGE_SIZE < len(USERS) else None
        target = f"/20160918/users?compartmentId={COMPARTMENT}"
        if start:
            target += f"&page=tok{start // PAGE_SIZE + 1}"
        user_pages.append((target, USERS[start:start + PAGE_SIZE], token))
    return [
        {
            "case": "signed one-page iam region list (json)",
            "argv": ["iam", "region", "list"],
            "pages": region_page,
            "rendering": "json",
            "expected_names": [row["name"] for row in REGIONS],
        },
        {
            "case": "signed paginated iam user list --all (json)",
            "argv": [
                "iam", "user", "list",
                "--compartment-id", COMPARTMENT, "--all",
            ],
            "pages": user_pages,
            "rendering": "json",
            "expected_names": [row["name"] for row in USERS],
        },
        {
            "case": "signed one-page iam region list (table)",
            "argv": ["iam", "region", "list", "--output", "table"],
            "pages": region_page,
            "rendering": "table",
            "expected_names": [row["name"] for row in REGIONS],
        },
    ]


class FixtureServer:
    """Loopback server serving one scenario's pages in exact order."""

    def __init__(self, fault=None):
        self.fault = fault
        self.requests = []  # (target, headers dict)
        self.pages = []
        outer = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                outer.requests.append((self.path, dict(self.headers)))
                index = len(outer.requests) - 1
                if index < len(outer.pages):
                    _, rows, token = outer.pages[index]
                else:
                    rows, token = [], None
                if outer.fault == "wrong-body":
                    rows = [{"key": "RX", "name": "region-x-1"}]
                if outer.fault == "missing-page":
                    token = None
                body = json.dumps(rows).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                if token:
                    self.send_header("opc-next-page", token)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    @property
    def endpoint(self):
        return f"http://127.0.0.1:{self.server.server_address[1]}"

    @property
    def host(self):
        return f"127.0.0.1:{self.server.server_address[1]}"

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()


def prepare_signed_home(home):
    """Create temp credentials outside timed sections; return public key."""
    oci_dir = Path(home) / ".oci"
    oci_dir.mkdir(parents=True)
    key = oci_dir / "key.pem"
    subprocess.run(
        ["openssl", "genrsa", "-out", str(key), "2048"],
        check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    public = oci_dir / "key.pub.pem"
    subprocess.run(
        ["openssl", "rsa", "-in", str(key), "-pubout", "-out", str(public)],
        check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    (oci_dir / "config").write_text(
        "[DEFAULT]\n"
        "tenancy=test-tenancy\nuser=test-user\n"
        "fingerprint=test-fingerprint\nregion=us-ashburn-1\n"
        "key_file=~/.oci/key.pem\n"
    )
    for path in (key, oci_dir / "config"):
        path.chmod(0o600)
    return public


def verify_signature(public_key, host, target, headers, fault=None):
    """Verify the OCI rsa-sha256 signature over date/target/host."""
    lowered = {name.lower(): value for name, value in headers.items()}
    auth = lowered.get("authorization", "")
    if not auth.startswith("Signature "):
        raise BenchmarkError(f"missing Signature authorization for {target}")
    fields = {}
    for pair in auth[len("Signature "):].split(","):
        name, _, value = pair.strip().partition("=")
        fields[name] = value.strip('"')
    expected = {
        "version": "1",
        "algorithm": "rsa-sha256",
        "headers": "date (request-target) host",
        "keyId": "test-tenancy/test-user/test-fingerprint",
    }
    for name, value in expected.items():
        if fields.get(name) != value:
            raise BenchmarkError(f"authorization {name}={fields.get(name)!r} != {value!r}")
    if lowered.get("host") != host:
        raise BenchmarkError(f"host header {lowered.get('host')!r} != {host!r}")
    date = lowered.get("date")
    if not date:
        raise BenchmarkError("missing date header")
    message = f"date: {date}\n(request-target): get {target}\nhost: {host}"
    if fault == "bad-signature":
        message += "\n(injected wrong expectation)"
    try:
        signature = base64.b64decode(fields["signature"], validate=True)
    except (KeyError, ValueError) as exc:
        raise BenchmarkError(f"invalid signature encoding: {exc}")
    with tempfile.TemporaryDirectory(prefix="roci-bench-sig-") as tmp:
        sig_path = Path(tmp) / "signature.bin"
        msg_path = Path(tmp) / "message.txt"
        sig_path.write_bytes(signature)
        msg_path.write_text(message)
        proc = subprocess.run(
            [
                "openssl", "dgst", "-sha256", "-verify", str(public_key),
                "-signature", str(sig_path), str(msg_path),
            ],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
    if proc.returncode != 0:
        raise BenchmarkError(f"signature verification failed for {target}")


def validate_signed_sample(scenario, server, public_key, proc, fault=None):
    label = scenario["case"]
    if proc.returncode != 0:
        raise BenchmarkError(f"{label}: exit {proc.returncode}: {proc.stderr!r}")
    if proc.stderr:
        raise BenchmarkError(f"{label}: stderr not empty: {proc.stderr!r}")
    expected_targets = [page[0] for page in scenario["pages"]]
    actual_targets = [target for target, _ in server.requests]
    if actual_targets != expected_targets:
        raise BenchmarkError(
            f"{label}: request targets {actual_targets} != {expected_targets}"
        )
    for target, headers in server.requests:
        verify_signature(public_key, server.host, target, headers, fault)
    stdout = proc.stdout.decode("utf-8", errors="replace")
    if scenario["rendering"] == "json":
        try:
            data = json.loads(stdout)["data"]
        except (ValueError, KeyError, TypeError) as exc:
            raise BenchmarkError(f"{label}: invalid JSON output: {exc}")
        names = [row.get("name") for row in data]
        if names != scenario["expected_names"]:
            raise BenchmarkError(
                f"{label}: rendered rows {names[:3]}... != expected "
                f"{scenario['expected_names'][:3]}... ({len(names)} rows)"
            )
    else:
        for name in scenario["expected_names"]:
            if name not in stdout:
                raise BenchmarkError(f"{label}: table output missing {name}")


def cmd_signed(args):
    results = []
    with tempfile.TemporaryDirectory(prefix="roci-bench-home-") as home:
        public_key = prepare_signed_home(home)
        env = isolated_env(home)
        with FixtureServer(fault=args.inject_fault) as server:
            for scenario in signed_scenarios():
                server.pages = scenario["pages"]

                def run_once():
                    server.requests = []
                    argv = [
                        args.binary, *scenario["argv"],
                        "--endpoint", server.endpoint,
                    ]
                    elapsed_ms, proc = run_sample(argv, env, args.timeout)
                    validate_signed_sample(
                        scenario, server, public_key, proc,
                        fault=args.inject_fault,
                    )
                    return elapsed_ms

                for _ in range(args.warmups):
                    run_once()
                raw = [run_once() for _ in range(args.samples)]
                response_bytes = sum(
                    len(json.dumps(page[1]).encode())
                    for page in scenario["pages"]
                )
                results.append({
                    "case": scenario["case"],
                    "argv": scenario["argv"],
                    "rendering": scenario["rendering"],
                    "request_count": len(scenario["pages"]),
                    "response_bytes": response_bytes,
                    "samples_ms": raw,
                    "summary": summarize(raw),
                })
    return {
        "schema": SCHEMA,
        "benchmark": "signed-request",
        "workload": "signed loopback request, pagination and rendering "
                    "(no Internet latency; not real OCI performance)",
        "binary": binary_context(args.binary, args.profile, args.revision),
        "host": host_context(),
        "cache_state": "warm OS page cache after build and warm-ups; "
                       "keys and server prepared outside timed sections",
        "warmups": args.warmups,
        "timeout_s": args.timeout,
        "cases": results,
    }


def maxrss_unit():
    """(raw unit name, bytes per unit) for ru_maxrss, or None if unsupported."""
    system = platform.system()
    if system == "Linux":
        return ("KiB", 1024)
    if system == "Darwin":
        return ("bytes", 1)
    return None


_peak_helper = None


def peak_helper():
    """Compile scripts/peak-rss.c once per process; return its path."""
    global _peak_helper
    if _peak_helper is not None:
        return _peak_helper
    source = Path(__file__).with_name("peak-rss.c")
    if not source.is_file():
        raise BenchmarkError(f"peak RSS helper source missing: {source}")
    tmp = tempfile.mkdtemp(prefix="roci-peak-rss-")
    helper = Path(tmp) / "peak-rss"
    for compiler in ("cc", "gcc", "clang"):
        proc = subprocess.run(
            [compiler, "-O2", "-o", str(helper), str(source)],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        if proc.returncode == 0 and helper.is_file():
            _peak_helper = str(helper)
            return _peak_helper
    raise BenchmarkError(
        "peak RSS collection unsupported: no C compiler (cc/gcc/clang) "
        "to build scripts/peak-rss.c"
    )


def run_child_peak(argv, env, timeout_s):
    """Fresh child measured by the native helper; per-child peak RSS."""
    unit = maxrss_unit()
    if unit is None:
        raise BenchmarkError(
            f"peak RSS collection unsupported on {platform.system()}"
        )
    unit_name, bytes_per_unit = unit
    helper = peak_helper()
    with tempfile.TemporaryDirectory(prefix="roci-peak-out-") as tmp:
        peak_file = Path(tmp) / "peak.txt"
        try:
            proc = subprocess.run(
                [helper, str(peak_file), *argv],
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                timeout=timeout_s,
            )
        except subprocess.TimeoutExpired:
            raise BenchmarkError(f"sample timed out after {timeout_s}s: {argv}")
        except OSError as exc:
            raise BenchmarkError(f"cannot execute {argv[0]}: {exc}")
        try:
            raw = int(peak_file.read_text().strip())
        except (OSError, ValueError):
            raw = 0
    if not raw or raw <= 0:
        raise BenchmarkError(
            f"missing peak RSS measurement for {argv} (ru_maxrss={raw})"
        )
    return {
        "exit_code": proc.returncode,
        "stdout": proc.stdout,
        "stderr": proc.stderr,
        "peak_raw": raw,
        "peak_unit": unit_name,
        "peak_bytes": raw * bytes_per_unit,
    }


def memory_scenarios():
    large_regions = [
        {"key": f"R{i}", "name": f"region-{i}-1"} for i in range(5000)
    ]
    return [
        {
            "case": "startup --version",
            "argv": ["--version"],
            "pages": None,
            "expected_names": None,
        },
        {
            "case": "representative list iam region list (45 rows)",
            "argv": ["iam", "region", "list"],
            "pages": [("/20160918/regions", REGIONS, None)],
            "expected_names": [row["name"] for row in REGIONS],
        },
        {
            "case": "larger response iam region list (5000 rows)",
            "argv": ["iam", "region", "list"],
            "pages": [("/20160918/regions", large_regions, None)],
            "expected_names": [row["name"] for row in large_regions],
        },
    ]


def cmd_memory(args):
    if maxrss_unit() is None:
        raise BenchmarkError(
            f"peak RSS collection unsupported on {platform.system()}; "
            "no measurement recorded"
        )
    scenarios = memory_scenarios()
    if args.reverse:
        scenarios = list(reversed(scenarios))
    results = []
    with tempfile.TemporaryDirectory(prefix="roci-bench-home-") as home:
        prepare_signed_home(home)
        env = isolated_env(home)
        with FixtureServer() as server:
            for scenario in scenarios:
                server.pages = scenario["pages"] or []
                peaks = []
                for _ in range(args.samples):
                    server.requests = []
                    argv = [args.binary, *scenario["argv"]]
                    if scenario["pages"] is not None:
                        argv += ["--endpoint", server.endpoint]
                    result = run_child_peak(argv, env, args.timeout)
                    if result["exit_code"] != 0 or result["stderr"]:
                        raise BenchmarkError(
                            f"{scenario['case']}: exit {result['exit_code']} "
                            f"stderr {result['stderr']!r}; failed processes "
                            "are not stored as measurements"
                        )
                    if scenario["expected_names"] is not None:
                        names = [
                            row.get("name")
                            for row in json.loads(result["stdout"])["data"]
                        ]
                        if names != scenario["expected_names"]:
                            raise BenchmarkError(
                                f"{scenario['case']}: wrong rendered rows"
                            )
                        targets = [t for t, _ in server.requests]
                        if targets != [p[0] for p in scenario["pages"]]:
                            raise BenchmarkError(
                                f"{scenario['case']}: request targets {targets}"
                            )
                    peaks.append(result["peak_bytes"])
                results.append({
                    "case": scenario["case"],
                    "argv": scenario["argv"],
                    "samples_peak_bytes": peaks,
                    "median_peak_bytes": statistics.median(peaks),
                    "min_peak_bytes": min(peaks),
                    "max_peak_bytes": max(peaks),
                })
    unit_name, bytes_per_unit = maxrss_unit()
    return {
        "schema": SCHEMA,
        "benchmark": "peak-memory",
        "workload": "peak resident set size per fresh CLI child (wait4 rusage)",
        "binary": binary_context(args.binary, args.profile, args.revision),
        "host": host_context(),
        "method": {
            "collection": "scripts/peak-rss.c helper, wait4 ru_maxrss per child",
            "raw_unit": unit_name,
            "bytes_per_unit": bytes_per_unit,
            "platform": platform.system(),
        },
        "order": "reverse" if args.reverse else "forward",
        "timeout_s": args.timeout,
        "cases": results,
    }


# Release matrix from .github/workflows/release.yml:
# platform -> (target triple, executable member name in the archive)
RELEASE_TARGETS = {
    "linux-x64": ("x86_64-unknown-linux-gnu", "roci"),
    "linux-arm64": ("aarch64-unknown-linux-gnu", "roci"),
    "linux-x64-musl": ("x86_64-unknown-linux-musl", "roci"),
    "linux-arm64-musl": ("aarch64-unknown-linux-musl", "roci"),
    "darwin-x64": ("x86_64-apple-darwin", "roci"),
    "darwin-arm64": ("aarch64-apple-darwin", "roci"),
    "windows-x64": ("x86_64-pc-windows-msvc", "roci.exe"),
}


def measure_archive(archive_path, platform, executable_name):
    """Executable and archive sizes for one staged release archive.

    Reads the archive in place; nothing is rebuilt or altered. Missing or
    ambiguous executables and incomplete archives are rejected.
    """
    archive_path = Path(archive_path)
    archive_bytes = archive_path.stat().st_size
    if archive_bytes == 0:
        raise BenchmarkError(f"{platform}: empty archive {archive_path}")
    try:
        with tarfile.open(archive_path, "r:gz") as tar:
            members = tar.getmembers()
            executables = [
                member for member in members
                if Path(member.name).name in ("roci", "roci.exe")
            ]
            if len(executables) != 1:
                raise BenchmarkError(
                    f"{platform}: expected exactly one executable in "
                    f"{archive_path.name}, found "
                    f"{[m.name for m in executables]}"
                )
            member = executables[0]
            if member.name != executable_name:
                raise BenchmarkError(
                    f"{platform}: executable member {member.name!r} != "
                    f"expected {executable_name!r}"
                )
            if not member.isfile() or member.size <= 0:
                raise BenchmarkError(
                    f"{platform}: executable member is not a non-empty file"
                )
            extracted = tar.extractfile(member)
            if extracted is None:
                raise BenchmarkError(f"{platform}: cannot read executable member")
            content = extracted.read()
    except (tarfile.TarError, EOFError, OSError) as exc:
        raise BenchmarkError(f"{platform}: incomplete archive: {exc}")
    if len(content) != member.size:
        raise BenchmarkError(
            f"{platform}: extracted {len(content)} bytes != member size "
            f"{member.size} (incomplete archive)"
        )
    return {
        "platform": platform,
        "target": RELEASE_TARGETS[platform][0],
        "status": "present",
        "archive": archive_path.name,
        "archive_bytes": archive_bytes,
        "archive_sha256": hashlib.sha256(archive_path.read_bytes()).hexdigest(),
        "executable": member.name,
        "executable_bytes": len(content),
        "executable_sha256": hashlib.sha256(content).hexdigest(),
    }


def cmd_binary_size(args):
    archive_dir = Path(args.archive_dir)
    if not archive_dir.is_dir():
        raise BenchmarkError(f"archive directory not found: {archive_dir}")
    rows = []
    for platform, (triple, executable_name) in RELEASE_TARGETS.items():
        archive = archive_dir / f"roci-{platform}.tar.gz"
        if not archive.is_file():
            # Absent artifacts are reported explicitly, never as zero.
            rows.append({
                "platform": platform,
                "target": triple,
                "status": "absent",
                "archive": archive.name,
            })
            continue
        rows.append(measure_archive(archive, platform, executable_name))
    return {
        "schema": SCHEMA,
        "benchmark": "binary-size",
        "workload": "shipped executable size vs compressed archive size "
                    "per release target (measured, not rebuilt)",
        "version": args.version,
        "revision": args.revision,
        "profile": "release",
        "stripping": "strip = true ([profile.release] in Cargo.toml)",
        "archive_dir": str(archive_dir),
        "targets": rows,
    }


def add_common(parser):
    parser.add_argument("--binary", required=True, help="path to the roci executable")
    parser.add_argument("--profile", default="release", help="build profile label")
    parser.add_argument("--revision", default="unknown", help="source revision label")
    parser.add_argument("--samples", type=int, default=50)
    parser.add_argument("--warmups", type=int, default=5)
    parser.add_argument("--timeout", type=float, default=10.0, help="per-sample timeout, seconds")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    startup = sub.add_parser("startup", help="fresh-process --version latency")
    add_common(startup)
    startup.add_argument("--expected-version", default=None)
    startup.set_defaults(func=cmd_startup)

    help_parser = sub.add_parser(
        "help", help="command resolution plus help rendering latency"
    )
    add_common(help_parser)
    help_parser.add_argument(
        "--case", default=None, help="run only the named help case"
    )
    help_parser.set_defaults(func=cmd_help)

    signed = sub.add_parser(
        "signed", help="signed loopback request/pagination/rendering latency"
    )
    add_common(signed)
    signed.add_argument(
        "--inject-fault",
        choices=["bad-signature", "missing-page", "wrong-body"],
        default=None,
        help="rehearsal only: corrupt one expectation; the run must fail",
    )
    signed.set_defaults(func=cmd_signed)

    memory = sub.add_parser(
        "memory", help="peak resident memory per fresh CLI child"
    )
    add_common(memory)
    memory.add_argument(
        "--reverse", action="store_true",
        help="run scenarios in reverse order (cumulative-accounting check)",
    )
    memory.set_defaults(func=cmd_memory)

    binary_size = sub.add_parser(
        "binary-size", help="executable vs archive size per release target"
    )
    binary_size.add_argument(
        "--archive-dir", required=True,
        help="directory holding staged roci-<platform>.tar.gz archives",
    )
    binary_size.add_argument("--version", required=True, help="release version")
    binary_size.add_argument("--revision", default="unknown")
    binary_size.set_defaults(func=cmd_binary_size)

    args = parser.parse_args(argv)
    try:
        result = args.func(args)
    except BenchmarkError as exc:
        print(f"benchmark failed: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
