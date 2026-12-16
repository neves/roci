#!/usr/bin/env python3
"""Tests for scripts/benchmark-builds.py using a fake cargo/rustc.

The fake cargo mimics Cargo freshness: it remembers edit-file digests
in the disposable target dir and reports fresh == false exactly for
the workspace targets a real single-file edit would rebuild, so the
benchmark's rebuilt-set verification, disposable-copy isolation and
failure handling run in milliseconds without compiling anything.
"""
import hashlib
import importlib.util
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).parent / "benchmark-builds.py"
spec = importlib.util.spec_from_file_location("benchmark_builds", SCRIPT)
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)

FAKE_CARGO = r'''
import hashlib, json, os, sys
from pathlib import Path

EDITS = {
    "object-storage": ("crates/object-storage/src/copy.rs",
                       "roci_object_storage"),
    "compute": ("crates/compute/src/volume_attachment_list.rs",
                "roci_compute"),
    "database": ("crates/database/src/listing.rs", "roci_database"),
    "setup": ("crates/setup/src/bootstrap.rs", "roci_setup"),
    "session": ("crates/session/src/login.rs", "roci_session"),
    "shared": ("crates/cli-engine/src/client/attempt.rs",
               "roci_cli_engine"),
}
GROUPS = [v[1] for k, v in EDITS.items() if k != "shared"]
ARTIFACTS = ([(f"dep{i}", "lib") for i in range(30)]
             + [(name, "lib") for name in GROUPS]
             + [("roci_cli_engine", "lib"), ("roci_command_data", "lib"),
                ("roci_oci_core", "lib"), ("roci", "lib"),
                ("roci", "bin")])

if sys.argv[1:] == ["-V"]:
    print("cargo 1.100.1 (fake)")
    raise SystemExit(0)

source = Path.cwd()
target = Path(os.environ["CARGO_TARGET_DIR"])
target.mkdir(parents=True, exist_ok=True)
digests = {}
for name, (rel, _lib) in EDITS.items():
    data = (source / rel).read_bytes()
    if b"__benchmark_broken" in data:
        print("error: fake compile failure", file=sys.stderr)
        raise SystemExit(101)
    digests[name] = hashlib.sha256(data).hexdigest()
state_file = target / "fake-state.json"
previous = (json.loads(state_file.read_text())
            if state_file.is_file() else None)
if previous is None:
    rebuilt = {f"{name}({kind})" for name, kind in ARTIFACTS}
else:
    changed = [n for n in EDITS if digests[n] != previous.get(n)]
    rebuilt = set()
    for name in changed:
        if name == "shared":
            rebuilt |= {f"{g}(lib)" for g in GROUPS}
            rebuilt.add("roci_cli_engine(lib)")
        else:
            rebuilt.add(f"{EDITS[name][1]}(lib)")
    if changed:
        rebuilt |= {"roci(lib)", "roci(bin)"}
state_file.write_text(json.dumps(digests))
for name, kind in ARTIFACTS:
    label = f"{name}({kind})"
    print(json.dumps({
        "reason": "compiler-artifact",
        "fresh": label not in rebuilt,
        "target": {"name": name, "kind": [kind]},
    }))
'''

FAKE_RUSTC = """#!/bin/sh
echo 'rustc 1.100.1 (fake 2026-11-25)'
echo 'binary: rustc'
echo 'commit-hash: fakehash'
echo 'host: x86_64-unknown-linux-gnu'
echo 'release: 1.100.1'
echo 'LLVM version: 23.1.5'
"""


def make_fake_root(base):
    root = Path(base) / "repo"
    (root / "src").mkdir(parents=True)
    (root / "data").mkdir()
    (root / "src" / "lib.rs").write_text("// lib\n")
    (root / "src" / "main.rs").write_text("fn main() {}\n")
    (root / "data" / "x.txt").write_text("x\n")
    (root / "Cargo.toml").write_text(
        '[package]\nname = "roci"\nversion = "0.0.1"\n\n'
        '[profile.release]\nstrip = true\nlto = "thin"\npanic = "abort"\n\n'
        '[profile.fast]\ninherits = "release"\nlto = false\n'
        'incremental = true\n')
    (root / "Cargo.lock").write_text("# lock\n")
    for rel in bench.EDITS.values():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("// original\n")
    # Existing developer artifact that must never be touched.
    artifact = root / "target" / "release" / "roci"
    artifact.parent.mkdir(parents=True)
    artifact.write_bytes(b"developer binary")
    return root


def make_fake_tools(base):
    tools = Path(base) / "bin"
    tools.mkdir()
    cargo = tools / "cargo"
    cargo.write_text("#!/usr/bin/env python3\n" + FAKE_CARGO)
    rustc = tools / "rustc"
    rustc.write_text(FAKE_RUSTC)
    for path in (cargo, rustc):
        path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return tools


class ParseAndValidateTests(unittest.TestCase):
    def test_parse_freshness(self):
        stdout = "\n".join([
            json.dumps({"reason": "compiler-artifact", "fresh": False,
                        "target": {"name": "roci", "kind": ["bin"]}}),
            json.dumps({"reason": "compiler-artifact", "fresh": True,
                        "target": {"name": "serde", "kind": ["lib"]}}),
            "not json",
            json.dumps({"reason": "build-finished", "success": True}),
        ])
        rebuilt, fresh = bench.parse_cargo_messages(stdout)
        self.assertEqual(rebuilt, ["roci(bin)"])
        self.assertEqual(fresh, ["serde(lib)"])

    def test_group_edit_expected_set(self):
        bench.validate_rebuilt(
            "edit:compute",
            ["roci_compute(lib)", "roci(lib)", "roci(bin)"])
        with self.assertRaises(bench.BenchmarkError):
            # Sibling group rebuilding breaks isolation verification.
            bench.validate_rebuilt(
                "edit:compute",
                ["roci_compute(lib)", "roci_database(lib)",
                 "roci(lib)", "roci(bin)"])

    def test_shared_edit_expected_set(self):
        bench.validate_rebuilt("edit:shared",
                               bench.expected_rebuilt("edit:shared"))
        self.assertNotIn("roci_oci_core(lib)",
                         bench.expected_rebuilt("edit:shared"))
        with self.assertRaises(bench.BenchmarkError):
            bench.validate_rebuilt("edit:shared", ["roci_cli_engine(lib)"])

    def test_warm_must_rebuild_nothing(self):
        bench.validate_rebuilt("warm", [])
        with self.assertRaises(bench.BenchmarkError):
            bench.validate_rebuilt("warm", ["roci(bin)"])

    def test_clean_must_rebuild_workspace(self):
        with self.assertRaises(bench.BenchmarkError):
            bench.validate_rebuilt("clean", ["roci(bin)"] * 30)

    def test_summary_median_and_spread(self):
        rows = [
            {"profile": "dev", "scenario": "clean", "seconds": s,
             "rebuilt": ["roci(bin)"]}
            for s in (10.0, 12.0, 11.0)
        ] + [{"profile": "dev", "scenario": "settle", "seconds": 99.0,
              "rebuilt": []}]
        summary = bench.summarize_rows(rows)
        clean = summary["dev"]["clean"]
        self.assertEqual(clean["median_s"], 11.0)
        self.assertEqual(clean["spread_s"], 2.0)
        self.assertNotIn("settle", summary["dev"])

    def test_build_command_profiles_and_jobs(self):
        self.assertEqual(
            bench.build_command("dev"),
            ["cargo", "build", "--locked", "--offline",
             "--message-format=json"])
        self.assertIn("--release", bench.build_command("release"))
        self.assertEqual(bench.build_command("fast", 2)[-4:],
                         ["--profile", "fast", "-j", "2"])

    def test_wrapper_state_recorded_and_disabled_by_default(self):
        env = {"PATH": os.environ.get("PATH", ""),
               "RUSTC_WRAPPER": "sccache", "SCCACHE_DIR": "/tmp/scc"}
        state = bench.wrapper_state(env, keep_wrapper=False)
        self.assertEqual(state["inherited_RUSTC_WRAPPER"], "sccache")
        self.assertEqual(state["effective_RUSTC_WRAPPER"], "")
        self.assertEqual(state["sccache_env"], {"SCCACHE_DIR": "/tmp/scc"})
        kept = bench.wrapper_state(env, keep_wrapper=True)
        self.assertEqual(kept["effective_RUSTC_WRAPPER"], "sccache")
        unset = bench.wrapper_state({"PATH": ""}, keep_wrapper=False)
        self.assertIsNone(unset["inherited_RUSTC_WRAPPER"])


class WorkDirTests(unittest.TestCase):
    def test_work_dir_must_be_under_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_fake_root(tmp)
            with self.assertRaises(bench.BenchmarkError):
                bench.prepare_work_dir(root, root / "elsewhere")
            with self.assertRaises(bench.BenchmarkError):
                bench.prepare_work_dir(root, root / "target")

    def test_unmarked_nonempty_dir_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_fake_root(tmp)
            precious = root / "target" / "precious"
            precious.mkdir(parents=True)
            (precious / "keep.txt").write_text("keep")
            with self.assertRaises(bench.BenchmarkError):
                bench.prepare_work_dir(root, precious)
            self.assertEqual((precious / "keep.txt").read_text(), "keep")


class EndToEndTests(unittest.TestCase):
    def run_bench(self, root, tools, *argv, extra_env=None):
        env = dict(os.environ)
        env["PATH"] = f"{tools}:{env.get('PATH', '')}"
        env["RUSTC_WRAPPER"] = "sccache"
        if extra_env:
            env.update(extra_env)
        # Point the script at the fake root by running a copy of it
        # from inside that root (ROOT is derived from __file__).
        script = root / "scripts" / "benchmark-builds.py"
        script.parent.mkdir(exist_ok=True)
        script.write_bytes(SCRIPT.read_bytes())
        return subprocess.run(
            [sys.executable, str(script), *argv],
            cwd=root, env=env, capture_output=True, text=True)

    def digests(self, root):
        return {
            rel: hashlib.sha256((root / rel).read_bytes()).hexdigest()
            for rel in bench.EDITS.values()
        }

    def test_full_run_isolated_and_verified(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_fake_root(tmp)
            tools = make_fake_tools(tmp)
            # Unrelated local change present before the run.
            (root / "src" / "lib.rs").write_text("// unrelated change\n")
            before = self.digests(root)
            artifact = root / "target" / "release" / "roci"
            artifact_before = artifact.read_bytes()
            proc = self.run_bench(
                root, tools, "--reps", "2", "--profiles", "dev,fast",
                "--edits", "object-storage,compute,shared", "--json-only")
            self.assertEqual(proc.returncode, 0, proc.stderr)
            records = [json.loads(line)
                       for line in proc.stdout.splitlines() if line.strip()]
            context = records[0]
            self.assertEqual(context["record"], "context")
            self.assertEqual(context["wrapper"]["inherited_RUSTC_WRAPPER"],
                             "sccache")
            self.assertEqual(context["wrapper"]["effective_RUSTC_WRAPPER"],
                             "")
            self.assertEqual(context["compiler"]["rustc_host"],
                             "x86_64-unknown-linux-gnu")
            self.assertEqual(
                context["profile_definitions"]["release"]["lto"], "thin")
            self.assertIn("target-dev", context["target_dirs"]["dev"])
            summary = records[-1]
            self.assertEqual(summary["record"], "summary")
            self.assertTrue(summary["original_state_verified_unchanged"])
            for profile in ("dev", "fast"):
                stats = summary["profiles"][profile]
                self.assertEqual(stats["clean"]["count"], 2)
                self.assertEqual(stats["warm"]["rebuilt"], [])
                self.assertEqual(
                    stats["edit:object-storage"]["rebuilt"],
                    ["roci(bin)", "roci(lib)",
                     "roci_object_storage(lib)"])
                self.assertEqual(
                    len(stats["edit:shared"]["rebuilt"]), 8)
            # Originals and the unrelated change are untouched; edits
            # only ever landed in the disposable copy.
            self.assertEqual(self.digests(root), before)
            self.assertEqual(artifact.read_bytes(), artifact_before)
            self.assertEqual((root / "src" / "lib.rs").read_text(),
                             "// unrelated change\n")
            copied = (root / "target" / "benchmark-compilation" / "src"
                      / bench.EDITS["shared"])
            self.assertIn("benchmark edit", copied.read_text())

    def test_skip_clean_reuse_and_settle(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_fake_root(tmp)
            tools = make_fake_tools(tmp)
            first = self.run_bench(root, tools, "--reps", "1",
                                   "--profiles", "dev", "--json-only")
            self.assertEqual(first.returncode, 0, first.stderr)
            second = self.run_bench(root, tools, "--reps", "1",
                                    "--profiles", "dev", "--skip-clean",
                                    "--json-only")
            self.assertEqual(second.returncode, 0, second.stderr)
            records = [json.loads(line)
                       for line in second.stdout.splitlines() if line.strip()]
            scenarios = [r["scenario"] for r in records
                         if r["record"] == "build"]
            self.assertEqual(scenarios[0], "settle")
            self.assertNotIn("clean", scenarios)
            warm = [r for r in records if r.get("scenario") == "warm"][0]
            self.assertEqual(warm["rebuilt"], [])

    def test_edit_failure_leaves_originals_untouched(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_fake_root(tmp)
            tools = make_fake_tools(tmp)
            before = self.digests(root)
            artifact = root / "target" / "release" / "roci"
            proc = self.run_bench(
                root, tools, "--reps", "1", "--profiles", "dev",
                "--inject-fault", "edit-failure", "--json-only")
            self.assertEqual(proc.returncode, 1)
            self.assertIn("benchmark failed", proc.stderr)
            self.assertIn("verified unchanged", proc.stderr)
            self.assertNotIn('"record": "summary"', proc.stdout)
            self.assertEqual(self.digests(root), before)
            self.assertEqual(artifact.read_bytes(), b"developer binary")

    def test_interrupt_after_edit_leaves_originals_untouched(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_fake_root(tmp)
            tools = make_fake_tools(tmp)
            before = self.digests(root)
            proc = self.run_bench(
                root, tools, "--reps", "1", "--profiles", "dev",
                "--inject-fault", "interrupt-after-edit", "--json-only")
            self.assertEqual(proc.returncode, 130)
            self.assertIn("interrupted", proc.stderr)
            self.assertIn("verified unchanged", proc.stderr)
            self.assertNotIn('"record": "summary"', proc.stdout)
            self.assertEqual(self.digests(root), before)


if __name__ == "__main__":
    unittest.main()
