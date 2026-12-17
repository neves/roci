#!/usr/bin/env python3
"""Summarize, render, compare and inventory gaps in parity reports.

Input is the schema-version-1 JSON written by the parity manifest test
when ROCI_PARITY_REPORT is set (see docs/compatibility.md). This tool
never reruns tests; it only reads saved reports and repository data.
"""

import argparse
import csv
import hashlib
import io
import json
import os
import re
import sys
from decimal import Decimal, ROUND_HALF_UP
from functools import lru_cache

from reference_versions import load_reference_versions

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



# --- Compatibility snapshot (ticket 77) --------------------------------
# Compact per-leaf classifications committed as data/compatibility-
# snapshot.txt and embedded in the CLI, so `roci compatibility` works
# offline with no runtime file and building the CLI never runs the
# binary or needs a current report. Generation is this explicit,
# reviewed step from a complete passed report plus the pinned
# inventory; stale or mismatched input is rejected before writing.
SNAPSHOT_VERSION = 1
SNAPSHOT_CODES = {
    "verified": "v",
    # Partial: request-side behavior matched, no verified response.
    "request-only": "p",
    "error-only": "e",
    "untested": "u",
    "missing": "m",
}


def build_snapshot(report, inventory, expected_revision=None, reference=None):
    """Render the compact snapshot for `inventory` (ordered leaf paths).

    Rejects incomplete/failed reports, a reference that is not the
    pinned one, a missing or unexpected tested revision (stale
    input), failed leaves, and any inventory/report mismatch.
    """
    validate_report(report)
    if report["status"] != "passed":
        raise ReportError(
            f"snapshot requires a complete passed report, got "
            f"{report['status']!r}; refusing stale or partial input"
        )
    pinned = reference if reference is not None else _reference_defaults()
    if report.get("reference") != pinned:
        raise ReportError(
            f"report reference {report.get('reference')} does not match "
            f"the pinned reference {pinned}; refusing mismatched input"
        )
    revision = report.get("tested_revision")
    if not revision:
        raise ReportError(
            "report has no tested_revision; refusing unidentified input"
        )
    if expected_revision is not None and revision != expected_revision:
        raise ReportError(
            f"report tested_revision {revision!r} does not match "
            f"expected {expected_revision!r}; refusing stale input"
        )
    if list(inventory) != sorted(inventory) or len(set(inventory)) != len(
        inventory
    ):
        raise ReportError("inventory is not a sorted list of unique leaves")
    leaves = {
        entry["key"]: entry["classification"]
        for entry in report["entries"]
        if entry["kind"] != "engine"
    }
    if set(leaves) != set(inventory):
        only_report = sorted(set(leaves) - set(inventory))[:3]
        only_inventory = sorted(set(inventory) - set(leaves))[:3]
        raise ReportError(
            "report leaves do not match the pinned inventory "
            f"({len(leaves)} report vs {len(inventory)} inventory; "
            f"only in report: {only_report}; "
            f"only in inventory: {only_inventory}); "
            "refusing mismatched input"
        )
    failed = [key for key, value in leaves.items() if value == "failed"]
    if failed:
        raise ReportError(
            f"report contains failed leaves {sorted(failed)[:3]}; "
            "refusing incomplete input"
        )
    codes = "".join(SNAPSHOT_CODES[leaves[path]] for path in inventory)
    counts = {
        name: codes.count(code) for name, code in SNAPSHOT_CODES.items()
    }
    lines = [
        "# roci compatibility snapshot; generated by "
        "scripts/compatibility_report.py snapshot; do not edit",
        "# codes, in data/commands.txt order: v=verified "
        "p=partial (request-only) e=error-only u=untested m=missing",
        f"snapshot-version: {SNAPSHOT_VERSION}",
        f"reference-oci-cli: {pinned['oci_cli']}",
        f"reference-sdk: {pinned['sdk']}",
        f"reference-python: {pinned['python']}",
        f"tested-revision: {revision}",
        f"pinned-leaves: {len(inventory)}",
        f"verified: {counts['verified']}",
        f"partial: {counts['request-only']}",
        f"error-only: {counts['error-only']}",
        f"untested: {counts['untested']}",
        f"missing: {counts['missing']}",
        "classifications:",
    ]
    lines.extend(
        codes[start:start + 100] for start in range(0, len(codes), 100)
    )
    return "\n".join(lines) + "\n"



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



# Capability rank per leaf. Allowed transitions keep or raise rank;
# any drop is a regression, classified by what was lost. Gains
# elsewhere never offset a loss.
RANK = {
    "failed": 0,
    "missing": 1,
    "untested": 1,
    "request-only": 2,
    "error-only": 2,
    "verified": 3,
    "engine": 3,
}


def compare_reports(baseline, candidate, allow_inventory_change=False):
    """Return (regressions, improvements) as sorted strings.

    Raises ReportError for incompatible or incomplete inputs. The
    baseline is never modified.
    """
    if baseline["status"] != "passed":
        raise ReportError(
            f"baseline is not complete (status {baseline['status']}); "
            "only a passed report can be an accepted baseline"
        )
    if candidate["status"] == "incomplete":
        raise ReportError("candidate report is incomplete")
    if baseline.get("reference") != candidate.get("reference"):
        raise ReportError(
            "reference mismatch: "
            f"{baseline.get('reference')} != {candidate.get('reference')}"
        )
    base = {e["key"]: e for e in baseline["entries"]}
    cand = {e["key"]: e for e in candidate["entries"]}
    if not allow_inventory_change and (
        baseline["totals"]["pinned_leaves"] != candidate["totals"]["pinned_leaves"]
        or set(base) != set(cand)
    ):
        raise ReportError(
            "inventory changed between baseline and candidate; "
            "review deliberately and rerun with --allow-inventory-change"
        )
    regressions = []
    improvements = []
    for key in sorted(base):
        before = base[key]
        after = cand.get(key)
        if after is None:
            regressions.append(f"{key}: entry removed (was {before['classification']})")
            continue
        if before["kind"] != after["kind"]:
            regressions.append(
                f"{key}: kind changed {before['kind']} -> {after['kind']}"
            )
            continue
        before_cases = {c["id"] for c in before["cases"]}
        after_cases = {c["id"] for c in after["cases"]}
        for case_id in sorted(before_cases - after_cases):
            regressions.append(f"{key}: case {case_id} removed")
        for case in after["cases"]:
            if case["outcome"] == "failed" and case["id"] in before_cases:
                regressions.append(f"{key}: case {case['id']} now fails")
        drop = RANK[before["classification"]] - RANK[after["classification"]]
        if drop > 0:
            if after["classification"] == "failed":
                kind = "failing"
            elif after["classification"] in {"missing", "untested"}:
                kind = "missing coverage"
            else:
                kind = "downgrade"
            regressions.append(
                f"{key}: {kind} {before['classification']} -> "
                f"{after['classification']}"
            )
        elif drop < 0:
            improvements.append(
                f"{key}: {before['classification']} -> {after['classification']}"
            )
    for key in sorted(set(cand) - set(base)):
        improvements.append(f"{key}: new entry ({cand[key]['classification']})")
    return sorted(set(regressions)), sorted(set(improvements))


# --- Gap inventory (ticket 18) -------------------------------------------
# Join every non-verified leaf (missing, untested, partial, failed) to
# its inventory cause, custom route / custom queue evidence and known
# differences. A missing manifest entry means unverified, not
# unimplemented: implementation is only claimed where a known
# difference documents it. Verified leaves appear only as distinct
# option records backed by a documented unsupported option.

GAP_SCHEMA_VERSION = 1
TAG_ORDER = [
    "read-only",
    "mutation",
    "prompt",
    "local-effect",
    "shared-implementation",
    "multi-client",
]
READ_ACTIONS = {
    "get", "list", "head", "describe", "read", "show", "validate",
    "diagnose", "download", "export", "view", "find", "bulk-download",
}
# Action names whose effect cannot be settled from the name alone;
# corroborating verb/delegate evidence clears the review flag.
AMBIGUOUS_ACTIONS = {
    "invoke", "action", "authenticate", "refresh", "generate", "sign",
    "stream", "export", "setup", "bootstrap", "config", "keys",
    "autocomplete",
}
MUTATION_ACTIONS = {
    "create", "update", "delete", "patch", "put", "upload", "attach",
    "detach", "change", "launch", "action", "execute", "backup",
    "restore", "abort", "sync", "assign", "unassign", "remove",
    "cancel", "start", "stop", "terminate", "import", "connect",
    "upgrade", "copy", "invoke", "generate", "sign", "refresh",
    "add", "set", "resume", "repair", "request",
    "authenticate", "bulk-delete", "bulk-upload", "bulk-delete-versions",
}
LOCAL_ACTIONS = {
    "download", "upload", "sync", "export", "import", "bulk-download",
    "bulk-upload", "create-kubeconfig", "restore-from-file", "resume-put",
}
LOCAL_SERVICES = {"setup", "session", "profile"}
UNSUPPORTED_RE = re.compile(r"status 3|not implemented|unsupported", re.I)


def _read_text(path, label):
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.read()
    except OSError as error:
        raise ReportError(f"cannot read {label} {path}: {error}") from error


def parse_inventory(text):
    """data/inventory.tsv -> {command: row}; duplicates are an error."""
    rows = {}
    reader = csv.DictReader(io.StringIO(text), delimiter="\t")
    if not reader.fieldnames or reader.fieldnames[0] != "command":
        raise ReportError("inventory is missing its command header")
    for row in reader:
        command = (row.get("command") or "").strip()
        if not command:
            continue
        if command in rows:
            raise ReportError(f"duplicate inventory entry {command!r}")
        rows[command] = {key: (value or "") for key, value in row.items()}
    return rows


def parse_custom_routes(text):
    """data/custom-routes.txt -> set of routed canonical paths."""
    routes = set()
    for line in text.splitlines():
        route = line.strip()
        if not route:
            continue
        if route in routes:
            raise ReportError(f"duplicate custom route {route!r}")
        routes.add(route)
    return routes


def parse_custom_queue(text):
    """data/custom.tsv -> {command: {behavior, group_size, delegates}}.

    The queue groups outstanding custom callbacks by the generated
    commands they delegate to; presence is evidence about shape, not
    proof a command is unimplemented (local commands also appear).
    """
    queue = {}
    reader = csv.DictReader(io.StringIO(text), delimiter="\t")
    for row in reader:
        command = (row.get("command") or "").strip()
        if not command:
            continue
        if command in queue:
            raise ReportError(f"duplicate custom queue entry {command!r}")
        try:
            delegates = json.loads(row.get("delegates") or "[]")
            group_size = int(row.get("count") or 0)
        except (ValueError, json.JSONDecodeError) as error:
            raise ReportError(
                f"malformed custom queue entry {command!r}: {error}"
            ) from error
        parsed = []
        for delegate in delegates:
            if not isinstance(delegate, list) or len(delegate) != 6:
                raise ReportError(
                    f"malformed delegate for {command!r}: {delegate!r}"
                )
            parsed.append(
                dict(
                    zip(
                        ["callback", "spec", "client", "operation", "verb", "response"],
                        delegate,
                    )
                )
            )
        queue[command] = {
            "behavior": row.get("behavior") or "",
            "behavior_group_size": group_size,
            "delegates": parsed,
        }
    return queue


def parse_known_differences(text):
    """Rows of the '## Known differences' table in compatibility.md."""
    rows = []
    in_section = False
    for line in text.splitlines():
        if line.startswith("## "):
            in_section = line.strip().lower() == "## known differences"
            continue
        if not in_section or not line.startswith("|"):
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if (
            len(cells) != 2
            or cells[0] in {"Area", "---"}
            or set(cells[1]) <= {"-", " "}
        ):
            continue
        rows.append(
            {
                "area": cells[0],
                "behavior": cells[1],
                "spans": re.findall(r"`([^`]+)`", cells[1]),
            }
        )
    return rows


def _action_token(command):
    tokens = command.split()
    action = tokens[-1] if tokens else ""
    # Trailing qualifiers: 'execute-sql async/sync', 'create default'.
    # ('os object sync' keeps sync as its action.)
    if len(tokens) > 1 and (
        action in {"async", "default"}
        or (action == "sync" and tokens[-2].startswith("execute"))
    ):
        action = tokens[-2]
    return action


def _classify(command, inventory_row, queue_row, custom_route, option=None):
    """Evidence-based tags; name-only inference is marked for review."""
    tags, evidence, uncertain = set(), [], []
    action = _action_token(command)
    head = action.split("-", 1)[0]
    verbs = []
    if inventory_row and inventory_row.get("verb"):
        verbs.append(
            ("inventory", inventory_row["verb"], inventory_row.get("operation", ""))
        )
    if queue_row:
        for delegate in queue_row["delegates"]:
            if delegate["verb"]:
                verbs.append(("delegate", delegate["verb"], delegate["operation"]))
    behavior = queue_row["behavior"] if queue_row else ""
    actions = set()
    if ":" in behavior:
        actions = {a for a in behavior.split(":", 1)[1].split(",") if a}

    name_read = action in READ_ACTIONS or head in READ_ACTIONS
    name_mutation = action in MUTATION_ACTIONS or head in MUTATION_ACTIONS
    verb_read = any(verb in {"GET", "HEAD"} for _, verb, _ in verbs)
    verb_mutation = any(
        verb in {"POST", "PUT", "PATCH", "DELETE"}
        and operation.split("_", 1)[0]
        not in {"get", "list", "head", "describe", "search", "validate"}
        for _, verb, operation in verbs
    )
    if name_mutation or (verb_mutation and not name_read):
        tags.add("mutation")
        evidence.append(
            f"action {action!r} is a mutation" if name_mutation
            else "delegated operation verb is a mutation"
        )
        if verb_read and not verb_mutation:
            evidence.append("read verb is an auxiliary lookup, not the effect")
    elif name_read:
        tags.add("read-only")
        evidence.append(f"action {action!r} is a lookup")
        if verb_mutation:
            uncertain.append("lookup name but a mutating delegated verb")
    corroborated = (verb_read and "read-only" in tags) or (
        verb_mutation and "mutation" in tags
    )
    if (action in AMBIGUOUS_ACTIONS or head in AMBIGUOUS_ACTIONS) and not (
        corroborated or option
    ):
        uncertain.append(f"action {action!r} is ambiguous without verb evidence")
    if not tags & {"read-only", "mutation"}:
        uncertain.append("effect (read-only vs mutation) is not evidenced")

    if actions & {"confirm", "prompt"}:
        tags.add("prompt")
        evidence.append(f"custom behavior {behavior!r} prompts/confirms")
    if actions & {"read", "write"}:
        tags.add("local-effect")
        evidence.append(f"custom behavior {behavior!r} reads/writes locally")
    if command.split(" ", 1)[0] in LOCAL_SERVICES:
        tags.add("local-effect")
        evidence.append("local setup/session/profile command")
    elif action in LOCAL_ACTIONS and "local-effect" not in tags:
        tags.add("local-effect")
        evidence.append(f"action {action!r} transfers local files")
        uncertain.append("local effect inferred from the command name only")
    reason = inventory_row.get("reason", "") if inventory_row else ""
    if queue_row and queue_row["delegates"]:
        tags.add("shared-implementation")
        evidence.append(
            f"delegates to {len(queue_row['delegates'])} generated operation(s)"
        )
    if reason == "multiple clients":
        tags.update({"shared-implementation", "multi-client"})
        evidence.append("inventory cause: multiple clients")
    elif reason == "custom SDK call":
        tags.add("shared-implementation")
        evidence.append("single SDK operation can reuse generated execution")
    if custom_route:
        tags.add("shared-implementation")
        evidence.append("custom route binds a delegated generated operation")
    if option:
        evidence.append(f"documented unsupported option {option}")
    ordered = [tag for tag in TAG_ORDER if tag in tags]
    return ordered, evidence, uncertain


def _impact(record_type, classification, tags, documented_unimplemented):
    base = {
        "failed": 100,
        "missing": 80,
        "untested": 75,
        "error-only": 55,
        "request-only": 45,
    }
    score = 70 if record_type == "option" else base[classification]
    reasons = [
        "unsupported option on a verified command"
        if record_type == "option"
        else f"{classification} leaf"
    ]
    for tag, points in [
        ("mutation", 10),
        ("read-only", 5),
        ("shared-implementation", 5),
        ("prompt", 2),
        ("local-effect", 2),
    ]:
        if tag in tags:
            score += points
            reasons.append(f"{tag} (+{points})")
    if documented_unimplemented:
        score += 5
        reasons.append("documented unimplemented (+5)")
    return score, reasons


def _gap_id(command, option):
    slug = re.sub(r"[^a-z0-9]+", "-", command.lower()).strip("-")
    if option:
        slug += "-" + re.sub(r"[^a-z0-9]+", "-", option.lower()).strip("-")
    return f"gap-{slug}"


def build_gap_inventory(
    report, inventory, custom_routes, custom_queue, known_differences
):
    """Prioritized backlog records plus an exact reconciliation.

    Every missing/partial/failed leaf yields exactly one leaf record.
    Verified leaves yield a record only for a documented unsupported
    option, one record per option. Engine features are excluded.
    """
    validate_report(report)
    leaves = {e["key"]: e for e in report["entries"] if e["kind"] != "engine"}
    gap_leaves = {
        key: entry
        for key, entry in leaves.items()
        if entry["classification"] in GAP_CLASSIFICATIONS
    }
    attached = {}  # command -> [known-difference rows]
    option_gaps = {}  # (command, option) -> row
    review = []
    disposition_rank = {
        "no-gap-record": 0,
        "ambiguous": 1,
        "attached-to-gap": 2,
        "option-record": 3,
    }
    for row in known_differences:
        disposition, commands = "no-gap-record", []

        def note(value):
            nonlocal disposition
            if disposition_rank[value] > disposition_rank[disposition]:
                disposition = value

        last_match = None
        for span in row["spans"]:
            tokens = span.split()
            match, options = None, []
            for size in range(len(tokens), 0, -1):
                candidate = " ".join(tokens[:size])
                if candidate in leaves:
                    match, options = candidate, tokens[size:]
                    break
            if match is None and len(tokens) == 1 and last_match:
                # '`discovery asset-source create` and `update`': the
                # bare verb inherits the previous span's prefix.
                candidate = last_match.rsplit(" ", 1)[0] + " " + span
                if candidate in leaves:
                    match = candidate
            if match is None:
                # A multi-token suffix ('discovery asset-source create')
                # can identify a leaf; a lone verb ('update') cannot.
                suffix = (
                    [key for key in leaves if key.endswith(" " + span)]
                    if len(tokens) > 1
                    else []
                )
                if len(suffix) == 1:
                    match = suffix[0]
                elif len(suffix) > 1:
                    note("ambiguous")
                    continue
                else:
                    continue
            commands.append(match)
            last_match = match
            if options and all(opt.startswith("--") for opt in options):
                if UNSUPPORTED_RE.search(row["behavior"]) and (
                    leaves[match]["classification"] == "verified"
                ):
                    for option in options:
                        option_gaps[(match, option)] = row
                    note("option-record")
                else:
                    # Option on an already-listed gap leaf (or no
                    # unsupported evidence): attach, never duplicate.
                    attached.setdefault(match, []).append(row)
                    if match in gap_leaves:
                        note("attached-to-gap")
            elif match in gap_leaves:
                attached.setdefault(match, []).append(row)
                note("attached-to-gap")
        review.append(
            {
                "area": row["area"],
                "behavior": row["behavior"],
                "disposition": disposition,
                "commands": sorted(set(commands)),
            }
        )

    def make_record(command, record_type, option=None, option_row=None):
        entry = leaves[command]
        inventory_row = inventory.get(command)
        queue_row = custom_queue.get(command)
        route = command in custom_routes
        rows = list(attached.get(command, []))
        if option_row is not None and option_row not in rows:
            rows.append(option_row)
        documented = any(
            UNSUPPORTED_RE.search(row["behavior"])
            and (
                record_type == "option"
                or any(
                    span == command or span.startswith(command + " ")
                    for span in row["spans"]
                )
            )
            for row in rows
        )
        tags, evidence, uncertain = _classify(
            command, inventory_row, queue_row, route, option
        )
        if inventory_row is None:
            uncertain.append("no inventory row to join a cause from")
        impact, impact_reasons = _impact(
            record_type, entry["classification"], tags, documented
        )
        if documented:
            implementation = "documented-unimplemented"
        elif route:
            implementation = "custom-route"
        elif queue_row is not None:
            implementation = "custom-queue"
        elif rows:
            implementation = "known-difference"
        else:
            implementation = "none-found"
        return {
            "id": _gap_id(command, option),
            "type": record_type,
            "command": command,
            "service": command.split(" ", 1)[0],
            "option": option,
            "report_classification": entry["classification"],
            "kind": entry["kind"],
            "case_ids": sorted(case["id"] for case in entry["cases"]),
            "cause": inventory_row["reason"] if inventory_row else "unknown",
            "inventory": inventory_row,
            "custom_route": route,
            "custom_queue": queue_row,
            "known_differences": [
                {"area": row["area"], "behavior": row["behavior"]} for row in rows
            ],
            "implementation_evidence": implementation,
            "classifications": tags,
            "classification_evidence": evidence,
            "needs_review": bool(uncertain),
            "uncertain_reasons": sorted(set(uncertain)),
            "impact": impact,
            "impact_reasons": impact_reasons,
        }

    records = [make_record(command, "leaf") for command in sorted(gap_leaves)]
    records += [
        make_record(command, "option", option, row)
        for (command, option), row in sorted(option_gaps.items())
    ]
    # Stable IDs; disambiguate slug collisions deterministically.
    by_id = {}
    for record in records:
        by_id.setdefault(record["id"], []).append(record)
    for record_id, group in by_id.items():
        if len(group) > 1:
            for record in group:
                digest = hashlib.sha256(
                    f"{record['command']}|{record['option']}".encode()
                ).hexdigest()[:8]
                record["id"] = f"{record_id}-{digest}"
    records.sort(key=lambda r: (-r["impact"], r["command"], r["option"] or ""))

    leaf_records = [r for r in records if r["type"] == "leaf"]
    if sorted(r["command"] for r in leaf_records) != sorted(gap_leaves):
        raise ReportError("gap leaf records do not reconcile with the report")
    missing = sorted(
        key for key, e in leaves.items() if e["classification"] == "missing"
    )
    missing_records = sorted(
        r["command"]
        for r in leaf_records
        if r["report_classification"] == "missing"
    )
    if missing_records != missing:
        raise ReportError("missing leaves do not reconcile exactly once")
    option_records = [r for r in records if r["type"] == "option"]
    if any(r["report_classification"] != "verified" for r in option_records):
        raise ReportError("option record on a non-verified leaf")

    def counts(values):
        result = {}
        for value in values:
            result[value] = result.get(value, 0) + 1
        return {key: result[key] for key in sorted(result)}

    reconciliation = {
        "pinned_leaves": report["totals"]["pinned_leaves"],
        "verified_leaves": report["totals"]["verified"],
        "gap_leaves_by_classification": counts(
            e["classification"] for e in gap_leaves.values()
        ),
        "leaf_records": len(leaf_records),
        "missing_leaves": len(missing),
        "missing_reconciled": sum(
            1 for r in leaf_records if r["report_classification"] == "missing"
        ),
        "option_records": len(option_records),
        "verified_leaves_with_option_gaps": len(
            {r["command"] for r in option_records}
        ),
        "total_records": len(records),
        "needs_review": sum(1 for r in records if r["needs_review"]),
        "records_by_cause": counts(r["cause"] for r in records),
        "records_by_tag": counts(
            tag for r in records for tag in r["classifications"]
        ),
        "records_by_service": counts(r["service"] for r in records),
        "unmatched_custom_routes": len(custom_routes - set(leaves)),
        "unmatched_custom_queue": len(set(custom_queue) - set(leaves)),
    }
    return {
        "gap_schema_version": GAP_SCHEMA_VERSION,
        "status": report["status"],
        "complete": report["status"] == "passed",
        "reference": report.get("reference"),
        "tested_revision": report.get("tested_revision"),
        "reconciliation": reconciliation,
        "known_difference_review": review,
        "records": records,
    }


def render_gap_markdown(inventory):
    """Human-readable backlog in the same deterministic order as JSON."""
    totals = inventory["reconciliation"]
    lines = [
        "# Unsupported-command backlog",
        "",
        f"> **Status: {inventory['status']}.** Missing means no manifest "
        "entry (unverified), not necessarily unimplemented; see each "
        "record's implementation evidence in the JSON inventory.",
        "",
        f"- Tested revision: `{inventory.get('tested_revision') or 'unknown'}`",
        f"- Leaf records: {totals['leaf_records']} "
        f"(missing reconciled {totals['missing_reconciled']} of "
        f"{totals['missing_leaves']}); option records on verified leaves: "
        f"{totals['option_records']}; needs review: {totals['needs_review']}",
        "",
        "| Impact | ID | Command | Option | Classification | Tags | Cause | Review |",
        "| ---: | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for record in inventory["records"]:
        lines.append(
            f"| {record['impact']} | `{escape_markdown(record['id'])}` "
            f"| `{escape_markdown(record['command'])}` "
            f"| {escape_markdown(record['option'] or '')} "
            f"| {record['report_classification']} "
            f"| {escape_markdown(', '.join(record['classifications']))} "
            f"| {escape_markdown(record['cause'])} "
            f"| {'yes' if record['needs_review'] else ''} |"
        )
    lines += ["", "## Known differences", ""]
    for row in inventory["known_difference_review"]:
        lines.append(
            f"- {escape_markdown(row['area'])}: {row['disposition']}"
            + (
                " ("
                + ", ".join(
                    "`" + escape_markdown(c) + "`" for c in row["commands"]
                )
                + ")"
                if row["commands"]
                else ""
            )
        )
    return "\n".join(lines).rstrip() + "\n"


# --- Gap tickets (ticket 19) ---------------------------------------------
# Turn *reviewed* gap records (ticket 18 backlog) into local tickets in a
# separate follow-up tracker, outside the approved 80. Nothing is created
# per unverified leaf: a record becomes a ticket only when a reviewed
# selection file names it. Preview is the default; --apply writes new
# numbered ticket files plus map entries and never rewrites, renumbers,
# deletes or closes an existing ticket. Changed classifications and
# removed gaps surface as conflicts for review instead.

SELECTION_SCHEMA_VERSION = 1
# Snapshot fields compared on regeneration; a change is a review conflict,
# never a silent ticket edit. Impact is derived, so it is not compared.
SNAPSHOT_FIELDS = [
    "report_classification",
    "classifications",
    "needs_review",
    "cause",
    "implementation_evidence",
]
# Concrete approved work whose behavior is not a plain command mention in
# the ticket text (Rover IMAGE is a workload type on the add-workload
# leaves). Keyed by ticket filename so fixture trackers behave the same.
# An option of None is the whole leaf; a non-flag qualifier (IMAGE) is a
# named behavior inside the leaf; a --flag is an option identity.
KNOWN_EXISTING_IDENTITIES = {
    "20-compute-vnics.md": [("compute instance list-vnics", None)],
    "21-rover-image-validation.md": [
        ("rover standalone-cluster add-workload", "IMAGE"),
        ("rover station-cluster add-workload", "IMAGE"),
    ],
    "22-rover-image-execution.md": [
        ("rover standalone-cluster add-workload", "IMAGE"),
        ("rover station-cluster add-workload", "IMAGE"),
    ],
    "23-bucket-empty.md": [("os bucket delete", "--empty")],
}
MARKER_RE = re.compile(r"<!-- gap-ticket: (\{.*?\}) -->", re.S)
ISSUE_FILE_RE = re.compile(r"^(\d+)-(.+)\.md$")


def _load_json(path, label):
    try:
        with open(path, encoding="utf-8") as handle:
            return json.load(handle)
    except OSError as error:
        raise ReportError(f"cannot read {label} {path}: {error}") from error
    except json.JSONDecodeError as error:
        raise ReportError(f"malformed {label} {path}: {error}") from error


def load_gap_backlog(path):
    backlog = _load_json(path, "gap backlog")
    if not isinstance(backlog, dict):
        raise ReportError("gap backlog is not a JSON object")
    if backlog.get("gap_schema_version") != GAP_SCHEMA_VERSION:
        raise ReportError(
            f"unsupported gap_schema_version {backlog.get('gap_schema_version')!r}"
        )
    records = backlog.get("records")
    if not isinstance(records, list):
        raise ReportError("gap backlog records missing")
    seen = set()
    for record in records:
        if not isinstance(record, dict):
            raise ReportError("gap record is not an object")
        for field in ("id", "command", "report_classification", "classifications"):
            if field not in record:
                raise ReportError(f"gap record missing {field}: {record!r}")
        if record["id"] in seen:
            raise ReportError(f"duplicate gap record id {record['id']!r}")
        seen.add(record["id"])
        if not isinstance(record["classifications"], list):
            raise ReportError(f"classifications not a list for {record['id']!r}")
    return backlog


def load_selection(path):
    """Reviewed-selection input; see docs/compatibility.md for the schema."""
    if path is None:
        return {"tickets": [], "acknowledged_changes": []}
    selection = _load_json(path, "selection")
    if not isinstance(selection, dict):
        raise ReportError("selection is not a JSON object")
    if selection.get("selection_schema_version") != SELECTION_SCHEMA_VERSION:
        raise ReportError(
            "unsupported selection_schema_version "
            f"{selection.get('selection_schema_version')!r}"
        )
    tickets = selection.get("tickets", [])
    acknowledged = selection.get("acknowledged_changes", [])
    if not isinstance(tickets, list) or not isinstance(acknowledged, list):
        raise ReportError("selection tickets/acknowledged_changes must be lists")
    for entry in tickets:
        if not isinstance(entry, dict) or not isinstance(
            entry.get("gap_ids"), list
        ) or not all(isinstance(g, str) for g in entry["gap_ids"]):
            raise ReportError(f"selection entry without gap_ids list: {entry!r}")
        for field in ("reason", "title", "overlap_reason"):
            if entry.get(field) is not None and not isinstance(entry[field], str):
                raise ReportError(f"selection {field} must be a string")
        blocked = entry.get("blocked_by_gap_ids", [])
        if not isinstance(blocked, list) or not all(
            isinstance(g, str) for g in blocked
        ):
            raise ReportError("blocked_by_gap_ids must be a list of gap ids")
    for entry in acknowledged:
        if not isinstance(entry, dict) or not isinstance(entry.get("gap_id"), str):
            raise ReportError(f"acknowledged change without gap_id: {entry!r}")
    return {"tickets": tickets, "acknowledged_changes": acknowledged}


def parse_tracker_issues(directory):
    """Numbered issue files in a tracker directory (missing dir = none)."""
    issues = []
    issues_dir = os.path.join(directory, "issues")
    if not os.path.isdir(issues_dir):
        return issues
    for filename in sorted(os.listdir(issues_dir)):
        match = ISSUE_FILE_RE.match(filename)
        if not match:
            continue
        path = os.path.join(issues_dir, filename)
        text = _read_text(path, "ticket")
        title_match = re.search(r"^# \d+:\s*(.+)$", text, re.M)
        status_match = re.search(r"^\*\*Status:\*\*\s*(\S+)", text, re.M)
        marker, marker_error = None, None
        marker_match = MARKER_RE.search(text)
        if marker_match:
            try:
                marker = json.loads(marker_match.group(1))
                if not isinstance(marker.get("gap_ids"), list):
                    raise ValueError("marker gap_ids is not a list")
            except (ValueError, AttributeError) as error:
                marker_error = str(error)
        issues.append(
            {
                "number": int(match.group(1)),
                "filename": filename,
                "path": path,
                "title": title_match.group(1).strip() if title_match else filename,
                "status": status_match.group(1) if status_match else "unknown",
                "text": text,
                "marker": marker,
                "marker_error": marker_error,
            }
        )
    return issues


def _identity_match(record, command, option):
    """'exact', 'partial' (same command, different option) or None."""
    if record["command"] != command:
        return None
    record_option = record.get("option")
    if record_option == option:
        return "exact"
    # A named behavior inside the leaf (Rover IMAGE) covers the leaf gap;
    # the leaf record is the only identity the backlog can express.
    if record_option is None and option and not option.startswith("--"):
        return "exact"
    return "partial"


def _existing_matches(record, existing_issues):
    """(exact, partial) unresolved/resolved existing tickets for a record.

    Identities come from the curated 20-23 map plus exact command (and
    option) mentions in an unresolved ticket's title / What-to-build.
    Generated follow-up tickets are matched by marker, not here.
    """
    exact, partial = [], []
    needle = record["command"] + (
        f" {record['option']}" if record.get("option") else ""
    )
    for issue in existing_issues:
        if issue["marker"] is not None:
            continue
        kinds = [
            _identity_match(record, command, option)
            for command, option in KNOWN_EXISTING_IDENTITIES.get(
                issue["filename"], []
            )
        ]
        if "exact" not in kinds:
            head = issue["text"].split("## Implementation approach")[0]
            if record.get("option") and needle in head:
                kinds.append("exact")
            else:
                # Classify each command mention by what follows it: a
                # leaf mentioned only with a flag is option work (partial
                # for the leaf), and a bare mention is partial for an
                # option record.
                for found in re.finditer(re.escape(record["command"]), head):
                    following = head[found.end():found.end() + 40]
                    flag = re.match(r"\s+(--[\w-]+)", following)
                    if flag:
                        kinds.append(
                            "exact" if flag.group(1) == record.get("option")
                            else "partial"
                        )
                    else:
                        kinds.append(
                            "exact" if not record.get("option") else "partial"
                        )
        if "exact" in kinds:
            exact.append(issue)
        elif "partial" in kinds:
            partial.append(issue)
    return exact, partial


def _snapshot(record):
    return {field: record.get(field) for field in SNAPSHOT_FIELDS}


def _slugify(text):
    slug = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return slug[:60].strip("-") or "gap"


def _record_label(record):
    return record["command"] + (
        f" {record['option']}" if record.get("option") else ""
    )


def plan_gap_tickets(backlog, selection, tracker_dir, existing_dir):
    """Preview plan: additions, matches, conflicts. Reads, never writes."""
    tracker_real = os.path.realpath(tracker_dir)
    existing_real = os.path.realpath(existing_dir)
    if tracker_real == existing_real or tracker_real.startswith(
        existing_real + os.sep
    ):
        raise ReportError(
            "follow-up tracker must be separate from the existing tracker "
            f"({existing_dir}); generated tickets stay outside the approved set"
        )
    if not os.path.isdir(existing_dir):
        raise ReportError(f"existing tracker {existing_dir} does not exist")
    records = {record["id"]: record for record in backlog["records"]}
    generated = parse_tracker_issues(tracker_dir)
    existing = parse_tracker_issues(existing_dir)
    plan = {
        "additions": [],
        "matches": [],
        "conflicts": [],
        "acknowledged": [],
        "backlog_records": len(records),
        "selected_gap_ids": [],
        "unselected_gap_ids": [],
    }
    acknowledged = {}
    for entry in selection["acknowledged_changes"]:
        if entry["gap_id"] in acknowledged:
            plan["conflicts"].append(
                f"{entry['gap_id']}: duplicate acknowledged change"
            )
        elif not (entry.get("reason") or "").strip():
            plan["conflicts"].append(
                f"{entry['gap_id']}: acknowledged change needs a reviewed reason"
            )
        else:
            acknowledged[entry["gap_id"]] = entry["reason"].strip()

    def surface(gap_id, message):
        if gap_id in acknowledged:
            plan["acknowledged"].append(
                {"gap_id": gap_id, "change": message, "reason": acknowledged[gap_id]}
            )
        else:
            plan["conflicts"].append(message)

    # Generated tickets: duplicate identities, malformed markers, and
    # drift against the current backlog (changed/removed gaps) surface
    # for review. Tickets are never edited, deleted or closed here.
    generated_by_gap = {}
    numbers = [issue["number"] for issue in generated]
    if len(numbers) != len(set(numbers)):
        plan["conflicts"].append(
            f"duplicate ticket numbers in {tracker_dir}/issues: "
            f"{sorted(n for n in numbers if numbers.count(n) > 1)}"
        )
    for issue in generated:
        if issue["marker_error"]:
            plan["conflicts"].append(
                f"{issue['filename']}: malformed gap-ticket marker "
                f"({issue['marker_error']})"
            )
            continue
        if issue["marker"] is None:
            continue
        for gap_id in issue["marker"]["gap_ids"]:
            if gap_id in generated_by_gap:
                plan["conflicts"].append(
                    f"{gap_id}: covered by both "
                    f"{generated_by_gap[gap_id]['filename']} and "
                    f"{issue['filename']}"
                )
            generated_by_gap.setdefault(gap_id, issue)
            record = records.get(gap_id)
            if record is None:
                surface(
                    gap_id,
                    f"{gap_id}: gap removed from the backlog but "
                    f"{issue['filename']} (status {issue['status']}) is kept; "
                    "review before closing or deleting it",
                )
                continue
            before = (issue["marker"].get("snapshot") or {}).get(gap_id) or {}
            changes = [
                f"{field} {before.get(field)!r} -> {record.get(field)!r}"
                for field in SNAPSHOT_FIELDS
                if before.get(field) != record.get(field)
            ]
            if changes:
                surface(
                    gap_id,
                    f"{gap_id}: classification changed since "
                    f"{issue['filename']} was generated ("
                    + "; ".join(changes)
                    + "); ticket left unchanged for review",
                )

    selected = {}
    entries = []
    for entry in selection["tickets"]:
        gap_ids = entry["gap_ids"]
        plan["selected_gap_ids"].extend(gap_ids)
        label = ", ".join(gap_ids) or "(empty selection entry)"
        problems = []
        if entry.get("reviewed") is not True:
            problems.append("not marked reviewed; only reviewed records "
                            "become tickets")
        if not gap_ids:
            problems.append("no gap_ids")
        if len(set(gap_ids)) != len(gap_ids):
            problems.append("duplicate gap_ids in one entry")
        unknown = [g for g in gap_ids if g not in records]
        if unknown:
            problems.append(f"unknown gap id(s): {', '.join(unknown)}")
        duplicates = [g for g in gap_ids if g in selected]
        if duplicates:
            problems.append(
                f"already selected in an earlier entry: {', '.join(duplicates)}"
            )
        if len(gap_ids) > 1 and not (entry.get("reason") or "").strip():
            problems.append(
                "combines multiple behaviors without a reviewed reason"
            )
        unreviewed_classification = [
            g for g in gap_ids
            if g in records
            and records[g].get("needs_review")
            and entry.get("classification_reviewed") is not True
        ]
        if unreviewed_classification:
            problems.append(
                "needs_review classification not acknowledged "
                "(set classification_reviewed): "
                + ", ".join(unreviewed_classification)
            )
        for gap_id in gap_ids:
            selected.setdefault(gap_id, entry)
        if problems:
            plan["conflicts"].extend(f"{label}: {p}" for p in problems)
            continue
        entries.append(entry)

    # Blockers must resolve to selected, generated or existing work, and
    # the entry graph must be acyclic, before any numbering is assigned.
    entry_index = {}
    for index, entry in enumerate(entries):
        for gap_id in entry["gap_ids"]:
            entry_index[gap_id] = index
    blocked_entries = set()
    for index, entry in enumerate(entries):
        for blocker in entry.get("blocked_by_gap_ids", []):
            if blocker in entry["gap_ids"]:
                plan["conflicts"].append(
                    f"{', '.join(entry['gap_ids'])}: blocked by itself ({blocker})"
                )
                blocked_entries.add(index)
            elif blocker in entry_index or blocker in generated_by_gap:
                continue
            elif blocker in records and _existing_matches(
                records[blocker], existing
            )[0]:
                continue
            else:
                plan["conflicts"].append(
                    f"{', '.join(entry['gap_ids'])}: blocker {blocker} is not "
                    "selected, generated or existing work"
                )
                blocked_entries.add(index)
    visiting, visited = set(), set()

    def visit(index):
        if index in visited:
            return False
        if index in visiting:
            return True
        visiting.add(index)
        for blocker in entries[index].get("blocked_by_gap_ids", []):
            other = entry_index.get(blocker)
            if other is not None and other != index and visit(other):
                return True
        visiting.discard(index)
        visited.add(index)
        return False

    for index in range(len(entries)):
        if visit(index):
            plan["conflicts"].append("selection has a blocker cycle")
            blocked_entries.update(range(len(entries)))
            break

    map_numbers = []
    map_path = os.path.join(tracker_dir, "map.md")
    if os.path.isfile(map_path):
        map_numbers = [
            int(n)
            for n in re.findall(r"issues/(\d+)-", _read_text(map_path, "map"))
        ]
    next_number = max(numbers + map_numbers, default=0) + 1

    for index, entry in enumerate(entries):
        if index in blocked_entries:
            continue
        gap_ids = entry["gap_ids"]
        entry_records = [records[g] for g in gap_ids]
        covered = {g: generated_by_gap[g] for g in gap_ids if g in generated_by_gap}
        if covered and len(covered) < len(gap_ids):
            plan["conflicts"].append(
                f"{', '.join(gap_ids)}: grouping changed; "
                f"{', '.join(sorted(covered))} already generated in "
                f"{covered[sorted(covered)[0]]['filename']}, the rest are not"
            )
            continue
        if covered:
            issue = covered[gap_ids[0]]
            if set(issue["marker"]["gap_ids"]) != set(gap_ids):
                plan["conflicts"].append(
                    f"{', '.join(gap_ids)}: grouping changed; "
                    f"{issue['filename']} covers "
                    f"{', '.join(issue['marker']['gap_ids'])}"
                )
                continue
            plan["matches"].append(
                {
                    "gap_ids": gap_ids,
                    "kind": "generated",
                    "tickets": [_ticket_ref(issue)],
                    "note": "already generated; left unchanged",
                }
            )
            continue
        exact_by_gap, partial_by_gap, resolved_by_gap = {}, {}, {}
        for record in entry_records:
            exact, partial = _existing_matches(record, existing)
            unresolved = [i for i in exact if i["status"] != "resolved"]
            resolved = [i for i in exact if i["status"] == "resolved"]
            if unresolved:
                exact_by_gap[record["id"]] = unresolved
            if resolved:
                resolved_by_gap[record["id"]] = resolved
            if partial:
                partial_by_gap[record["id"]] = partial
        overlap_reason = (entry.get("overlap_reason") or "").strip()
        if exact_by_gap and len(exact_by_gap) == len(gap_ids) and not overlap_reason:
            tickets = {}
            for issues in exact_by_gap.values():
                for issue in issues:
                    tickets[issue["path"]] = _ticket_ref(issue)
            plan["matches"].append(
                {
                    "gap_ids": gap_ids,
                    "kind": "existing",
                    "tickets": [tickets[p] for p in sorted(tickets)],
                    "note": "already covered by existing work; no duplicate created",
                }
            )
            continue
        problems = []
        if exact_by_gap and not overlap_reason:
            problems.append(
                "partially covered by existing work ("
                + ", ".join(sorted(exact_by_gap))
                + "); revise the selection to the remainder or record an "
                "overlap_reason"
            )
        if resolved_by_gap and not overlap_reason:
            problems.append(
                "existing ticket resolved but the gap remains ("
                + ", ".join(
                    f"{g}: {resolved_by_gap[g][0]['filename']}"
                    for g in sorted(resolved_by_gap)
                )
                + "); review or record an overlap_reason"
            )
        if partial_by_gap and not overlap_reason:
            problems.append(
                "partial overlap with existing work ("
                + ", ".join(
                    f"{g}: {partial_by_gap[g][0]['filename']}"
                    for g in sorted(partial_by_gap)
                )
                + "); record an overlap_reason to create a separate ticket"
            )
        if problems:
            plan["conflicts"].extend(
                f"{', '.join(gap_ids)}: {p}" for p in problems
            )
            continue
        title = (entry.get("title") or "").strip() or _default_title(entry_records)
        slug_source = (
            title if entry.get("title") else _record_label(entry_records[0])
        )
        number = next_number
        next_number += 1
        plan["additions"].append(
            {
                "number": number,
                "filename": f"{number:02d}-{_slugify(slug_source)}.md",
                "title": title,
                "gap_ids": gap_ids,
                "records": entry_records,
                "reason": (entry.get("reason") or "").strip(),
                "overlap_reason": overlap_reason,
                "blocked_by_gap_ids": entry.get("blocked_by_gap_ids", []),
            }
        )

    # Resolve blocker links now that addition numbers are known.
    addition_by_gap = {}
    for addition in plan["additions"]:
        for gap_id in addition["gap_ids"]:
            addition_by_gap[gap_id] = addition
    issues_dir = os.path.join(tracker_dir, "issues")
    for addition in plan["additions"]:
        blockers = []
        for blocker in addition["blocked_by_gap_ids"]:
            if blocker in addition_by_gap:
                other = addition_by_gap[blocker]
                target = os.path.join(issues_dir, other["filename"])
                label = f"{other['number']:02d} — {other['title']}"
            elif blocker in generated_by_gap:
                issue = generated_by_gap[blocker]
                target, label = issue["path"], (
                    f"{issue['number']:02d} — {issue['title']}"
                )
            else:
                issue = _existing_matches(records[blocker], existing)[0][0]
                target, label = issue["path"], (
                    f"{issue['number']:02d} — {issue['title']}"
                )
            blockers.append(
                {"gap_id": blocker, "label": label,
                 "link": os.path.relpath(target, issues_dir)}
            )
        addition["blocked_by"] = blockers

    plan["unselected_gap_ids"] = sorted(
        set(records) - set(plan["selected_gap_ids"])
    )
    plan["reference"] = backlog.get("reference")
    plan["tested_revision"] = backlog.get("tested_revision")
    return plan


def _ticket_ref(issue):
    return {
        "number": issue["number"],
        "filename": issue["filename"],
        "path": issue["path"],
        "title": issue["title"],
        "status": issue["status"],
    }


def _default_title(entry_records):
    first = _record_label(entry_records[0])
    if len(entry_records) == 1:
        return f"Implement {first}"
    return f"Implement {first} and {len(entry_records) - 1} related gap(s)"


@lru_cache(maxsize=1)
def _reference_defaults():
    """Pinned reference from reference-versions.json, for reports that
    do not carry their own reference block."""
    versions = load_reference_versions()
    return {"oci_cli": versions.oci_cli, "sdk": versions.sdk,
            "python": versions.python}


def render_gap_ticket(addition, reference=None, tested_revision=None):
    """One generated ticket in the existing tracker format."""
    records = addition["records"]
    marker = {
        "gap_ids": addition["gap_ids"],
        "identities": [[r["command"], r.get("option")] for r in records],
        "snapshot": {r["id"]: _snapshot(r) for r in records},
    }
    if addition["reason"]:
        marker["selection_reason"] = addition["reason"]
    if addition["overlap_reason"]:
        marker["overlap_reason"] = addition["overlap_reason"]
    reference = reference or {}
    defaults = _reference_defaults()
    ref_label = (
        f"Oracle OCI CLI {reference.get('oci_cli', defaults['oci_cli'])} "
        f"on Python {reference.get('python', defaults['python'])}"
    )
    lines = [
        f"# {addition['number']:02d}: {addition['title']}",
        "",
        f"<!-- gap-ticket: {json.dumps(marker, sort_keys=True)} -->",
        "",
    ]
    builds = []
    for record in records:
        label = f"`{_record_label(record)}`"
        if record.get("option"):
            builds.append(
                f"Support {label} with reference-compatible behavior; the "
                "command is otherwise verified and the option is documented "
                "unsupported."
            )
        elif record["report_classification"] in {"missing", "untested"}:
            builds.append(
                f"Verify {label} against the pinned reference and implement "
                "whatever is missing. A missing manifest entry means "
                "unverified, not necessarily unimplemented."
            )
        else:
            builds.append(
                f"Close the recorded {record['report_classification']} gap "
                f"for {label} so it matches the pinned reference."
            )
    lines += ["**What to build:** " + " ".join(builds), ""]
    if addition["blocked_by"]:
        blockers = ", ".join(
            f"[{b['label']}]({b['link']})" for b in addition["blocked_by"]
        )
    else:
        blockers = "None (can start immediately)"
    impact = max((r.get("impact") or 0) for r in records)
    lines += [
        f"**Blocked by:** {blockers}",
        "",
        "**Status:** ready-for-agent",
        "",
        "**Type:** Compatibility",
        "",
        f"**Workstream:** Compatibility gaps (follow-up) · impact {impact}",
        "",
        "## Gap evidence",
        "",
        f"From the ticket-18 gap backlog at tested revision "
        f"`{tested_revision or 'unknown'}` (reference {ref_label}). One "
        "behavior per ticket unless a reviewed combining reason is recorded "
        "below.",
        "",
        "| Gap ID | Command | Option | Classification | Tags | Cause | "
        "Implementation evidence | Needs review |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for record in records:
        lines.append(
            f"| `{escape_markdown(record['id'])}` "
            f"| `{escape_markdown(record['command'])}` "
            f"| {escape_markdown(record.get('option') or '')} "
            f"| {record['report_classification']} "
            f"| {escape_markdown(', '.join(record['classifications']))} "
            f"| {escape_markdown(record.get('cause') or 'unknown')} "
            f"| {escape_markdown(record.get('implementation_evidence') or '')} "
            f"| {'yes' if record.get('needs_review') else ''} |"
        )
    lines.append("")
    for record in records:
        for row in record.get("known_differences") or []:
            lines.append(
                f"- Known difference ({escape_markdown(row['area'])}): "
                f"{row['behavior']}"
            )
        if record.get("case_ids"):
            lines.append(
                f"- Recorded cases for `{escape_markdown(record['command'])}`: "
                + ", ".join(f"`{c}`" for c in record["case_ids"])
            )
        for reason in record.get("uncertain_reasons") or []:
            lines.append(
                f"- Classification uncertainty reviewed at selection: {reason}"
            )
    if addition["reason"]:
        lines.append(f"- Reviewed combining reason: {addition['reason']}")
    if addition["overlap_reason"]:
        lines.append(
            f"- Reviewed overlap with existing work: {addition['overlap_reason']}"
        )
    tags = {tag for record in records for tag in record["classifications"]}
    failure_cases = [
        "Missing, blank, conflicting and malformed inputs, including two "
        "invalid inputs combined to prove error precedence and validation "
        "order.",
        "An intermediate lookup or request failure: assert the reference's "
        "first error and that no later request or side effect occurs after "
        "a terminal failure.",
    ]
    if "prompt" in tags:
        failure_cases.append(
            "Prompt cancellation and EOF: no mutation or local change may "
            "start after a declined confirmation."
        )
    if "local-effect" in tags:
        failure_cases.append(
            "Local file errors (missing, unreadable, unwritable) and partial "
            "transfers: preserve the reference's files and cleanup behavior."
        )
    if "mutation" in tags:
        failure_cases.append(
            "Partial mutation failure: match the reference's retry and "
            "short-circuit behavior; never retry beyond what it does."
        )
    if "read-only" in tags:
        failure_cases.append(
            "Empty results, not-found identifiers and pagination boundaries "
            "where the reference supports them."
        )
    if tags & {"shared-implementation", "multi-client"}:
        failure_cases.append(
            "Each delegated operation failing in turn: signed request "
            "sequence, ordering and identifier resolution must match."
        )
    lines += [
        "",
        "## Implementation approach",
        "",
        f"1. Reference capture: record the pinned {ref_label} against "
        "temporary loopback fixtures and temporary credentials, capturing "
        "expectations independently of roci. Include at least one "
        "successful and one failing case where the reference supports both; "
        "never send fixture operations to a real account.",
        "2. Implement only the behavior above, reusing the shared engine "
        "and the owning command group. Preserve exit status, stdout, "
        "stderr, signed requests, and ordering of validation and side "
        "effects.",
        "",
        "## Scope boundaries",
        "",
        "This follow-up lives outside the approved 80 tickets in "
        "`.scratch/roci-improvements/`; do not renumber them. Cover only "
        "the gap record(s) above"
        + (
            " as combined for the reviewed reason recorded in Gap evidence."
            if len(records) > 1
            else "; related commands need their own reviewed selection."
        ),
        "",
        "## Acceptance criteria and verification",
        "",
        "- [ ] Replay the captured successful and failing reference cases. "
        "Compare exit status, stdout, stderr, signed requests, files, "
        "validation order and side effects.",
    ]
    lines += [f"- [ ] Failure case: {case}" for case in failure_cases]
    lines += [
        "- [ ] Follow the shared verification rules in "
        "`.scratch/roci-improvements/spec.md#verification` for this change. "
        "Record the revision, exact checks, observed results and "
        "limitations in the answer, then update the [map](../map.md).",
        "",
        "## Comments",
        "",
    ]
    return "\n".join(lines)


TRACKER_SPEC = """# Compatibility gaps

[Ticket map](map.md) · [Tracker conventions](../../docs/agents/issue-tracker.md) ·
[Compatibility](../../docs/compatibility.md)

Reviewed follow-up tickets generated from the ticket-18 gap backlog by
`scripts/compatibility_report.py gap-tickets`. This tracker is separate
from the approved 80 tickets in `.scratch/roci-improvements/`; do not
renumber those, and do not publish these to an external tracker.

Only records named as reviewed in a selection file become tickets (one
behavior per ticket; combining needs a reviewed reason). Regeneration is
preview-only by default and, with `--apply`, only adds new numbered
tickets and map rows: existing tickets keep their numbering, claims,
comments and answers. A changed classification or a removed gap is
reported as a conflict for review; tickets are never edited, deleted or
closed automatically. Acknowledge a reviewed change in the selection
file's `acknowledged_changes` (with a reason) to proceed while keeping
the ticket as-is.
"""

TRACKER_MAP_HEADER = """# Compatibility gaps

[Scope and regeneration rules](spec.md)

| Ticket | Type | Blocked by | Owner | Answer |
| --- | --- | --- | --- | --- |
"""


def _map_row(number, filename, title, blocked_by="None"):
    return (
        f"| [{number:02d} — {title}](issues/{filename}) | Compatibility "
        f"| {blocked_by} | — | — |"
    )


def apply_gap_tickets(plan, tracker_dir):
    """Write additions only. Returns created paths; refuses on conflicts."""
    if plan["conflicts"]:
        raise ReportError(
            "refusing to apply with unresolved conflicts; nothing written"
        )
    if not plan["additions"]:
        return []
    issues_dir = os.path.join(tracker_dir, "issues")
    targets = [
        os.path.join(issues_dir, addition["filename"])
        for addition in plan["additions"]
    ]
    for target in targets:
        if os.path.exists(target):
            raise ReportError(f"ticket file already exists: {target}")
    os.makedirs(issues_dir, exist_ok=True)
    created = []
    spec_path = os.path.join(tracker_dir, "spec.md")
    if not os.path.exists(spec_path):
        with open(spec_path, "w", encoding="utf-8") as handle:
            handle.write(TRACKER_SPEC)
        created.append(spec_path)
    for addition, target in zip(plan["additions"], targets):
        with open(target, "w", encoding="utf-8") as handle:
            handle.write(
                render_gap_ticket(
                    addition, plan.get("reference"), plan.get("tested_revision")
                )
            )
        created.append(target)
    map_path = os.path.join(tracker_dir, "map.md")
    rows = []
    for addition in plan["additions"]:
        blocked = (
            ", ".join(b["label"].split(" — ")[0] for b in addition["blocked_by"])
            or "None"
        )
        rows.append(
            _map_row(
                addition["number"], addition["filename"],
                addition["title"], blocked,
            )
        )
    if os.path.exists(map_path):
        # Append only: existing rows (claims, answers) are preserved.
        existing_text = _read_text(map_path, "map")
        new_rows = [
            row for row, addition in zip(rows, plan["additions"])
            if f"issues/{addition['filename']}" not in existing_text
        ]
        if new_rows:
            with open(map_path, "a", encoding="utf-8") as handle:
                if not existing_text.endswith("\n"):
                    handle.write("\n")
                handle.write("\n".join(new_rows) + "\n")
            created.append(map_path)
    else:
        with open(map_path, "w", encoding="utf-8") as handle:
            handle.write(TRACKER_MAP_HEADER + "\n".join(rows) + "\n")
        created.append(map_path)
    return created


def render_gap_ticket_plan(plan, applied=False, created=()):
    lines = [
        "Gap ticket plan (apply refused; nothing written)"
        if applied and plan["conflicts"]
        else "Gap ticket plan (applied)" if applied
        else "Gap ticket preview (no writes; pass --apply to create)",
        f"Backlog records: {plan['backlog_records']}; "
        f"selected: {len(set(plan['selected_gap_ids']))}; "
        f"unselected (no ticket): {len(plan['unselected_gap_ids'])}",
        "",
        f"Additions ({len(plan['additions'])}):",
    ]
    for addition in plan["additions"]:
        lines.append(
            f"- {addition['filename']}: {addition['title']} "
            f"[{', '.join(addition['gap_ids'])}]"
            + (f" (combined: {addition['reason']})" if addition["reason"] else "")
            + (
                " blocked by "
                + ", ".join(b["label"] for b in addition["blocked_by"])
                if addition["blocked_by"] else ""
            )
        )
    lines += ["", f"Matches ({len(plan['matches'])}):"]
    for match in plan["matches"]:
        tickets = ", ".join(
            f"{t['number']:02d} {t['title']} ({t['path']})"
            for t in match["tickets"]
        )
        lines.append(
            f"- {', '.join(match['gap_ids'])} -> {match['kind']}: {tickets}; "
            f"{match['note']}"
        )
    lines += ["", f"Acknowledged changes ({len(plan['acknowledged'])}):"]
    for item in plan["acknowledged"]:
        lines.append(f"- {item['change']} (acknowledged: {item['reason']})")
    lines += ["", f"Conflicts ({len(plan['conflicts'])}):"]
    lines += [f"- {conflict}" for conflict in plan["conflicts"]]
    if applied:
        lines += ["", f"Created/updated ({len(created)}):"]
        lines += [f"- {path}" for path in created]
    return "\n".join(lines) + "\n"


def gap_ticket_plan_json(plan, applied=False, created=()):
    additions = [
        {key: value for key, value in addition.items() if key != "records"}
        for addition in plan["additions"]
    ]
    return json.dumps(
        {
            "applied": applied,
            "created": list(created),
            "backlog_records": plan["backlog_records"],
            "selected_gap_ids": sorted(set(plan["selected_gap_ids"])),
            "unselected_gap_ids": plan["unselected_gap_ids"],
            "additions": additions,
            "matches": plan["matches"],
            "acknowledged": plan["acknowledged"],
            "conflicts": plan["conflicts"],
        },
        indent=2,
    ) + "\n"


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
    compare = sub.add_parser(
        "compare", help="fail if a candidate lost verified behavior vs a baseline"
    )
    compare.add_argument("baseline")
    compare.add_argument("candidate")
    compare.add_argument(
        "--allow-inventory-change",
        action="store_true",
        help="accept a reviewed inventory change between the reports",
    )
    snapshot = sub.add_parser(
        "snapshot",
        help="compact per-leaf classifications for `roci compatibility`",
    )
    snapshot.add_argument("report")
    snapshot.add_argument("-o", "--output")
    snapshot.add_argument(
        "--inventory",
        default="data/commands.txt",
        help="pinned leaf inventory, one path per line (default %(default)s)",
    )
    snapshot.add_argument(
        "--expected-revision",
        help="reject the report unless its tested_revision matches",
    )
    ci = sub.add_parser("ci-summary", help="short CI job summary for a report directory")
    ci.add_argument("directory")
    gaps = sub.add_parser(
        "gaps", help="prioritized inventory of unverified commands and options"
    )
    gaps.add_argument("report")
    gaps.add_argument("-o", "--output")
    gaps.add_argument("--format", choices=["json", "markdown"], default="json")
    gaps.add_argument("--inventory", default="data/inventory.tsv")
    gaps.add_argument("--custom-routes", default="data/custom-routes.txt")
    gaps.add_argument("--custom-queue", default="data/custom.tsv")
    gaps.add_argument("--known-differences", default="docs/compatibility.md")
    gap_tickets = sub.add_parser(
        "gap-tickets",
        help="preview (default) or create tickets for reviewed gap records",
    )
    gap_tickets.add_argument("backlog", help="gap backlog JSON from `gaps`")
    gap_tickets.add_argument(
        "--selection",
        help="reviewed-selection JSON; without it nothing is selected",
    )
    gap_tickets.add_argument(
        "--tracker", default=".scratch/compatibility-gaps",
        help="follow-up tracker directory (default %(default)s)",
    )
    gap_tickets.add_argument(
        "--existing-tracker", default=".scratch/roci-improvements",
        help="approved tracker matched against (default %(default)s)",
    )
    gap_tickets.add_argument(
        "--apply", action="store_true",
        help="create the previewed additions (requires --selection)",
    )
    gap_tickets.add_argument("--format", choices=["text", "json"], default="text")
    args = parser.parse_args(argv)
    if args.command == "gap-tickets":
        try:
            if args.apply and not args.selection:
                raise ReportError(
                    "--apply requires --selection naming reviewed records; "
                    "unreviewed gaps never become tickets automatically"
                )
            plan = plan_gap_tickets(
                load_gap_backlog(args.backlog),
                load_selection(args.selection),
                args.tracker,
                args.existing_tracker,
            )
            created = []
            if args.apply and not plan["conflicts"]:
                created = apply_gap_tickets(plan, args.tracker)
        except ReportError as error:
            print(f"error: {error}", file=sys.stderr)
            return 2
        if args.format == "json":
            sys.stdout.write(
                gap_ticket_plan_json(plan, applied=args.apply, created=created)
            )
        else:
            sys.stdout.write(
                render_gap_ticket_plan(plan, applied=args.apply, created=created)
            )
        if plan["conflicts"]:
            if args.apply:
                print(
                    "conflicts present; nothing written", file=sys.stderr
                )
            return 1
        return 0
    if args.command == "compare":
        try:
            baseline = load_report(args.baseline)
            candidate = load_report(args.candidate)
            regressions, improvements = compare_reports(
                baseline, candidate, args.allow_inventory_change
            )
        except ReportError as error:
            print(f"error: {error}", file=sys.stderr)
            return 2
        for line in improvements:
            print(f"improved: {line}")
        for line in regressions:
            print(f"regression: {line}")
        if regressions:
            print(f"{len(regressions)} compatibility regression(s)")
            return 1
        print("no compatibility regressions")
        return 0
    if args.command == "ci-summary":
        sys.stdout.write(ci_summary(args.directory))
        return 0
    try:
        report = load_report(args.report)
        if args.command == "gaps":
            inventory = build_gap_inventory(
                report,
                parse_inventory(_read_text(args.inventory, "inventory")),
                parse_custom_routes(
                    _read_text(args.custom_routes, "custom routes")
                ),
                parse_custom_queue(
                    _read_text(args.custom_queue, "custom queue")
                ),
                parse_known_differences(
                    _read_text(args.known_differences, "known differences")
                ),
            )
            text = (
                render_gap_markdown(inventory)
                if args.format == "markdown"
                else json.dumps(inventory, indent=2) + "\n"
            )
            if args.output:
                with open(args.output, "w", encoding="utf-8") as handle:
                    handle.write(text)
            else:
                sys.stdout.write(text)
            return 0
        if args.command == "snapshot":
            inventory = [
                line.strip()
                for line in _read_text(args.inventory, "inventory").splitlines()
                if line.strip()
            ]
            text = build_snapshot(report, inventory, args.expected_revision)
            if args.output:
                with open(args.output, "w", encoding="utf-8") as handle:
                    handle.write(text)
            else:
                sys.stdout.write(text)
            return 0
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
