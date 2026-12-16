#!/usr/bin/env python3
"""Measure edit-to-executable build times for the command-crate migration.

Ticket 01 baseline / ticket 11 comparison use this exact procedure:

  python3 scripts/benchmark-builds.py [--reps 3] [--profiles dev,release]

For each profile, in a disposable CARGO_TARGET_DIR under
target/benchmark/<profile> (the developer's target/ is preserved):

  clean   delete the target dir, build
  warm    build again unchanged
  edits   append a comment line to one file, build, revert, rebuild
          (the revert build restores the tree and is not timed)

Edit targets: an Object Storage handler, an unrelated Compute handler,
and shared request-execution code. Builds are `cargo build --locked
--offline` with sccache disabled (RUSTC_WRAPPER="") so cache hits cannot
mask recompilation; release keeps the workspace ThinLTO profile.
Rebuilt targets come from Cargo's JSON artifact messages
(fresh == false). The final binary artifact includes linking (and
ThinLTO in release); Cargo does not split link time out separately.

Output is one JSON object per build plus a median/spread summary.
The working tree must be clean before and after; edits are reverted
even on failure.
"""

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EDITS = {
    "object-storage": "crates/object-storage/src/copy.rs",
    "compute": "crates/compute/src/volume_attachment_list.rs",
    "database": "crates/database/src/listing.rs",
    "setup": "crates/setup/src/bootstrap.rs",
    "session": "crates/session/src/login.rs",
    "shared": "crates/cli-engine/src/client/attempt.rs",
}
MARKER = "\n// benchmark edit (reverted by scripts/benchmark-builds.py)\n"


def build(profile: str, target_dir: Path) -> dict:
    env = dict(os.environ)
    env.update(
        CARGO_NET_OFFLINE="true",
        CARGO_TARGET_DIR=str(target_dir),
        RUSTC_WRAPPER="",
    )
    cmd = ["cargo", "build", "--locked", "--offline", "--message-format=json"]
    if profile == "release":
        cmd.append("--release")
    elif profile != "dev":
        cmd += ["--profile", profile]
    start = time.monotonic()
    proc = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True)
    elapsed = time.monotonic() - start
    if proc.returncode != 0:
        sys.stderr.write(proc.stdout[-4000:] + proc.stderr[-4000:])
        raise SystemExit(f"build failed: {' '.join(cmd)}")
    rebuilt = []
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") == "compiler-artifact" and not msg.get("fresh", True):
            target = msg["target"]
            rebuilt.append(f"{target['name']}({','.join(target['kind'])})")
    return {"seconds": round(elapsed, 3), "rebuilt": sorted(rebuilt)}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--profiles", default="dev,release")
    parser.add_argument("--skip-clean", action="store_true", help="reuse existing target/benchmark/<profile>")
    args = parser.parse_args()

    status = subprocess.run(
        ["git", "status", "--porcelain"], cwd=ROOT, capture_output=True, text=True
    ).stdout
    # The ticket claim / this script may be uncommitted; refuse only
    # edits to the benchmark targets themselves.
    dirty = [line for line in status.splitlines() if line[3:] in EDITS.values()]
    if dirty:
        raise SystemExit(f"benchmark edit targets are dirty: {dirty}")

    results = []
    for profile in args.profiles.split(","):
        target_dir = ROOT / "target" / "benchmark" / profile

        def record(scenario: str, rep: int) -> None:
            result = build(profile, target_dir)
            row = {"profile": profile, "scenario": scenario, "rep": rep, **result}
            results.append(row)
            print(json.dumps(row), flush=True)

        if not args.skip_clean:
            for rep in range(1, args.reps + 1):
                shutil.rmtree(target_dir, ignore_errors=True)
                record("clean", rep)
        for rep in range(1, args.reps + 1):
            record("warm", rep)
        names = list(EDITS)
        for rep in range(1, args.reps + 1):
            for name in names[rep % len(names):] + names[: rep % len(names)]:
                path = ROOT / EDITS[name]
                original = path.read_bytes()
                try:
                    path.write_bytes(original + MARKER.encode())
                    record(f"edit:{name}", rep)
                finally:
                    path.write_bytes(original)
                build(profile, target_dir)  # untimed restore build

    print("\nsummary (median, min-max, rebuilt targets)")
    for profile in args.profiles.split(","):
        for scenario in ["clean", "warm"] + [f"edit:{n}" for n in EDITS]:
            rows = [
                r for r in results
                if r["profile"] == profile and r["scenario"] == scenario
            ]
            if not rows:
                continue
            times = [r["seconds"] for r in rows]
            rebuilt = rows[0]["rebuilt"]
            shown = rebuilt if len(rebuilt) <= 6 else f"{len(rebuilt)} targets"
            print(
                f"{profile:7} {scenario:22} median {statistics.median(times):8.3f}s "
                f"range {min(times):.3f}-{max(times):.3f}s  rebuilt: {shown}"
            )


if __name__ == "__main__":
    main()
