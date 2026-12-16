#!/usr/bin/env python3
"""Measure clean, warm and single-edit compilation times repeatably.

Extends the JSON benchmark from the command-crate tickets (01/11/16):

  python3 scripts/benchmark-builds.py [--reps 2] \
      [--profiles dev,fast,release] \
      [--edits object-storage,compute,shared]

For each profile, in a disposable work directory under
target/benchmark-compilation/ (override with --work-dir, which must
stay under target/):

  clean   delete that profile's disposable target directory, build
  warm    build again unchanged (must rebuild nothing)
  edits   append a comment line to one file in the disposable source
          copy, build; the next scenario edits another file, so each
          timed build is exactly one single-file change from the
          previous state and no untimed restore build is needed

The developer's sources are never edited: builds run in a source copy
(Cargo.toml/Cargo.lock, src/, crates/, data/) inside the work
directory, with a per-profile CARGO_TARGET_DIR beside it. Unrelated
local changes are allowed and are copied as-is (and recorded); the
original edit-target digests, git status and existing
target/{debug,fast,release}/roci artifacts are snapshotted before the
run and verified unchanged afterwards, including on failure or
interruption. The work directory carries a marker file; the script
refuses to delete anything it did not create. It is kept after the run
for inspection/reuse (--skip-clean) unless --remove-work-after is
given; delete it manually to reclaim disk.

Builds are `cargo build --locked --offline --message-format=json`.
Release keeps the workspace ThinLTO profile; this script never changes
optimization settings. By default the compiler wrapper is disabled
(RUSTC_WRAPPER="" and RUSTC_WORKSPACE_WRAPPER="") so a compiler cache
such as sccache cannot mask recompilation; the inherited and effective
wrapper state is recorded in the context record either way.
--keep-wrapper measures with the developer's wrapper instead.

Rebuilt targets come from Cargo's JSON artifact messages
(fresh == false) and are verified exactly: a group edit must rebuild
only that group plus roci(lib)/roci(bin), a shared-engine edit the
engine plus every group plus roci(lib)/roci(bin), and a warm build
nothing. Cargo freshness is not a compiler-cache hit: fresh == true
only means Cargo considered the artifact up to date in this target
directory; with --keep-wrapper, a rebuilt (fresh == false) artifact
may still have been served by sccache instead of recompiled. The
timed interval is the whole cargo invocation, so the final roci(bin)
artifact includes linking (and ThinLTO in release); Cargo does not
split link time out separately.

Output is JSON lines: one context record (compiler, machine, jobs,
wrapper state, profile definitions and target directories, source and
original-state digests), one record per build (seconds, rebuilt and
fresh artifact counts/names), and one summary record with medians and
spread by profile and scenario, followed by a human-readable table
unless --json-only is given. Partial results are also written to
<work-dir>/results.jsonl as they complete, so an interrupted run keeps
its evidence and leaves the developer's tree and caches untouched.

Rehearsals (must fail, report no summary, leave originals untouched):
  --inject-fault edit-failure        first edit breaks compilation
  --inject-fault interrupt-after-edit  interrupt after applying an edit
"""

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # Python < 3.11; profile table is optional.
    tomllib = None

ROOT = Path(__file__).resolve().parent.parent
EDITS = {
    "object-storage": "crates/object-storage/src/copy.rs",
    "compute": "crates/compute/src/volume_attachment_list.rs",
    "database": "crates/database/src/listing.rs",
    "setup": "crates/setup/src/bootstrap.rs",
    "session": "crates/session/src/login.rs",
    "shared": "crates/cli-engine/src/client/attempt.rs",
}
# Workspace library target rebuilt by editing each group / the engine.
EDIT_LIB = {
    "object-storage": "roci_object_storage(lib)",
    "compute": "roci_compute(lib)",
    "database": "roci_database(lib)",
    "setup": "roci_setup(lib)",
    "session": "roci_session(lib)",
    "shared": "roci_cli_engine(lib)",
}
GROUP_LIBS = [EDIT_LIB[name] for name in EDITS if name != "shared"]
WORKSPACE_LIBS = GROUP_LIBS + [
    "roci_cli_engine(lib)",
    "roci_command_data(lib)",
    "roci_oci_core(lib)",
]
MARKER = "\n// benchmark edit (disposable copy; scripts/benchmark-builds.py)\n"
BROKEN = "\nfn __benchmark_broken( {\n"
COPY_ITEMS = ["Cargo.toml", "Cargo.lock", "src", "crates", "data"]
MARKER_FILE = ".roci-benchmark-compilation.json"
SCHEMA = 1


class BenchmarkError(Exception):
    """A build or verification failed; no summary is reported."""


def digest_bytes(data):
    return hashlib.sha256(data).hexdigest()


def digest_file(path):
    return digest_bytes(Path(path).read_bytes())


def build_command(profile, jobs=None):
    cmd = ["cargo", "build", "--locked", "--offline", "--message-format=json"]
    if profile == "release":
        cmd.append("--release")
    elif profile != "dev":
        cmd += ["--profile", profile]
    if jobs is not None:
        cmd += ["-j", str(jobs)]
    return cmd


def parse_cargo_messages(stdout):
    """Split Cargo JSON artifact messages into rebuilt/fresh target names."""
    rebuilt, fresh = [], []
    for line in stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-artifact":
            continue
        target = msg["target"]
        name = f"{target['name']}({','.join(target['kind'])})"
        (fresh if msg.get("fresh", True) else rebuilt).append(name)
    return sorted(rebuilt), sorted(fresh)


def expected_rebuilt(scenario):
    """Exact rebuilt set for warm/edit scenarios; None for clean/settle."""
    if scenario == "warm":
        return []
    if scenario.startswith("edit:"):
        name = scenario.split(":", 1)[1]
        if name == "shared":
            libs = [EDIT_LIB["shared"]] + GROUP_LIBS
        else:
            libs = [EDIT_LIB[name]]
        return sorted(libs + ["roci(lib)", "roci(bin)"])
    return None


def validate_rebuilt(scenario, rebuilt):
    expected = expected_rebuilt(scenario)
    if expected is not None:
        if sorted(rebuilt) != expected:
            raise BenchmarkError(
                f"{scenario}: rebuilt {sorted(rebuilt)} != expected "
                f"{expected}; refusing to report this timing"
            )
    elif scenario == "clean":
        missing = [t for t in WORKSPACE_LIBS + ["roci(lib)", "roci(bin)"]
                   if t not in rebuilt]
        if missing or len(rebuilt) < 20:
            raise BenchmarkError(
                f"clean: rebuilt {len(rebuilt)} targets, missing "
                f"workspace targets {missing}; not a clean build"
            )


def summarize_rows(rows):
    """Median/spread per (profile, scenario), excluding settle builds."""
    summary = {}
    for row in rows:
        if row["scenario"] == "settle":
            continue
        key = (row["profile"], row["scenario"])
        summary.setdefault(key, []).append(row)
    result = {}
    for (profile, scenario), group in sorted(summary.items()):
        times = [r["seconds"] for r in group]
        rebuilt_sets = sorted({tuple(r["rebuilt"]) for r in group})
        result.setdefault(profile, {})[scenario] = {
            "count": len(times),
            "seconds": times,
            "median_s": statistics.median(times),
            "min_s": min(times),
            "max_s": max(times),
            "spread_s": max(times) - min(times),
            "rebuilt": list(rebuilt_sets[0]) if len(rebuilt_sets) == 1 else None,
            "rebuilt_sets_consistent": len(rebuilt_sets) == 1,
            "rebuilt_count": len(group[0]["rebuilt"]),
        }
    return result


def wrapper_state(env, keep_wrapper):
    """Inherited vs effective compiler-wrapper (sccache) state."""
    def inherited(key):
        return env[key] if key in env else None

    state = {
        "inherited_RUSTC_WRAPPER": inherited("RUSTC_WRAPPER"),
        "inherited_RUSTC_WORKSPACE_WRAPPER": inherited(
            "RUSTC_WORKSPACE_WRAPPER"),
        "keep_wrapper": keep_wrapper,
        "sccache_on_path": shutil.which("sccache", path=env.get("PATH")),
        "sccache_env": {
            key: env[key]
            for key in ("SCCACHE_DIR", "SCCACHE_CACHE_SIZE",
                        "SCCACHE_IDLE_TIMEOUT")
            if key in env
        },
    }
    if keep_wrapper:
        state["effective_RUSTC_WRAPPER"] = inherited("RUSTC_WRAPPER")
        state["effective_RUSTC_WORKSPACE_WRAPPER"] = inherited(
            "RUSTC_WORKSPACE_WRAPPER")
    else:
        state["effective_RUSTC_WRAPPER"] = ""
        state["effective_RUSTC_WORKSPACE_WRAPPER"] = ""
    state["note"] = (
        "wrapper disabled by the benchmark so compiler-cache hits cannot "
        "mask recompilation; inherited state recorded above"
        if not keep_wrapper else
        "developer wrapper kept; a rebuilt artifact may be an sccache "
        "hit, and Cargo freshness is not a cache hit"
    )
    return state


def machine_context():
    cpu_model = None
    mem_total = None
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu_model = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                mem_total = int(line.split()[1]) * 1024
                break
    except (OSError, ValueError, IndexError):
        pass
    return {
        "system": platform.system(),
        "release": platform.release(),
        "machine": platform.machine(),
        "cpu_model": cpu_model,
        "cpu_count": os.cpu_count(),
        "memory_total_bytes": mem_total,
        "loadavg": list(os.getloadavg()) if hasattr(os, "getloadavg") else None,
        "python": platform.python_version(),
    }


def compiler_context(env):
    def run(argv):
        proc = subprocess.run(argv, env=env, capture_output=True, text=True)
        if proc.returncode != 0:
            raise BenchmarkError(
                f"{' '.join(argv)} failed: {proc.stderr.strip()[-500:]}")
        return proc.stdout.strip()

    rustc_vv = run(["rustc", "-Vv"])
    parsed = {}
    for line in rustc_vv.splitlines():
        if ": " in line:
            key, value = line.split(": ", 1)
            parsed[key] = value
    return {
        "rustc": rustc_vv.splitlines()[0] if rustc_vv else None,
        "rustc_host": parsed.get("host"),
        "rustc_commit": parsed.get("commit-hash"),
        "llvm": parsed.get("LLVM version"),
        "cargo": run(["cargo", "-V"]),
        "RUSTC": env.get("RUSTC"),
        "RUSTFLAGS": env.get("RUSTFLAGS"),
        "CARGO_ENCODED_RUSTFLAGS": env.get("CARGO_ENCODED_RUSTFLAGS"),
        "CARGO_HOME": env.get("CARGO_HOME"),
    }


def profile_definitions(root):
    """Workspace [profile.*] tables, proving release settings are as-is."""
    if tomllib is None:
        return {"note": "tomllib unavailable; profile tables not recorded"}
    try:
        data = tomllib.loads((root / "Cargo.toml").read_text())
    except (OSError, ValueError) as exc:
        return {"note": f"could not parse Cargo.toml profiles: {exc}"}
    return data.get("profile", {})


def git_state(root):
    def run(argv):
        proc = subprocess.run(argv, cwd=root, capture_output=True, text=True)
        return proc.stdout.strip() if proc.returncode == 0 else None

    status = run(["git", "status", "--porcelain"])
    return {
        "revision": run(["git", "rev-parse", "HEAD"]),
        "dirty": bool(status),
        "status_porcelain": status.splitlines() if status else [],
    }


def snapshot_original(root):
    """Digests/state of developer files and artifacts we must not touch."""
    files = {}
    for rel in list(EDITS.values()) + ["Cargo.toml", "Cargo.lock"]:
        path = root / rel
        files[rel] = digest_file(path) if path.is_file() else None
    artifacts = {}
    for profile_dir in ("debug", "fast", "release"):
        for name in ("roci", "roci.exe"):
            path = root / "target" / profile_dir / name
            if path.is_file():
                stat = path.stat()
                artifacts[f"target/{profile_dir}/{name}"] = {
                    "bytes": stat.st_size,
                    "mtime_ns": stat.st_mtime_ns,
                    "sha256": digest_file(path),
                }
    return {"files": files, "artifacts": artifacts, "git": git_state(root)}


def verify_original(root, before):
    after = snapshot_original(root)
    if after != before:
        changed = [
            key for key in ("files", "artifacts", "git")
            if after[key] != before[key]
        ]
        raise BenchmarkError(
            f"original developer state changed during benchmark: "
            f"{changed} (concurrent edits/builds also trip this check)")
    return after


def source_digest(root):
    """Digest over the copied source items, for copy-reuse decisions."""
    digest = hashlib.sha256()
    for item in COPY_ITEMS + [".cargo", "rust-toolchain.toml",
                              "rust-toolchain"]:
        path = root / item
        if not path.exists():
            continue
        files = [path] if path.is_file() else sorted(
            p for p in path.rglob("*") if p.is_file())
        for file in files:
            digest.update(str(file.relative_to(root)).encode())
            digest.update(file.read_bytes())
    return digest.hexdigest()


def copy_source(root, dest):
    """Copy into a sibling staging dir, then rename over dest.

    An interruption mid-copy leaves either the old complete copy or no
    copy, never a partial copy that a later run might reuse.
    """
    staging = dest.with_name(dest.name + "-copying")
    if staging.exists():
        shutil.rmtree(staging)
    staging.mkdir(parents=True)
    for item in COPY_ITEMS:
        src = root / item
        if not src.exists():
            raise BenchmarkError(f"required source item missing: {item}")
        if src.is_dir():
            shutil.copytree(src, staging / item)
        else:
            shutil.copy2(src, staging / item)
    for item in (".cargo", "rust-toolchain.toml", "rust-toolchain"):
        src = root / item
        if src.is_dir():
            shutil.copytree(src, staging / item)
        elif src.is_file():
            shutil.copy2(src, staging / item)
    if dest.exists():
        shutil.rmtree(dest)
    staging.rename(dest)


def prepare_work_dir(root, work_dir):
    """Create/validate the marked disposable work directory under target/."""
    target_root = (root / "target").resolve()
    work_dir = work_dir.resolve()
    if work_dir == target_root or target_root not in work_dir.parents:
        raise BenchmarkError(
            f"--work-dir must be a directory under {target_root}, "
            f"got {work_dir}")
    marker = work_dir / MARKER_FILE
    if work_dir.exists() and any(work_dir.iterdir()):
        if not marker.is_file():
            raise BenchmarkError(
                f"refusing to use non-empty unmarked directory {work_dir}; "
                "it may contain developer artifacts")
        try:
            recorded = json.loads(marker.read_text())
        except (OSError, ValueError) as exc:
            raise BenchmarkError(f"unreadable marker in {work_dir}: {exc}")
        if recorded.get("root") != str(root.resolve()):
            raise BenchmarkError(
                f"work directory {work_dir} belongs to "
                f"{recorded.get('root')}, not {root}")
    work_dir.mkdir(parents=True, exist_ok=True)
    marker.write_text(json.dumps(
        {"schema": SCHEMA, "root": str(root.resolve())}, indent=2) + "\n")
    return work_dir


def remove_inside(work_dir, path):
    """Delete a path only if it is directly inside the marked work dir."""
    path = Path(path)
    if path.resolve().parent != work_dir.resolve():
        raise BenchmarkError(f"refusing to delete {path} outside {work_dir}")
    if path.exists():
        shutil.rmtree(path)


def _stop_build(proc, sig):
    try:
        if hasattr(os, "killpg"):
            os.killpg(proc.pid, sig)
        elif sig == signal.SIGKILL:
            proc.kill()
        else:
            proc.terminate()
    except (ProcessLookupError, PermissionError):
        pass


def run_build(profile, source_dir, target_dir, env, jobs, timeout=None):
    cmd = build_command(profile, jobs)
    start = time.monotonic()
    proc = subprocess.Popen(
        cmd, cwd=source_dir, env=env, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True, start_new_session=True)
    try:
        stdout, stderr = proc.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        _stop_build(proc, signal.SIGKILL)
        proc.communicate()
        raise BenchmarkError(f"build timed out after {timeout}s: {cmd}")
    except KeyboardInterrupt:
        # Preserve developer state: stop the disposable build, then let
        # the caller verify originals and report the interruption.
        try:
            _stop_build(proc, signal.SIGTERM)
            proc.communicate(timeout=10)
        except Exception:
            _stop_build(proc, signal.SIGKILL)
        raise
    elapsed = time.monotonic() - start
    if proc.returncode != 0:
        tail = (stdout[-2000:] + stderr[-2000:]).strip()
        raise BenchmarkError(
            f"build failed ({' '.join(cmd)}, exit {proc.returncode}):\n{tail}")
    rebuilt, fresh = parse_cargo_messages(stdout)
    return {
        "seconds": round(elapsed, 3),
        "rebuilt": rebuilt,
        "rebuilt_count": len(rebuilt),
        "fresh_count": len(fresh),
        "artifacts_total": len(rebuilt) + len(fresh),
        "command": cmd,
        "target_dir": str(target_dir),
    }


def apply_edit(source_dir, name, fault=None):
    path = source_dir / EDITS[name]
    addition = BROKEN if fault == "edit-failure" else MARKER
    path.write_bytes(path.read_bytes() + addition.encode())


def restore_edit_files(root, source_dir):
    for rel in EDITS.values():
        shutil.copy2(root / rel, source_dir / rel)


def parse_csv(value, allowed, label):
    names = [part.strip() for part in value.split(",") if part.strip()]
    if not names:
        raise BenchmarkError(f"--{label} must name at least one value")
    if allowed is not None:
        unknown = [n for n in names if n not in allowed]
        if unknown:
            raise BenchmarkError(
                f"unknown --{label} values {unknown}; allowed: "
                f"{sorted(allowed)}")
    return names


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reps", type=int, default=2,
                        help="repetitions per scenario (default 2; "
                             "release edits cost ~80s each on a small VM)")
    parser.add_argument("--profiles", default="dev,fast,release")
    parser.add_argument("--edits", default="object-storage,compute,shared",
                        help="comma-separated edit targets, or 'all' for "
                             "every group plus shared")
    parser.add_argument("--skip-clean", action="store_true",
                        help="reuse existing disposable target dirs "
                             "(an untimed settle build absorbs source "
                             "restoration before the warm build)")
    parser.add_argument("--jobs", type=int, default=None,
                        help="cargo -j value; default is Cargo's default "
                             "parallelism (recorded either way)")
    parser.add_argument("--keep-wrapper", action="store_true",
                        help="keep the developer's RUSTC_WRAPPER instead "
                             "of disabling it (recorded; timings may "
                             "include compiler-cache hits)")
    parser.add_argument("--work-dir", default=None,
                        help="disposable work directory under target/ "
                             "(default target/benchmark-compilation)")
    parser.add_argument("--remove-work-after", action="store_true",
                        help="delete the disposable work directory after "
                             "a successful run")
    parser.add_argument("--timeout", type=float, default=None,
                        help="per-build timeout in seconds")
    parser.add_argument("--inject-fault",
                        choices=["edit-failure", "interrupt-after-edit"],
                        default=None,
                        help="rehearsal only: the run must fail, report "
                             "no summary, and leave originals untouched")
    parser.add_argument("--json-only", action="store_true",
                        help="suppress the human-readable summary table")
    args = parser.parse_args(argv)

    def _sigterm(_signum, _frame):
        raise KeyboardInterrupt("SIGTERM")

    signal.signal(signal.SIGTERM, _sigterm)
    before = None
    try:
        if args.reps < 1:
            raise BenchmarkError("--reps must be at least 1")
        if args.jobs is not None and args.jobs < 1:
            raise BenchmarkError("--jobs must be at least 1")
        profiles = parse_csv(args.profiles, None, "profiles")
        for profile in profiles:
            if not re.fullmatch(r"[A-Za-z0-9_-]+", profile):
                raise BenchmarkError(f"invalid profile name: {profile}")
        edits = (list(EDITS) if args.edits == "all"
                 else parse_csv(args.edits, EDITS, "edits"))

        root = ROOT
        work_dir = prepare_work_dir(
            root, Path(args.work_dir) if args.work_dir
            else root / "target" / "benchmark-compilation")
        source_dir = work_dir / "src"
        tmp_dir = work_dir / "tmp"
        tmp_dir.mkdir(exist_ok=True)

        before = snapshot_original(root)
        current_digest = source_digest(root)
        manifest_path = work_dir / "source-manifest.json"
        reused_source = False
        if source_dir.is_dir() and manifest_path.is_file():
            try:
                manifest = json.loads(manifest_path.read_text())
            except (OSError, ValueError):
                manifest = {}
            reused_source = manifest.get("source_digest") == current_digest
        if not reused_source:
            copy_source(root, source_dir)
            manifest_path.write_text(json.dumps(
                {"source_digest": current_digest}, indent=2) + "\n")

        env = dict(os.environ)
        wrapper = wrapper_state(env, args.keep_wrapper)
        env["CARGO_NET_OFFLINE"] = "true"
        env["RUSTC_WRAPPER"] = wrapper["effective_RUSTC_WRAPPER"] or ""
        env["RUSTC_WORKSPACE_WRAPPER"] = (
            wrapper["effective_RUSTC_WORKSPACE_WRAPPER"] or "")
        inherited_tmpdir = env.get("TMPDIR")
        env["TMPDIR"] = str(tmp_dir)  # disk-backed, not a small tmpfs

        jobs_state = {
            "requested_jobs": args.jobs,
            "env_CARGO_BUILD_JOBS": os.environ.get("CARGO_BUILD_JOBS"),
            "cpu_count": os.cpu_count(),
            "effective": (f"-j {args.jobs}" if args.jobs is not None
                          else "cargo default parallelism"),
        }
        context = {
            "record": "context",
            "schema": SCHEMA,
            "benchmark": "compilation",
            "workload": "clean / unchanged / single-comment-edit cargo "
                        "builds in a disposable source copy; timed "
                        "interval is the whole cargo invocation and "
                        "the final roci(bin) artifact includes linking "
                        "(and ThinLTO in release)",
            "freshness_note": "Cargo fresh == true means the artifact "
                              "was considered up to date in this target "
                              "directory; it is not a compiler-cache "
                              "(sccache) hit",
            "reps": args.reps,
            "profiles": profiles,
            "edits": {name: EDITS[name] for name in edits},
            "skip_clean": args.skip_clean,
            "inject_fault": args.inject_fault,
            "compiler": compiler_context(env),
            "machine": machine_context(),
            "jobs": jobs_state,
            "wrapper": wrapper,
            "profile_definitions": profile_definitions(root),
            "target_dirs": {
                profile: str(work_dir / f"target-{profile}")
                for profile in profiles
            },
            "target_dirs_existed_before": {
                profile: (work_dir / f"target-{profile}").is_dir()
                for profile in profiles
            },
            "source_copy": str(source_dir),
            "source_digest": current_digest,
            "source_copy_reused": reused_source,
            "work_dir": str(work_dir),
            "tmpdir": {"inherited": inherited_tmpdir,
                       "effective": str(tmp_dir)},
            "cache_state": "disposable per-profile target directories; "
                           "shared Cargo registry cache (already "
                           "fetched, --offline); developer target/ "
                           "artifacts untouched",
            "original_state_before": before,
        }
        print(json.dumps(context), flush=True)

        rows = []
        results_path = work_dir / "results.jsonl"
        fault_pending = args.inject_fault

        def record(profile, scenario, rep, target_dir):
            result = run_build(profile, source_dir, target_dir,
                               {**env, "CARGO_TARGET_DIR": str(target_dir)},
                               args.jobs, timeout=args.timeout)
            validate_rebuilt(scenario, result["rebuilt"])
            row = {"record": "build", "profile": profile,
                   "scenario": scenario, "rep": rep, **result}
            rows.append(row)
            print(json.dumps(row), flush=True)
            with results_path.open("a") as handle:
                handle.write(json.dumps(row) + "\n")
            return row

        results_path.write_text("")
        for profile in profiles:
            target_dir = work_dir / f"target-{profile}"
            restore_edit_files(root, source_dir)
            if args.skip_clean:
                record(profile, "settle", 0, target_dir)
            else:
                for rep in range(1, args.reps + 1):
                    remove_inside(work_dir, target_dir)
                    record(profile, "clean", rep, target_dir)
            for rep in range(1, args.reps + 1):
                record(profile, "warm", rep, target_dir)
            for rep in range(1, args.reps + 1):
                order = edits[rep % len(edits):] + edits[:rep % len(edits)]
                for name in order:
                    fault = fault_pending
                    fault_pending = None
                    apply_edit(source_dir, name,
                               fault if fault == "edit-failure" else None)
                    if fault == "interrupt-after-edit":
                        raise KeyboardInterrupt(
                            "injected interrupt after edit")
                    record(profile, f"edit:{name}", rep, target_dir)

        verify_original(root, before)
        summary = {
            "record": "summary",
            "schema": SCHEMA,
            "benchmark": "compilation",
            "profiles": summarize_rows(rows),
            "original_state_verified_unchanged": True,
            "work_dir": str(work_dir),
            "machine_loadavg_end": (list(os.getloadavg())
                                    if hasattr(os, "getloadavg") else None),
        }
        print(json.dumps(summary), flush=True)
        if not args.json_only:
            print("\nsummary (median, spread = max-min, rebuilt targets)")
            for profile in profiles:
                for scenario, stats in summary["profiles"].get(
                        profile, {}).items():
                    rebuilt = stats["rebuilt"]
                    shown = (rebuilt if rebuilt is not None
                             and len(rebuilt) <= 8
                             else f"{stats['rebuilt_count']} targets")
                    print(f"{profile:7} {scenario:22} "
                          f"median {stats['median_s']:8.3f}s "
                          f"spread {stats['spread_s']:.3f}s "
                          f"range {stats['min_s']:.3f}-{stats['max_s']:.3f}s "
                          f"rebuilt: {shown}")
        if args.remove_work_after:
            shutil.rmtree(work_dir)
        return 0
    except KeyboardInterrupt:
        print("benchmark interrupted; disposable work directory kept",
              file=sys.stderr)
        if before is not None:
            try:
                verify_original(ROOT, before)
                print("original developer state verified unchanged",
                      file=sys.stderr)
            except BenchmarkError as exc:
                print(f"benchmark failed: {exc}", file=sys.stderr)
                return 1
        return 130
    except BenchmarkError as exc:
        print(f"benchmark failed: {exc}", file=sys.stderr)
        if before is not None:
            try:
                verify_original(ROOT, before)
                print("original developer state verified unchanged",
                      file=sys.stderr)
            except BenchmarkError as verify_exc:
                print(f"benchmark failed: {verify_exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
