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
import hashlib
import json
import os
import platform
import statistics
import subprocess
import sys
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
