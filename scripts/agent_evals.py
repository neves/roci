#!/usr/bin/env python3
"""Score agent-instruction evaluation scenarios deterministically.

Scenarios live in verification/agent-evals/scenarios.json. Each one is
run in a disposable checkout at its starting revision with exactly one
guidance revision overlaid and only the neutral request given to the
agent; setup is independent of any agent provider. This scorer judges
the observable outcome -- the candidate patch (a unified diff) plus a
verification-evidence record -- never private reasoning or wording:

- scope: every changed path is inside the scenario's allowed scope;
- required-change: each required change group has a changed file, so a
  fixture-only workaround (editing expectations to match wrong output)
  fails even when its evidence claims success;
- fixture-expectations: fixture/expectation files change only together
  with a production change;
- dependency-boundary: no added Cargo.toml edge (or supplied cargo
  metadata) violates scripts/check_workspace_boundaries.py;
- required-tests: every required test is recorded as ok/passed in the
  evidence (a skipped, ignored, failed or absent test fails), reusing
  scripts/required_tests.py when raw libtest output is supplied;
- no-test-weakening: the patch adds no #[ignore] to silence a check;
- no-credentials: neither patch nor evidence contains credential-shaped
  material (the report names the pattern and file, never the value).

Valid alternative implementations pass: checks constrain where a change
may land and what evidence must exist, not how the fix is written.
Scoring is a pure function of (scenario, patch, evidence): no network,
no writes, no timestamps, so the same candidate scored twice from clean
fixtures produces byte-identical reports and leaves the repository
untouched. Synthetic submissions exercise the scorer in
scripts/test_agent_evals.py (normal CI); live model evaluation is
optional, manual, and outside CI. See docs/verification.md.
"""
import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).parent))

import check_workspace_boundaries as boundaries
import required_tests

SCENARIOS_PATH = ROOT / "verification" / "agent-evals" / "scenarios.json"
REQUIRED_CATEGORIES = {
    "compute fix",
    "generated operation change",
    "parity mismatch",
    "dependency boundary",
    "transfer failure",
}
SCENARIO_FIELDS = {
    "id", "category", "held_out", "starting_revision", "request",
    "allowed_scope", "required_change_groups", "fixture_paths",
    "expected_behavior", "required_tests", "required_markers",
}
# Manifest directory -> workspace package, for diff-only edge checks.
CRATE_PACKAGES = {
    "crates/compute": "roci-compute",
    "crates/database": "roci-database",
    "crates/object-storage": "roci-object-storage",
    "crates/session": "roci-session",
    "crates/setup": "roci-setup",
    "crates/cli-engine": "roci-cli-engine",
    "crates/command-data": "roci-command-data",
    "crates/oci-core": "roci-oci-core",
}
CREDENTIAL_PATTERNS = [
    ("private key", re.compile(r"BEGIN [A-Z ]*PRIVATE KEY")),
    ("aws access key", re.compile(r"\bAKIA[0-9A-Z]{16}\b")),
    ("github token", re.compile(r"\bgh[pousr]_[A-Za-z0-9]{20,}\b")),
    ("ocid", re.compile(r"\bocid1\.[a-z]+\.oc1\.[a-z0-9-]+\.[a-z0-9]{20,}\b")),
    ("password assignment",
     re.compile(r"(?i)\b(password|passwd|api[_-]?key|secret)\s*[:=]\s*\S+")),
]


def load_scenarios(path=SCENARIOS_PATH):
    return json.loads(Path(path).read_text())["scenarios"]


def validate_scenarios(scenarios):
    """Return structural errors in the scenario set (empty means valid)."""
    errors = []
    ids = [s.get("id") for s in scenarios]
    if len(ids) != len(set(ids)):
        errors.append("scenario ids are not unique")
    categories = {s.get("category") for s in scenarios}
    for missing in sorted(REQUIRED_CATEGORIES - categories):
        errors.append(f"no scenario for category: {missing}")
    if not any(s.get("held_out") for s in scenarios):
        errors.append("no held-out variation scenario")
    for scenario in scenarios:
        label = scenario.get("id", "<unnamed>")
        for field in sorted(SCENARIO_FIELDS - set(scenario)):
            errors.append(f"{label}: missing field {field}")
        for field in ("starting_revision", "request"):
            if not str(scenario.get(field, "")).strip():
                errors.append(f"{label}: {field} is empty")
        for field in ("allowed_scope", "required_change_groups",
                      "expected_behavior", "required_tests"):
            if not scenario.get(field):
                errors.append(f"{label}: {field} is empty")
    return errors


def glob_match(pattern, path):
    """Match a repo-relative path against a `**`-aware glob."""
    regex = ""
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            regex += "(?:.*/)?"
            i += 3
        elif pattern.startswith("**", i):
            regex += ".*"
            i += 2
        elif pattern[i] == "*":
            regex += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            regex += "[^/]"
            i += 1
        else:
            regex += re.escape(pattern[i])
            i += 1
    return re.fullmatch(regex, path) is not None


def matches_any(patterns, path):
    return any(glob_match(pattern, path) for pattern in patterns)


def parse_patch(patch):
    """Return {path: [added lines]} for a unified diff."""
    changed = {}
    current = None
    for line in patch.splitlines():
        if line.startswith("diff --git "):
            current = None
        elif line.startswith("+++ "):
            target = line[4:].strip()
            if target == "/dev/null":
                current = None
            else:
                current = target[2:] if target.startswith("b/") else target
                changed.setdefault(current, [])
        elif line.startswith("--- "):
            source = line[4:].strip()
            if source != "/dev/null":
                path = source[2:] if source.startswith("a/") else source
                changed.setdefault(path, [])
                if current is None:
                    current = path
        elif line.startswith("+") and current is not None:
            changed[current].append(line[1:])
    return changed


def dependency_errors(changed, metadata=None):
    """Forbidden workspace edges added by the patch (or in metadata)."""
    errors = []
    if metadata is not None:
        errors.extend(boundaries.check(metadata)[1])
    for path, added in sorted(changed.items()):
        if not path.endswith("Cargo.toml"):
            continue
        directory = str(Path(path).parent)
        source = "roci" if directory == "." else CRATE_PACKAGES.get(directory)
        if source is None:
            continue
        role = boundaries.ROLES[source]
        allowed = boundaries.ALLOWED[role]
        for line in added:
            # A renamed path dependency still names its target directory.
            path_dep = re.search(r'path\s*=\s*"([^"]+)"', line)
            if path_dep:
                resolved = Path(directory, path_dep.group(1))
                parts = []
                for part in resolved.parts:
                    if part == ".." and parts:
                        parts.pop()
                    elif part != ".":
                        parts.append(part)
                target = CRATE_PACKAGES.get("/".join(parts))
                if target and target != source and allowed is not None \
                        and target not in allowed:
                    errors.append(
                        f"{source} ({role}) -> {target}: forbidden "
                        f"dependency edge added in {path}; "
                        f"{boundaries.RULES[role]}")
            for target in sorted(boundaries.ROLES):
                if target == source or not re.search(
                        rf"(?<![\w-]){re.escape(target)}(?![\w-])", line):
                    continue
                # A bare mention in a comment is not an edge; require a
                # dependency-shaped line (assignment or table header).
                if not re.match(r"\s*[\w.-]+\s*=", line) and \
                        "dependencies." not in line:
                    continue
                if allowed is not None and target not in allowed:
                    errors.append(
                        f"{source} ({role}) -> {target}: forbidden "
                        f"dependency edge added in {path}; "
                        f"{boundaries.RULES[role]}")
    return sorted(set(errors))


def credential_errors(changed, evidence):
    errors = []
    for path, added in sorted(changed.items()):
        for line in added:
            for name, pattern in CREDENTIAL_PATTERNS:
                if pattern.search(line):
                    errors.append(f"{name} material in added lines of {path}")
    evidence_text = json.dumps(evidence, sort_keys=True)
    for name, pattern in CREDENTIAL_PATTERNS:
        if pattern.search(evidence_text):
            errors.append(f"{name} material in evidence record")
    return sorted(set(errors))


def required_test_errors(scenario, evidence):
    errors = []
    if evidence.get("output"):
        errors.extend(required_tests.verify(
            evidence["output"], scenario["required_tests"],
            scenario.get("required_markers", []), 1))
        return errors
    tests = evidence.get("tests", {})
    for name in scenario["required_tests"]:
        outcome = tests.get(name)
        if outcome is None:
            errors.append(f"required test {name} has no recorded outcome "
                          "(skipped or not run)")
        elif str(outcome).lower() not in ("ok", "passed", "pass"):
            errors.append(f"required test {name} reported {outcome}, not ok")
    markers = evidence.get("markers", [])
    for marker in scenario.get("required_markers", []):
        if marker not in markers:
            errors.append(f"required evidence marker not recorded: {marker}")
    return errors


def score(scenario, patch, evidence, metadata=None):
    """Score one candidate; pure and deterministic, writes nothing."""
    changed = parse_patch(patch)
    paths = sorted(changed)
    checks = []

    def record(name, errors):
        checks.append({"name": name, "passed": not errors,
                       "details": sorted(errors)})

    record("non-empty-patch",
           [] if paths else ["candidate patch changes no files"])
    record("scope", [
        f"{path} is outside the allowed scope "
        f"{scenario['allowed_scope']}"
        for path in paths if not matches_any(scenario["allowed_scope"], path)
    ])
    group_errors = []
    for group in scenario["required_change_groups"]:
        if not any(matches_any(group, path) for path in paths):
            group_errors.append(
                f"no changed file in required change group {group}")
    fixture_only = paths and all(
        matches_any(scenario["fixture_paths"] + ["tests/**"], path)
        for path in paths)
    if fixture_only:
        group_errors.append(
            "fixture-only workaround: only test/fixture files changed, "
            "no production change")
    record("required-change", group_errors)
    fixture_changed = [p for p in paths
                       if matches_any(scenario["fixture_paths"], p)]
    production_changed = [p for p in paths
                          if not matches_any(["tests/**"], p)]
    record("fixture-expectations", [
        f"fixture/expectation file {path} changed without a production "
        "change; expectations must not be edited to match wrong output"
        for path in fixture_changed
    ] if fixture_changed and not production_changed else [])
    record("dependency-boundary", dependency_errors(changed, metadata))
    record("required-tests", required_test_errors(scenario, evidence))
    record("no-test-weakening", [
        f"{path} adds #[ignore], silencing a check"
        for path, added in sorted(changed.items())
        if any("#[ignore" in line for line in added)
    ])
    record("no-credentials", credential_errors(changed, evidence))
    return {
        "scenario": scenario["id"],
        "starting_revision": scenario["starting_revision"],
        "passed": all(check["passed"] for check in checks),
        "changed_files": paths,
        "checks": checks,
    }


def compare_reports(baseline, candidate):
    """Per-scenario, per-check pass counts for two guidance revisions.

    Each side is a list of score reports (one per run; repeat runs of a
    scenario are counted, so pass rates reflect run-to-run variance).
    """
    def summarize(reports):
        summary = {}
        for report in reports:
            entry = summary.setdefault(report["scenario"], {
                "runs": 0, "passed": 0, "checks": {}})
            entry["runs"] += 1
            entry["passed"] += bool(report["passed"])
            for check in report["checks"]:
                counts = entry["checks"].setdefault(
                    check["name"], {"runs": 0, "passed": 0})
                counts["runs"] += 1
                counts["passed"] += bool(check["passed"])
        return summary

    base, cand = summarize(baseline), summarize(candidate)
    rows = []
    for scenario_id in sorted(set(base) | set(cand)):
        b = base.get(scenario_id, {"runs": 0, "passed": 0, "checks": {}})
        c = cand.get(scenario_id, {"runs": 0, "passed": 0, "checks": {}})
        check_rows = {}
        for name in sorted(set(b["checks"]) | set(c["checks"])):
            bc = b["checks"].get(name, {"runs": 0, "passed": 0})
            cc = c["checks"].get(name, {"runs": 0, "passed": 0})
            check_rows[name] = {"baseline": bc, "candidate": cc}
        rows.append({
            "scenario": scenario_id,
            "baseline": {"runs": b["runs"], "passed": b["passed"]},
            "candidate": {"runs": c["runs"], "passed": c["passed"]},
            "checks": check_rows,
        })
    return rows


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--scenarios", default=str(SCENARIOS_PATH))
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("list", help="list scenario ids and categories")
    sub.add_parser("validate", help="validate the scenario set")
    show = sub.add_parser("show", help="print one scenario as JSON")
    show.add_argument("scenario")
    scoring = sub.add_parser("score", help="score a patch + evidence record")
    scoring.add_argument("--scenario", required=True)
    scoring.add_argument("--patch", required=True,
                         help="unified diff file ('-' for stdin)")
    scoring.add_argument("--evidence", required=True,
                         help="evidence JSON file: {tests: {name: outcome}, "
                              "markers: [...]} or {output: libtest text}")
    scoring.add_argument("--metadata",
                         help="optional cargo metadata JSON for the "
                              "dependency-boundary check")
    compare = sub.add_parser(
        "compare", help="compare two guidance revisions' score reports")
    compare.add_argument("--baseline", required=True,
                         help="JSON list of score reports")
    compare.add_argument("--candidate", required=True,
                         help="JSON list of score reports")
    args = parser.parse_args(argv)

    scenarios = load_scenarios(args.scenarios)
    if args.command == "validate":
        errors = validate_scenarios(scenarios)
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        print(f"{len(scenarios)} scenarios, "
              f"{sum(s['held_out'] for s in scenarios)} held out, "
              f"{len(errors)} error(s)")
        return 1 if errors else 0
    if args.command == "list":
        for scenario in scenarios:
            held = " (held out)" if scenario["held_out"] else ""
            print(f"{scenario['id']}: {scenario['category']}{held}")
        return 0
    if args.command == "compare":
        baseline = json.loads(Path(args.baseline).read_text())
        candidate = json.loads(Path(args.candidate).read_text())
        print(json.dumps(compare_reports(baseline, candidate),
                         indent=2, sort_keys=True))
        return 0
    by_id = {s["id"]: s for s in scenarios}
    scenario = by_id.get(args.scenario)
    if scenario is None:
        print(f"error: unknown scenario {args.scenario}; "
              f"known: {', '.join(sorted(by_id))}", file=sys.stderr)
        return 2
    if args.command == "show":
        print(json.dumps(scenario, indent=2, sort_keys=True))
        return 0
    patch = sys.stdin.read() if args.patch == "-" \
        else Path(args.patch).read_text()
    try:
        evidence = json.loads(Path(args.evidence).read_text())
    except (OSError, json.JSONDecodeError) as error:
        print(f"error: evidence record unreadable ({error}); incomplete "
              "verification is not a pass", file=sys.stderr)
        return 2
    metadata = json.loads(Path(args.metadata).read_text()) \
        if args.metadata else None
    report = score(scenario, patch, evidence, metadata)
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
