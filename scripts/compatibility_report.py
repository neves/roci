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
    args = parser.parse_args(argv)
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
