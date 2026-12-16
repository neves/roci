#!/usr/bin/env python3
"""Summarize, render and compare machine-readable parity reports.

Input is the schema-version-1 JSON written by the parity manifest test
when ROCI_PARITY_REPORT is set (see docs/compatibility.md). This tool
never reruns tests; it only reads saved reports.
"""

import argparse
import json
import sys
from decimal import Decimal, ROUND_HALF_UP

SCHEMA_VERSION = 1
CLASSIFICATIONS = {
    "verified",
    "request-only",
    "error-only",
    "untested",
    "failed",
    "missing",
    "engine",
}
KINDS = {"leaf", "engine", "error-only"}
# Partial evidence: some recorded behavior matched, but not a full
# verified response. A single verified case never implies every option
# of a command is supported; percentages count leaves, not options.
PARTIAL = {"request-only", "error-only"}


class ReportError(ValueError):
    pass


def load_report(path):
    try:
        with open(path, encoding="utf-8") as handle:
            report = json.load(handle)
    except OSError as error:
        raise ReportError(f"cannot read report {path}: {error}") from error
    except json.JSONDecodeError as error:
        raise ReportError(f"malformed report {path}: {error}") from error
    validate_report(report)
    return report


def validate_report(report):
    if not isinstance(report, dict):
        raise ReportError("report is not a JSON object")
    if report.get("schema_version") != SCHEMA_VERSION:
        raise ReportError(
            f"unsupported schema_version {report.get('schema_version')!r}"
        )
    if report.get("status") not in {"passed", "failed", "incomplete"}:
        raise ReportError(f"unknown status {report.get('status')!r}")
    entries = report.get("entries")
    if not isinstance(entries, list):
        raise ReportError("report entries missing")
    seen = set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise ReportError("entry is not an object")
        key = entry.get("key")
        if not isinstance(key, str) or not key:
            raise ReportError("entry without a key")
        if key in seen:
            raise ReportError(f"duplicate entry identity {key!r}")
        seen.add(key)
        if entry.get("kind") not in KINDS:
            raise ReportError(f"unknown kind for {key!r}: {entry.get('kind')!r}")
        if entry.get("classification") not in CLASSIFICATIONS:
            raise ReportError(
                f"unknown classification for {key!r}: "
                f"{entry.get('classification')!r}"
            )
        if entry["kind"] == "engine" and entry["classification"] != "engine":
            raise ReportError(f"engine entry {key!r} is not classified engine")
        if entry["kind"] != "engine" and entry["classification"] == "engine":
            raise ReportError(f"leaf entry {key!r} classified as engine")
        cases = entry.get("cases")
        if not isinstance(cases, list):
            raise ReportError(f"cases missing for {key!r}")
        case_ids = [case.get("id") for case in cases if isinstance(case, dict)]
        if len(case_ids) != len(cases) or len(set(case_ids)) != len(case_ids):
            raise ReportError(f"duplicate or malformed cases for {key!r}")
    totals = report.get("totals")
    if not isinstance(totals, dict):
        raise ReportError("report totals missing")
    leaves = [e for e in entries if e["kind"] != "engine"]
    if totals.get("pinned_leaves") != len(leaves):
        raise ReportError(
            "totals.pinned_leaves does not reconcile with leaf entries: "
            f"{totals.get('pinned_leaves')} != {len(leaves)}"
        )
    for field, classification in [
        ("verified", "verified"),
        ("request_only", "request-only"),
        ("error_only", "error-only"),
        ("untested", "untested"),
        ("missing", "missing"),
        ("failed", "failed"),
        ("engine_features", "engine"),
    ]:
        actual = sum(1 for e in entries if e["classification"] == classification)
        if totals.get(field) != actual:
            raise ReportError(
                f"totals.{field} does not reconcile: {totals.get(field)} != {actual}"
            )
    case_count = sum(len(e["cases"]) for e in entries)
    if totals.get("cases") != case_count:
        raise ReportError(
            f"totals.cases does not reconcile: {totals.get('cases')} != {case_count}"
        )


def percent(numerator, denominator):
    """Percentage with one decimal, rounded half-up; 0.0 for empty."""
    if denominator == 0:
        return 0.0
    value = (Decimal(numerator) * 100 / Decimal(denominator)).quantize(
        Decimal("0.1"), rounding=ROUND_HALF_UP
    )
    return float(value)


def service_summary(report):
    """Aggregate once per leaf by top-level service (first key token).

    Denominator is the pinned leaf count for the service. Engine keys
    and individual case totals stay outside command percentages.
    Services whose leaves are all missing still appear.
    """
    services = {}
    for entry in report["entries"]:
        if entry["kind"] == "engine":
            continue
        service = entry["key"].split(" ", 1)[0]
        bucket = services.setdefault(
            service,
            {
                "service": service,
                "total": 0,
                "verified": 0,
                "partial": 0,
                "untested": 0,
                "missing": 0,
                "failed": 0,
            },
        )
        bucket["total"] += 1
        classification = entry["classification"]
        if classification in PARTIAL:
            bucket["partial"] += 1
        else:
            bucket[classification] += 1
    rows = []
    for service in sorted(services):
        bucket = services[service]
        accounted = (
            bucket["verified"]
            + bucket["partial"]
            + bucket["untested"]
            + bucket["missing"]
            + bucket["failed"]
        )
        if accounted != bucket["total"]:
            raise ReportError(f"service {service} totals do not reconcile")
        bucket["verified_percent"] = percent(bucket["verified"], bucket["total"])
        rows.append(bucket)
    return {
        "schema_version": SCHEMA_VERSION,
        "status": report["status"],
        # A partial or failed run is never reported as complete.
        "complete": report["status"] == "passed",
        "reference": report.get("reference"),
        "tested_revision": report.get("tested_revision"),
        "totals": report["totals"],
        "services": rows,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    summary = sub.add_parser("summary", help="service-level summary as JSON")
    summary.add_argument("report")
    summary.add_argument("-o", "--output")
    args = parser.parse_args(argv)
    try:
        report = load_report(args.report)
        result = service_summary(report)
    except ReportError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    text = json.dumps(result, indent=2) + "\n"
    if args.output:
        with open(args.output, "w", encoding="utf-8") as handle:
            handle.write(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
