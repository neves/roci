#!/usr/bin/env python3
import unittest

from ci_timing import eligible, run_metrics, summarize


def record(run_id=1, attempt=1, conclusion="success", macos_start="2026-01-01T00:00:10Z"):
    job = lambda name, start, end: {
        "name": name, "conclusion": "success", "started_at": start,
        "completed_at": end, "labels": [],
        "steps": [{"name": "Run Swatinem/rust-cache@v2", "conclusion": "success",
                   "started_at": start, "completed_at": start}],
    }
    return {
        "run_id": run_id, "attempt": attempt, "head_sha": "abcdef123456",
        "conclusion": conclusion, "created_at": "2026-01-01T00:00:00Z",
        "jobs": [
            job("linux", "2026-01-01T00:00:05Z", "2026-01-01T00:10:05Z"),
            job("platform-smoke (macos-15)", macos_start, "2026-01-01T00:12:10Z"),
        ],
    }


class CiTimingTests(unittest.TestCase):
    def test_overlapping_jobs_wall_vs_runner_minutes(self):
        metrics = run_metrics(record())
        self.assertEqual(metrics["queue_delay_s"], 5)
        self.assertEqual(metrics["wall_s"], 730)
        # Summed runner time (600 + 720 s) exceeds parallel wall time.
        self.assertEqual(metrics["runner_minutes"], 22.0)
        self.assertEqual(metrics["critical_job"], "platform-smoke (macos-15)")

    def test_delayed_runner_extends_wall_not_queue(self):
        metrics = run_metrics(record(macos_start="2026-01-01T00:09:00Z"))
        self.assertEqual(metrics["queue_delay_s"], 5)
        self.assertEqual(metrics["wall_s"], 730)

    def test_cancelled_retry_and_missing_steps_excluded(self):
        cancelled = record(2, conclusion="cancelled")
        retry = record(3, attempt=2)
        missing = record(4)
        missing["jobs"][0]["steps"] = []
        summary = summarize([record(), cancelled, retry, missing])
        self.assertEqual(summary["groups"]["rust-cache"]["runs"], 1)
        self.assertEqual([e["run_id"] for e in summary["excluded"]], [2, 3, 4])
        self.assertFalse(eligible(cancelled))
        self.assertFalse(eligible(retry))
        self.assertFalse(eligible(missing))


if __name__ == "__main__":
    unittest.main()
