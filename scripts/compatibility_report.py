#!/usr/bin/env python3
"""Summarize, render and compare machine-readable parity reports.

Input is the schema-version-1 JSON written by the parity manifest test
when ROCI_PARITY_REPORT is set (see docs/compatibility.md). This tool
never reruns tests; it only reads saved reports.
"""

import argparse
import json
import re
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
        if entry["kind"] == "engine" and entry["classification"] in {
            "verified",
            "missing",
            "error-only",
        }:
            raise ReportError(f"engine entry {key!r} misclassified")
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
        actual = sum(
            1
            for e in entries
            if e["classification"] == classification
            and (classification == "engine" or e["kind"] != "engine")
        )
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



def escape_markdown(text):
    return re.sub(r"([\\`*_\[\]|])", r"\\\1", str(text))


def anchor(heading):
    slug = re.sub(r"[^a-z0-9]+", "-", heading.lower()).strip("-")
    return slug


GAP_CLASSIFICATIONS = ("failed", "missing", "untested", "request-only", "error-only")


def render_markdown(report, known_differences="docs/compatibility.md#known-differences"):
    """Render a saved report deterministically: sorted rows, report
    metadata only, no clock. Generated output stays separate from the
    manually maintained known-differences explanation, which is linked.
    """
    summary = service_summary(report)
    totals = report["totals"]
    reference = report.get("reference") or {}
    lines = ["# Compatibility report", ""]
    if report["status"] != "passed":
        lines += [
            f"> **Status: {report['status']}.** This report is not evidence of "
            "verified compatibility; missing or failed evidence is listed below.",
            "",
        ]
    else:
        lines += ["> **Status: passed.**", ""]
    lines += [
        f"- Tested revision: `{report.get('tested_revision') or 'unknown'}`",
        f"- Reference: Oracle OCI CLI {reference.get('oci_cli', 'unknown')} "
        f"(SDK {reference.get('sdk', 'unknown')}, Python "
        f"{reference.get('python', 'unknown')})",
        f"- Reviewed known differences: [compatibility notes]({known_differences})",
        "",
        "## Totals",
        "",
        "| Result | Leaves |",
        "| --- | ---: |",
        f"| Pinned leaves | {totals['pinned_leaves']} |",
        f"| Verified | {totals['verified']} |",
        f"| Request-only | {totals['request_only']} |",
        f"| Error-only | {totals['error_only']} |",
        f"| Untested | {totals['untested']} |",
        f"| Missing | {totals['missing']} |",
        f"| Failed | {totals['failed']} |",
        f"| Engine features | {totals['engine_features']} |",
        f"| Cases passed | {totals['cases_passed']} of {totals['cases']} |",
        "",
        "Verified counts leaves with at least one full recorded case; it does "
        "not imply every option of a command is supported.",
        "",
        "## Services",
        "",
        "| Service | Verified | Partial | Untested | Missing | Failed | Total | Verified % |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    gaps = {}
    for entry in report["entries"]:
        if entry["kind"] == "engine":
            continue
        if entry["classification"] in GAP_CLASSIFICATIONS:
            service = entry["key"].split(" ", 1)[0]
            gaps.setdefault(service, []).append(entry)
    for row in summary["services"]:
        service = row["service"]
        name = escape_markdown(service)
        if service in gaps:
            name = f"[{name}](#{anchor('gaps-' + service)})"
        lines.append(
            f"| {name} | {row['verified']} | {row['partial']} | {row['untested']} "
            f"| {row['missing']} | {row['failed']} | {row['total']} "
            f"| {row['verified_percent']:.1f} |"
        )
    lines += ["", "## Gaps by service", ""]
    if not gaps:
        lines += ["No outstanding gaps.", ""]
    for service in sorted(gaps):
        lines += [f"### Gaps: {escape_markdown(service)}", ""]
        for entry in sorted(gaps[service], key=lambda e: e["key"]):
            lines.append(
                f"- `{escape_markdown(entry['key'])}` — {entry['classification']}"
            )
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def ci_summary(directory):
    """Short job-summary Markdown. A missing or malformed report is a
    visible diagnostic, never a reused older file, and this function
    does not mask the original replay failure (callers keep its status).
    """
    import os

    path = os.path.join(directory, "parity-report.json")
    if not os.path.isfile(path):
        return (
            "## Compatibility\n\n"
            "> **No compatibility report was produced.** The replay may have "
            "failed before reporting; see the job log.\n"
        )
    try:
        report = load_report(path)
    except ReportError as error:
        return f"## Compatibility\n\n> **Compatibility report unusable:** {error}\n"
    totals = report["totals"]
    return (
        "## Compatibility\n\n"
        f"Status **{report['status']}** at `{report.get('tested_revision') or 'unknown'}`: "
        f"{totals['verified']} verified, {totals['request_only']} request-only, "
        f"{totals['error_only']} error-only, {totals['missing']} missing, "
        f"{totals['failed']} failed of {totals['pinned_leaves']} pinned leaves; "
        f"{totals['cases_passed']}/{totals['cases']} cases passed. "
        "Download the compatibility artifact for JSON and Markdown detail.\n"
    )


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    summary = sub.add_parser("summary", help="service-level summary as JSON")
    summary.add_argument("report")
    summary.add_argument("-o", "--output")
    markdown = sub.add_parser("markdown", help="compatibility report as Markdown")
    markdown.add_argument("report")
    markdown.add_argument("-o", "--output")
    markdown.add_argument(
        "--known-differences",
        default="docs/compatibility.md#known-differences",
        help="link target for reviewed known differences",
    )
    ci = sub.add_parser("ci-summary", help="short CI job summary for a report directory")
    ci.add_argument("directory")
    args = parser.parse_args(argv)
    if args.command == "ci-summary":
        sys.stdout.write(ci_summary(args.directory))
        return 0
    try:
        report = load_report(args.report)
        if args.command == "markdown":
            text = render_markdown(report, args.known_differences)
            if args.output:
                with open(args.output, "w", encoding="utf-8") as handle:
                    handle.write(text)
            else:
                sys.stdout.write(text)
            return 0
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
