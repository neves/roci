#!/usr/bin/env python3
"""Tests for compatibility_report.py; run: python3 -m unittest discover -s scripts -p 'test_*.py'"""

import copy
import unittest

from compatibility_report import (
    ReportError,
    anchor,
    ci_summary,
    compare_reports,
    percent,
    render_markdown,
    service_summary,
    validate_report,
)


def entry(key, kind, classification, cases=()):
    return {
        "key": key,
        "kind": kind,
        "classification": classification,
        "cases": [
            {"id": case_id, "outcome": "full", "failure": None} for case_id in cases
        ],
    }


def fixture(status="passed"):
    entries = [
        # Two cases for one command: counted once as a leaf.
        entry("alpha thing get", "leaf", "verified", ["a1", "a2"]),
        entry("alpha thing list", "leaf", "request-only", ["a3"]),
        entry("beta only get", "leaf", "verified", ["b1"]),
        # Service with no cases at all: still appears.
        entry("gamma absent get", "leaf", "missing"),
        entry("gamma absent list", "leaf", "missing"),
        entry("delta err get", "error-only", "error-only", ["d1"]),
        entry("--help", "engine", "engine", ["h1"]),
    ]
    return {
        "schema_version": 1,
        "status": status,
        "reference": {"oci_cli": "3.98.0", "sdk": "2.194.0", "python": "3.12"},
        "tested_revision": "abc123",
        "totals": {
            "pinned_leaves": 6,
            "verified": 2,
            "request_only": 1,
            "error_only": 1,
            "untested": 0,
            "missing": 2,
            "failed": 0,
            "engine_features": 1,
            "cases": 6,
            "cases_passed": 6,
            "cases_failed": 0,
        },
        "entries": entries,
    }


class ServiceSummaryTest(unittest.TestCase):
    def test_aggregates_once_per_leaf_and_keeps_empty_service(self):
        summary = service_summary(fixture())
        self.assertTrue(summary["complete"])
        rows = {row["service"]: row for row in summary["services"]}
        self.assertEqual(list(rows), ["alpha", "beta", "delta", "gamma"])
        self.assertEqual(rows["alpha"]["total"], 2)
        self.assertEqual(rows["alpha"]["verified"], 1)
        self.assertEqual(rows["alpha"]["partial"], 1)
        self.assertEqual(rows["alpha"]["verified_percent"], 50.0)
        self.assertEqual(rows["beta"]["verified_percent"], 100.0)
        self.assertEqual(rows["gamma"]["total"], 2)
        self.assertEqual(rows["gamma"]["missing"], 2)
        self.assertEqual(rows["gamma"]["verified_percent"], 0.0)
        self.assertEqual(rows["delta"]["partial"], 1)
        total = sum(row["total"] for row in summary["services"])
        self.assertEqual(total, fixture()["totals"]["pinned_leaves"])

    def test_partial_run_is_never_complete(self):
        for status in ("failed", "incomplete"):
            summary = service_summary(fixture(status=status))
            self.assertFalse(summary["complete"])
            self.assertEqual(summary["status"], status)

    def test_rejects_duplicate_and_unknown_identities(self):
        report = fixture()
        report["entries"].append(copy.deepcopy(report["entries"][0]))
        with self.assertRaises(ReportError):
            validate_report(report)
        report = fixture()
        report["entries"][0]["classification"] = "supported-ish"
        with self.assertRaises(ReportError):
            validate_report(report)
        report = fixture()
        report["schema_version"] = 99
        with self.assertRaises(ReportError):
            validate_report(report)

    def test_failed_engine_entry_is_valid(self):
        report = fixture(status="failed")
        report["entries"][-1]["classification"] = "failed"
        report["totals"]["engine_features"] = 0
        # Leaf failed total excludes the failed engine feature.
        validate_report(report)

    def test_rejects_unreconciled_totals(self):
        report = fixture()
        report["totals"]["verified"] = 3
        with self.assertRaises(ReportError):
            validate_report(report)
        report = fixture()
        report["totals"]["pinned_leaves"] = 7
        with self.assertRaises(ReportError):
            validate_report(report)

    def test_percent_rounding_half_up_one_decimal(self):
        self.assertEqual(percent(1, 8), 12.5)
        self.assertEqual(percent(2, 3), 66.7)
        self.assertEqual(percent(1, 16), 6.3)  # 6.25 -> 6.3 half-up
        self.assertEqual(percent(0, 0), 0.0)


class MarkdownTest(unittest.TestCase):
    def test_deterministic_bytes_links_and_totals(self):
        first = render_markdown(fixture())
        second = render_markdown(fixture())
        self.assertEqual(first.encode(), second.encode())
        self.assertIn("abc123", first)
        self.assertIn("3.98.0", first)
        self.assertIn("| Pinned leaves | 6 |", first)
        # Service with no gaps is listed without a gap link.
        self.assertIn("| beta | 1 |", first)
        self.assertNotIn("[beta]", first)
        # Every in-document link resolves to a heading anchor.
        import re

        headings = {
            anchor(line.lstrip("# ").strip())
            for line in first.splitlines()
            if line.startswith("#")
        }
        for target in re.findall(r"\]\(#([^)]+)\)", first):
            self.assertIn(target, headings)
        self.assertIn("gamma absent get", first)
        self.assertIn("known differences", first)

    def test_incomplete_and_unsupported_schema(self):
        text = render_markdown(fixture(status="incomplete"))
        self.assertIn("Status: incomplete", text)
        self.assertIn("not evidence of verified compatibility", text)
        report = fixture()
        report["schema_version"] = 2
        with self.assertRaises(ReportError):
            validate_report(report)

    def test_escapes_markdown_sensitive_names(self):
        report = fixture()
        report["entries"][3]["key"] = "gamma a|b [x] get"
        text = render_markdown(report)
        self.assertIn(r"gamma a\|b \[x\] get", text)


class CiSummaryTest(unittest.TestCase):
    def test_missing_malformed_and_passed(self):
        import json
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as directory:
            text = ci_summary(directory)
            self.assertIn("No compatibility report was produced", text)
            Path(directory, "parity-report.json").write_text("{bad")
            self.assertIn("unusable", ci_summary(directory))
            Path(directory, "parity-report.json").write_text(json.dumps(fixture()))
            text = ci_summary(directory)
            self.assertIn("passed", text)
            self.assertIn("2 verified", text)


class CompareTest(unittest.TestCase):
    def candidate(self, mutate):
        import copy

        report = copy.deepcopy(fixture())
        mutate(report)
        return report

    def test_removed_verified_case_fails(self):
        def mutate(report):
            report["entries"][0]["cases"] = report["entries"][0]["cases"][1:]
            report["totals"]["cases"] -= 1
            report["totals"]["cases_passed"] -= 1

        regressions, _ = compare_reports(fixture(), self.candidate(mutate))
        self.assertTrue(any("case a1 removed" in r for r in regressions))

    def test_downgrade_to_request_only_fails_despite_gain_elsewhere(self):
        def mutate(report):
            report["entries"][0]["classification"] = "request-only"
            report["entries"][3]["classification"] = "verified"
            report["entries"][3]["cases"] = [
                {"id": "g1", "outcome": "full", "failure": None}
            ]
            report["totals"].update(
                verified=2, request_only=2, missing=1, cases=7, cases_passed=7
            )

        regressions, improvements = compare_reports(fixture(), self.candidate(mutate))
        self.assertTrue(any("downgrade verified -> request-only" in r for r in regressions))
        self.assertTrue(improvements)

    def test_unchanged_and_improved_pass(self):
        regressions, _ = compare_reports(fixture(), fixture())
        self.assertEqual(regressions, [])

        def mutate(report):
            report["entries"][3]["classification"] = "verified"
            report["entries"][3]["cases"] = [
                {"id": "g1", "outcome": "full", "failure": None}
            ]
            report["totals"].update(verified=3, missing=1, cases=7, cases_passed=7)

        regressions, improvements = compare_reports(fixture(), self.candidate(mutate))
        self.assertEqual(regressions, [])
        self.assertTrue(improvements)

    def test_incomplete_baseline_and_reference_mismatch_rejected(self):
        with self.assertRaises(ReportError):
            compare_reports(fixture(status="incomplete"), fixture())
        with self.assertRaises(ReportError):
            compare_reports(fixture(status="failed"), fixture())

        def mutate(report):
            report["reference"] = {"oci_cli": "3.99.0", "sdk": "2.195.0", "python": "3.12"}

        with self.assertRaises(ReportError):
            compare_reports(fixture(), self.candidate(mutate))

    def test_inventory_change_requires_explicit_review(self):
        def mutate(report):
            report["entries"] = report["entries"][:-2] + report["entries"][-1:]
            report["totals"].update(pinned_leaves=5, missing=1)

        candidate = self.candidate(mutate)
        with self.assertRaises(ReportError):
            compare_reports(fixture(), candidate)
        regressions, _ = compare_reports(
            fixture(), candidate, allow_inventory_change=True
        )
        self.assertTrue(any("entry removed" in r for r in regressions))


if __name__ == "__main__":
    unittest.main()
