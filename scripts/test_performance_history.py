import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from performance_history import (
    History,
    HistoryError,
    load_import_file,
    records_from_benchmark,
    regression_report,
    series_groups,
    summarize_values,
    validate_record,
)

SCRIPT = Path(__file__).parent / "performance_history.py"
HOST = {"system": "Linux", "release": "6.8", "machine": "x86_64",
        "python": "3.12.0", "cpu_count": 4}


def startup_document(revision, samples, host=None, profile="release"):
    return {
        "schema": 1,
        "benchmark": "startup",
        "workload": "--version, process exit",
        "binary": {"path": "target/release/roci", "bytes": 100,
                   "sha256": "ab" * 32, "profile": profile,
                   "revision": revision},
        "host": host or HOST,
        "cache_state": "warm",
        "warmups": 5,
        "samples_ms": samples,
        # Deliberately wrong summary: retrieval must recompute from raw.
        "summary": {"count": 999, "median_ms": 999.0},
    }


def import_document(history, document, timestamp, **kwargs):
    records, skipped = records_from_benchmark(
        document, timestamp=timestamp, **kwargs)
    return history.import_records(records), skipped


class RecordValidationTests(unittest.TestCase):
    def base(self, **overrides):
        record = {
            "schema": 1, "kind": "performance-run",
            "metric": "startup.latency", "unit": "ms",
            "direction": "lower-is-better", "workload": "--version",
            "revision": "aaa111", "timestamp": "2026-12-16T10:00:00Z",
            "environment": {"system": "Linux", "machine": "x86_64"},
            "profile": "release", "values": [5.0, 6.0, 7.0],
        }
        record.update(overrides)
        return record

    def test_valid_record_normalized(self):
        record = validate_record(self.base(
            timestamp="2026-12-16T12:00:00+02:00"))
        self.assertEqual(record["timestamp"], "2026-12-16T10:00:00Z")
        self.assertEqual(record["sample_count"], 3)

    def test_incompatible_unit_rejected(self):
        with self.assertRaisesRegex(HistoryError, "incompatible s"):
            validate_record(self.base(unit="s"))

    def test_incompatible_direction_rejected(self):
        with self.assertRaisesRegex(HistoryError, "incompatible"):
            validate_record(self.base(direction="higher-is-better"))

    def test_malformed_records_rejected(self):
        bad = [
            self.base(schema=2),
            self.base(kind="other"),
            self.base(values=[]),
            self.base(values=[1.0, "fast"]),
            self.base(values=[1.0, float("nan")]),
            self.base(values=[-1.0]),
            self.base(values=[True]),
            self.base(sample_count=2),
            self.base(timestamp="2026-12-16 10:00"),
            self.base(timestamp="not-a-time"),
            self.base(environment={"system": "Linux"}),
            self.base(revision=""),
            self.base(unknown_field=1),
            "not an object",
        ]
        for record in bad:
            with self.subTest(record=repr(record)[:60]):
                with self.assertRaises(HistoryError):
                    validate_record(record)

    def test_unregistered_metric_accepted_with_declared_unit(self):
        record = validate_record(self.base(
            metric="future.family", unit="widgets"))
        self.assertEqual(record["unit"], "widgets")


class HistoryStorageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.history = History(Path(self.tmp.name) / "history")

    def tearDown(self):
        # Artifacts are read-only; make them removable on strict systems.
        for path in Path(self.tmp.name).rglob("*.json"):
            path.chmod(0o644)
        self.tmp.cleanup()

    def test_two_revisions_retrieved_and_recomputed(self):
        import_document(self.history,
                        startup_document("aaa111", [5.0, 6.0, 7.0, 100.0]),
                        "2026-12-16T10:00:00Z")
        import_document(self.history,
                        startup_document("bbb222", [6.0, 6.5, 7.0]),
                        "2026-12-16T11:00:00Z")
        entries = self.history.read_index()
        self.assertEqual([e["revision"] for e in entries],
                         ["aaa111", "bbb222"])
        first = self.history.read_artifact(entries[0]["run_id"])
        self.assertEqual(first["values"], [5.0, 6.0, 7.0, 100.0])
        stats = summarize_values(first["values"])
        self.assertEqual(stats["count"], 4)
        self.assertEqual(stats["median"], 6.5)  # not the stored 999.0
        self.assertEqual(stats["p95"], 100.0)
        self.assertTrue(self.history.verify()["ok"])

    def test_reimport_is_idempotent_and_keeps_first_timestamp(self):
        document = startup_document("aaa111", [5.0, 6.0, 7.0])
        first, _ = import_document(self.history, document,
                                   "2026-12-16T10:00:00Z")
        second, _ = import_document(self.history, document,
                                    "2026-12-17T10:00:00Z")
        self.assertEqual(first[0]["status"], "stored")
        self.assertEqual(second[0]["status"], "already-present")
        self.assertEqual(first[0]["run_id"], second[0]["run_id"])
        entries = self.history.read_index()
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0]["timestamp"], "2026-12-16T10:00:00Z")
        artifact = self.history.artifact_path(first[0]["run_id"])
        self.assertEqual(artifact.stat().st_mode & 0o222, 0)

    def test_explicit_run_id_conflict_rejected_without_overwrite(self):
        record = validate_record({
            "schema": 1, "kind": "performance-run",
            "metric": "startup.latency", "unit": "ms",
            "direction": "lower-is-better", "workload": "--version",
            "revision": "aaa111", "timestamp": "2026-12-16T10:00:00Z",
            "environment": {"system": "Linux", "machine": "x86_64"},
            "profile": "release", "values": [5.0], "run_id": "ci-run-1",
        })
        self.history.import_records([record])
        conflicting = {**record, "values": [9.0]}
        with self.assertRaisesRegex(HistoryError, "immutable"):
            self.history.import_records([conflicting])
        self.assertEqual(
            self.history.read_artifact("ci-run-1")["values"], [5.0])

    def test_incomparable_environments_never_combined(self):
        import_document(self.history,
                        startup_document("aaa111", [5.0, 6.0]),
                        "2026-12-16T10:00:00Z")
        import_document(
            self.history,
            startup_document("aaa111", [9.0, 10.0],
                             host={**HOST, "system": "Darwin",
                                   "machine": "arm64"}),
            "2026-12-16T10:05:00Z")
        import_document(self.history,
                        startup_document("aaa111", [3.0, 4.0],
                                         profile="fast"),
                        "2026-12-16T10:10:00Z")
        import_document(self.history,
                        startup_document("bbb222", [5.5, 6.5]),
                        "2026-12-16T11:00:00Z",
                        environment_label="runner-pool-b")
        groups = series_groups(self.history.scan_artifacts())
        self.assertEqual(len(groups), 4)
        by_env = {(g["environment"], g["profile"]): g for g in groups}
        linux = by_env[("Linux/x86_64", "release")]
        self.assertEqual(linux["pooled_statistics"]["count"], 2)
        self.assertEqual(linux["pooled_statistics"]["median"], 5.5)
        # Every run stays individually retrievable.
        self.assertEqual(len(self.history.read_index()), 4)

    def test_index_rebuilt_after_loss_and_corruption_detected(self):
        import_document(self.history,
                        startup_document("aaa111", [5.0, 6.0]),
                        "2026-12-16T10:00:00Z")
        self.history.index_path.unlink()
        self.assertEqual(self.history.read_index(), [])
        self.assertFalse(self.history.verify()["ok"])
        entries = self.history.reindex()
        self.assertEqual(len(entries), 1)
        self.assertTrue(self.history.verify()["ok"])
        # Tampering with the index is detected, then healed by reindex.
        payload = json.loads(self.history.index_path.read_text())
        payload["runs"][0]["revision"] = "forged"
        self.history.index_path.write_text(json.dumps(payload))
        self.assertFalse(self.history.verify()["ok"])
        self.history.reindex()
        self.assertTrue(self.history.verify()["ok"])


class BenchmarkImportTests(unittest.TestCase):
    def test_case_families_and_empty_throughput_skipped(self):
        document = {
            "schema": 1, "benchmark": "download-throughput",
            "workload": "download",
            "binary": {"profile": "release", "revision": "aaa111"},
            "host": HOST,
            "cases": [
                {"case": "empty to file", "payload_bytes": 0,
                 "samples_ms": [19.0, 20.0],
                 "samples_verified_useful_bytes_per_second": []},
                {"case": "large to file", "payload_bytes": 8388608,
                 "samples_ms": [118.0, 119.0],
                 "samples_verified_useful_bytes_per_second":
                     [70_000_000.0, 71_000_000.0]},
            ],
        }
        records, skipped = records_from_benchmark(
            document, timestamp="2026-12-16T10:00:00Z")
        metrics = {(r["metric"], r["workload"]) for r in records}
        self.assertEqual(metrics, {
            ("download.latency", "empty to file"),
            ("download.latency", "large to file"),
            ("download.throughput", "large to file"),
        })
        throughput = next(r for r in records
                          if r["metric"] == "download.throughput")
        self.assertEqual(throughput["unit"], "bytes_per_second")
        self.assertEqual(throughput["direction"], "higher-is-better")
        self.assertEqual(len(skipped), 1)
        self.assertIn("empty", skipped[0]["reason"])

    def test_binary_size_absent_platform_skipped_not_zero(self):
        document = {
            "schema": 1, "benchmark": "binary-size", "workload": "size",
            "version": "0.0.1", "revision": "v0.0.1", "profile": "release",
            "targets": [
                {"platform": "linux-x64", "target": "x86_64-unknown-linux-gnu",
                 "status": "present", "executable_bytes": 100,
                 "archive_bytes": 50},
                {"platform": "linux-x64-musl",
                 "target": "x86_64-unknown-linux-musl", "status": "absent"},
            ],
        }
        records, skipped = records_from_benchmark(
            document, timestamp="2026-12-16T10:00:00Z")
        self.assertEqual(len(records), 2)
        self.assertTrue(all(r["values"] != [0] for r in records))
        self.assertEqual(skipped[0]["workload"], "linux-x64-musl")

    def test_missing_revision_rejected(self):
        with self.assertRaisesRegex(HistoryError, "no revision"):
            records_from_benchmark(
                startup_document("unknown", [5.0]),
                timestamp="2026-12-16T10:00:00Z")

    def test_compilation_json_lines(self):
        lines = [
            json.dumps({"record": "context", "benchmark": "compilation",
                        "machine": {"system": "Linux", "machine": "x86_64",
                                    "cpu_count": 4},
                        "compiler": {"rustc": "rustc 1.100.1"}}),
            json.dumps({"record": "build", "profile": "fast",
                        "scenario": "warm", "seconds": 0.7}),
            json.dumps({"record": "summary", "benchmark": "compilation",
                        "profiles": {"fast": {"warm": {
                            "count": 2, "seconds": [0.7, 0.8],
                            "rebuilt": [], "rebuilt_count": 0,
                            "rebuilt_sets_consistent": True}}}}),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "compilation.jsonl"
            path.write_text("\n".join(lines) + "\n")
            with self.assertRaisesRegex(HistoryError, "--revision"):
                load_import_file(path, timestamp="2026-12-16T10:00:00Z")
            records, _ = load_import_file(
                path, timestamp="2026-12-16T10:00:00Z",
                revision_override="aaa111")
        self.assertEqual(len(records), 1)
        self.assertEqual(records[0]["metric"], "compilation.seconds")
        self.assertEqual(records[0]["unit"], "s")
        self.assertEqual(records[0]["profile"], "fast")
        self.assertEqual(records[0]["values"], [0.7, 0.8])

    def test_partial_compilation_run_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "partial.jsonl"
            path.write_text(json.dumps({"record": "context"}) + "\n")
            with self.assertRaisesRegex(HistoryError, "partial"):
                load_import_file(path, timestamp="2026-12-16T10:00:00Z",
                                 revision_override="aaa111")


class CliTests(unittest.TestCase):
    def run_cli(self, *argv):
        return subprocess.run(
            [sys.executable, str(SCRIPT), *argv],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def test_import_list_show_series_and_failures(self):
        with tempfile.TemporaryDirectory() as tmp:
            history = str(Path(tmp) / "history")
            files = []
            for revision, samples, stamp in (
                ("aaa111", [5.0, 6.0, 7.0], "2026-12-16T10:00:00Z"),
                ("bbb222", [6.0, 7.0, 8.0], "2026-12-16T11:00:00Z"),
            ):
                path = Path(tmp) / f"{revision}.json"
                path.write_text(json.dumps(
                    startup_document(revision, samples)))
                files.append((path, stamp))
            for path, stamp in files:
                proc = self.run_cli("import", "--history", history,
                                    "--timestamp", stamp, str(path))
                self.assertEqual(proc.returncode, 0, proc.stderr)
            # Reimport: idempotent, still two runs.
            proc = self.run_cli("import", "--history", history,
                                "--timestamp", "2026-12-18T10:00:00Z",
                                str(files[0][0]))
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertIn("already-present", proc.stdout)
            proc = self.run_cli("list", "--history", history)
            runs = json.loads(proc.stdout)["runs"]
            self.assertEqual(len(runs), 2)
            proc = self.run_cli("show", "--history", history,
                                runs[0]["run_id"])
            shown = json.loads(proc.stdout)
            self.assertEqual(shown["values"], [5.0, 6.0, 7.0])
            self.assertEqual(shown["statistics"]["median"], 6.0)
            proc = self.run_cli("series", "--history", history,
                                "--metric", "startup.latency")
            series = json.loads(proc.stdout)["series"]
            self.assertEqual(len(series), 1)
            self.assertEqual(
                [r["revision"] for r in series[0]["runs"]],
                ["aaa111", "bbb222"])
            self.assertEqual(series[0]["pooled_statistics"]["count"], 6)
            proc = self.run_cli("verify", "--history", history)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            # Malformed input fails and imports nothing.
            bad = Path(tmp) / "bad.json"
            bad.write_text('{"schema": 1, "benchmark": "startup"}')
            proc = self.run_cli("import", "--history", history, str(bad))
            self.assertEqual(proc.returncode, 1)
            self.assertIn("failed", proc.stderr)
            proc = self.run_cli("list", "--history", history)
            self.assertEqual(len(json.loads(proc.stdout)["runs"]), 2)
            for path in Path(tmp).rglob("runs/*.json"):
                path.chmod(0o644)



def history_record(metric, unit, direction, revision, values,
                   workload="case", environment=None, profile="release",
                   timestamp="2026-12-16T10:00:00Z"):
    return validate_record({
        "schema": 1, "kind": "performance-run", "metric": metric,
        "unit": unit, "direction": direction, "workload": workload,
        "revision": revision, "timestamp": timestamp,
        "environment": environment or {"system": "Linux",
                                       "machine": "x86_64"},
        "profile": profile, "values": values,
    })


def around(center, spread=0.2, count=12):
    return [center + spread * ((i % 5) - 2) / 2 for i in range(count)]


class RegressionTests(unittest.TestCase):
    def report(self, baseline_values, candidate_values, metric="startup.latency",
               unit="ms", direction="lower-is-better", **kwargs):
        records = [
            history_record(metric, unit, direction, "base", baseline_values),
            history_record(metric, unit, direction, "cand", candidate_values,
                           timestamp="2026-12-16T11:00:00Z"),
        ]
        report = regression_report(
            records, baseline_revision="base", candidate_revision="cand",
            **kwargs)
        self.assertEqual(len(report["entries"]), 1)
        return report["entries"][0]

    def test_latency_stable_noisy_improved_and_worse(self):
        stable = self.report(around(10), around(10.3))
        self.assertEqual(stable["classification"], "stable")
        self.assertFalse(stable["warning"])

        worse = self.report(around(10), around(13))
        self.assertEqual(worse["classification"], "regression")
        self.assertTrue(worse["warning"])
        self.assertAlmostEqual(worse["effect"]["relative_worsening"], 0.3, places=2)
        self.assertEqual(worse["baseline"]["samples"], 12)
        self.assertEqual(worse["candidate"]["samples"], 12)
        self.assertIn("MAD", worse["uncertainty"]["spread_measure"])
        self.assertIn("beyond", worse["reason"])

        improved = self.report(around(10), around(8))
        self.assertEqual(improved["classification"], "improved")
        self.assertFalse(improved["warning"])

        # Median up 30% but spread is enormous and only ~58% of samples
        # are worse than the baseline median: not a sustained regression.
        noisy = self.report(around(10),
                            [2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24])
        self.assertEqual(noisy["classification"], "inconclusive")
        self.assertFalse(noisy["warning"])

    def test_throughput_higher_is_better(self):
        metric, unit, direction = ("upload.throughput", "bytes_per_second",
                                   "higher-is-better")
        base = around(100_000_000, spread=2_000_000)
        stable = self.report(base, around(98_000_000, spread=2_000_000),
                             metric, unit, direction)
        self.assertEqual(stable["classification"], "stable")
        worse = self.report(base, around(80_000_000, spread=2_000_000),
                            metric, unit, direction)
        self.assertEqual(worse["classification"], "regression")
        self.assertTrue(worse["warning"])
        self.assertAlmostEqual(worse["effect"]["relative_worsening"], 0.2, places=2)
        improved = self.report(base, around(120_000_000, spread=2_000_000),
                               metric, unit, direction)
        self.assertEqual(improved["classification"], "improved")
        noisy = self.report(
            base, [20e6, 40e6, 60e6, 80e6, 100e6, 120e6, 140e6, 160e6,
                   180e6, 200e6, 220e6, 240e6], metric, unit, direction)
        self.assertNotEqual(noisy["classification"], "regression")
        self.assertFalse(noisy["warning"])

    def test_single_outlier_is_not_a_sustained_regression(self):
        candidate = around(10, count=11) + [1000.0]
        entry = self.report(around(10), candidate)
        self.assertEqual(entry["classification"], "stable")
        self.assertFalse(entry["warning"])
        # And a single fast outlier cannot fake an improvement either.
        candidate = around(10, count=11) + [0.01]
        entry = self.report(around(10), candidate)
        self.assertEqual(entry["classification"], "stable")

    def test_insufficient_evidence_too_few_samples(self):
        entry = self.report(around(10), around(20, count=5))
        self.assertEqual(entry["classification"], "insufficient-evidence")
        self.assertIn("at least 10 samples", entry["reason"])
        entry = self.report(around(10, count=3), around(20))
        self.assertEqual(entry["classification"], "insufficient-evidence")
        # Lowering the requirement makes the same data decidable.
        entry = self.report(around(10), around(20, count=5), min_samples=5)
        self.assertEqual(entry["classification"], "regression")

    def test_new_environment_has_no_baseline(self):
        records = [
            history_record("startup.latency", "ms", "lower-is-better",
                           "base", around(10)),
            history_record("startup.latency", "ms", "lower-is-better",
                           "cand", around(20),
                           environment={"system": "Darwin",
                                        "machine": "arm64"},
                           timestamp="2026-12-16T11:00:00Z"),
        ]
        report = regression_report(records, baseline_revision="base",
                                   candidate_revision="cand")
        self.assertEqual(len(report["entries"]), 1)
        entry = report["entries"][0]
        self.assertEqual(entry["classification"], "insufficient-evidence")
        self.assertEqual(entry["environment"], "Darwin/arm64")
        self.assertIn("new environment", entry["reason"])
        self.assertEqual(report["warnings"], 0)
        self.assertFalse(report["blocking"])

    def test_absolute_and_relative_tolerances_both_required(self):
        # +25% relative but only +0.5 ms: within the 1 ms absolute default.
        entry = self.report(around(2), around(2.5))
        self.assertEqual(entry["classification"], "stable")
        entry = self.report(around(2), around(2.5), absolute_tolerance=0.1)
        self.assertEqual(entry["classification"], "regression")
        # +5 ms absolute but only +5% relative: within the 10% default.
        entry = self.report(around(100), around(105))
        self.assertEqual(entry["classification"], "stable")
        entry = self.report(around(100), around(105),
                            relative_tolerance=0.01)
        self.assertEqual(entry["classification"], "regression")

    def test_all_available_metrics_registered_together(self):
        records = []
        for metric, unit, direction, base, cand in (
            ("startup.latency", "ms", "lower-is-better",
             around(10), around(13)),
            ("peak-memory.bytes", "bytes", "lower-is-better",
             around(4_000_000, spread=100_000),
             around(4_100_000, spread=100_000)),
            ("download.throughput", "bytes_per_second", "higher-is-better",
             around(70_000_000, spread=1_000_000),
             around(50_000_000, spread=1_000_000)),
            ("compilation.seconds", "s", "lower-is-better",
             around(90, spread=2), around(91, spread=2)),
        ):
            records.append(history_record(metric, unit, direction,
                                          "base", base))
            records.append(history_record(
                metric, unit, direction, "cand", cand,
                timestamp="2026-12-16T11:00:00Z"))
        report = regression_report(records, baseline_revision="base",
                                   candidate_revision="cand")
        by_metric = {e["metric"]: e["classification"]
                     for e in report["entries"]}
        self.assertEqual(by_metric, {
            "startup.latency": "regression",
            "peak-memory.bytes": "stable",
            "download.throughput": "regression",
            "compilation.seconds": "stable",
        })
        self.assertEqual(report["warnings"], 2)

    def test_runs_of_one_revision_are_pooled_with_run_ids(self):
        records = [
            history_record("startup.latency", "ms", "lower-is-better",
                           "base", around(10, count=6)),
            history_record("startup.latency", "ms", "lower-is-better",
                           "base", around(10.1, count=6),
                           timestamp="2026-12-16T10:30:00Z"),
            history_record("startup.latency", "ms", "lower-is-better",
                           "cand", around(13),
                           timestamp="2026-12-16T11:00:00Z"),
        ]
        # Distinct raw values give the two baseline runs distinct ids
        # once stored; here they are pooled by revision either way.
        report = regression_report(records, baseline_revision="base",
                                   candidate_revision="cand")
        entry = report["entries"][0]
        self.assertEqual(entry["baseline"]["samples"], 12)
        self.assertEqual(entry["baseline"]["runs"], 2)
        self.assertEqual(entry["classification"], "regression")

    def test_cli_warning_exits_zero_and_text_format(self):
        with tempfile.TemporaryDirectory() as tmp:
            history = History(Path(tmp) / "history")
            history.import_records([
                history_record("startup.latency", "ms", "lower-is-better",
                               "base", around(10)),
                history_record("startup.latency", "ms", "lower-is-better",
                               "cand", around(13),
                               timestamp="2026-12-16T11:00:00Z"),
            ])
            for fmt in ("json", "text"):
                proc = subprocess.run(
                    [sys.executable, str(SCRIPT), "regressions",
                     "--history", str(history.root),
                     "--baseline-revision", "base",
                     "--candidate-revision", "cand",
                     "--format", fmt],
                    stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                    text=True)
                # Non-blocking: warnings never fail ordinary CI.
                self.assertEqual(proc.returncode, 0, proc.stderr)
                self.assertIn("regression", proc.stdout)
                if fmt == "json":
                    report = json.loads(proc.stdout)
                    self.assertEqual(report["warnings"], 1)
                    self.assertFalse(report["blocking"])
                else:
                    self.assertIn("WARNING", proc.stdout)
                    self.assertIn("non-blocking", proc.stdout)
            # Invalid tolerances are a usage error, not a warning.
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "regressions",
                 "--history", str(history.root),
                 "--baseline-revision", "base",
                 "--candidate-revision", "cand",
                 "--relative-tolerance", "-1"],
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            self.assertEqual(proc.returncode, 1)
            for path in Path(tmp).rglob("runs/*.json"):
                path.chmod(0o644)

if __name__ == "__main__":
    unittest.main()
