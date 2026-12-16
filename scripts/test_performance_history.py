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


if __name__ == "__main__":
    unittest.main()
