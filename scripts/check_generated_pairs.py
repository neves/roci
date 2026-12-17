#!/usr/bin/env python3
"""Validate generated operation / replay-case consistency.

Checks the checked-in generated streams against each other and the
pinned inventory, independently of generation (nothing is
regenerated):

- Both streams (`data/generated.tsv`, `tests/generated.tsv`) are
  validated independently before lookup tables are built: unique,
  strictly ordered canonical command paths, one tab-separated JSON
  object per line, required fields with sane types.
- Exact pairing within the generated set: every operation has
  exactly one replay case and vice versa; mismatches report both
  sides.
- The generator's method/success/path rules (scripts/
  publish_cases.py): case exit status is success, the effective
  request method equals the operation method (for multi-step
  `lookup_rover_node` cases the effective request is the last
  page), and request paths are absolute.
- Identities reconcile with `data/inventory.tsv`: generated
  operations/cases must be pinned leaves; a generated inventory
  leaf without a generated pair must be explained by a hand-written
  manifest case or a `data/gaps.tsv` record. Custom routes may
  reuse generated operations; an unrelated custom route is never
  counted as a missing generated pair, and not every inventory
  entry must be generated.

This establishes structural consistency only; reference correctness
of the expectations belongs to scripts/golden_integrity.py.
"""
import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
METHODS = {"GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"}


def parse_stream(text, label):
    """Validate one TSV stream; return ({name: record}, errors)."""
    records = {}
    errors = []
    previous = None
    for number, line in enumerate(text.splitlines(), start=1):
        if not line.strip():
            errors.append(f"{label}:{number}: blank line in generated stream")
            continue
        if "\t" not in line:
            errors.append(f"{label}:{number}: malformed record (no tab separator)")
            continue
        name, payload = line.split("\t", 1)
        if not name or name != " ".join(name.split()):
            errors.append(f"{label}:{number}: non-canonical command path {name!r}")
        if previous is not None and name <= previous:
            if name == previous:
                errors.append(f"{label}:{number}: duplicate key {name!r}")
            else:
                errors.append(
                    f"{label}:{number}: unsorted path {name!r} after {previous!r}"
                )
        previous = name
        try:
            record = json.loads(payload)
        except json.JSONDecodeError as error:
            errors.append(f"{label}:{number}: malformed JSON for {name!r}: {error}")
            continue
        if not isinstance(record, dict):
            errors.append(f"{label}:{number}: record for {name!r} is not an object")
            continue
        records[name] = record
    return records, errors


def validate_operation(name, operation, label):
    errors = []
    if operation.get("method") not in METHODS:
        errors.append(f"{label}#{name}: invalid method {operation.get('method')!r}")
    if not str(operation.get("path", "")).startswith("/"):
        errors.append(f"{label}#{name}: operation path is not absolute")
    for field in ("service", "domain", "name", "response"):
        if not isinstance(operation.get(field), str) or not operation[field]:
            errors.append(f"{label}#{name}: missing {field}")
    for field in ("body", "headers", "model", "path_params", "query"):
        if not isinstance(operation.get(field), list):
            errors.append(f"{label}#{name}: {field} is not a list")
    return errors


def validate_case(name, case, label):
    errors = []
    argv = case.get("argv")
    words = name.split()
    if not isinstance(argv, list) or argv[: len(words)] != words:
        errors.append(f"{label}#{name}: argv does not start with the command path")
    if case.get("exitCode") != 0:
        errors.append(
            f"{label}#{name}: generated case exitCode "
            f"{case.get('exitCode')!r} is not the success rule (0)"
        )
    for field in ("stdout", "stderr"):
        if not isinstance(case.get(field), str):
            errors.append(f"{label}#{name}: {field} is not a string")
    request = case.get("request")
    if not isinstance(request, dict):
        errors.append(f"{label}#{name}: request is not an object")
    else:
        if not str(request.get("path", "")).startswith("/"):
            errors.append(f"{label}#{name}: request path is not absolute")
        if "reply" not in request:
            errors.append(f"{label}#{name}: request has no reply")
    return errors


def effective_method(operation, case):
    """Generator rule: multi-step lookup cases end on a later page."""
    request = case["request"]
    method = request.get("method", "GET")
    if operation.get("lookup_rover_node") and request.get("pages"):
        method = request["pages"][-1].get("method", "GET")
    return method


def check(operations_text, cases_text, inventory, custom_routes, hand_leaves, gaps):
    """Return (errors, summary). inventory: {name: kind}."""
    operations, errors = parse_stream(operations_text, "data/generated.tsv")
    cases, case_errors = parse_stream(cases_text, "tests/generated.tsv")
    errors += case_errors
    for name, operation in operations.items():
        errors += validate_operation(name, operation, "data/generated.tsv")
    for name, case in cases.items():
        errors += validate_case(name, case, "tests/generated.tsv")

    for name in sorted(operations.keys() - cases.keys()):
        errors.append(
            f"missing case: operation {name!r} in data/generated.tsv "
            "has no replay case in tests/generated.tsv"
        )
    for name in sorted(cases.keys() - operations.keys()):
        errors.append(
            f"extra case: replay case {name!r} in tests/generated.tsv "
            "has no operation in data/generated.tsv"
        )
    for name in sorted(operations.keys() & cases.keys()):
        operation, case = operations[name], cases[name]
        if isinstance(case.get("request"), dict):
            method = effective_method(operation, case)
            if operation.get("method") != method:
                errors.append(
                    f"method drift: {name!r} operation method "
                    f"{operation.get('method')} != effective case "
                    f"request method {method}"
                )

    for name in sorted(operations.keys() | cases.keys()):
        if name not in inventory:
            errors.append(f"unknown identity: {name!r} is not in the pinned inventory")
    explained = hand_leaves | gaps
    for name, kind in sorted(inventory.items()):
        if kind == "generated" and name not in operations and name not in explained:
            errors.append(
                f"unexplained generated leaf: {name!r} has no generated "
                "pair, hand-written manifest case, or gaps record"
            )
    summary = {
        "operations": len(operations),
        "cases": len(cases),
        "inventory": len(inventory),
        "custom_routes_reusing_generated": len(custom_routes & operations.keys()),
        "custom_routes_without_generated": len(custom_routes - operations.keys()),
        "hand_written_generated_leaves": len(
            hand_leaves & {n for n, k in inventory.items() if k == "generated"}
        ),
    }
    return errors, summary


def read_inventory(root):
    inventory = {}
    path = root / "data/inventory.tsv"
    if path.exists():
        for line in path.read_text().splitlines()[1:]:
            parts = line.split("\t")
            if len(parts) >= 2:
                inventory[parts[0]] = parts[1]
    return inventory


def read_hand_leaves(root):
    path = root / "tests/cases/manifest.json"
    if not path.exists():
        return set()
    return {
        entry["key"]
        for entry in json.loads(path.read_text())
        if entry.get("kind") == "leaf"
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", default=str(ROOT))
    args = parser.parse_args(argv)
    root = Path(args.root).resolve()
    operations_text = (root / "data/generated.tsv").read_text()
    cases_text = (root / "tests/generated.tsv").read_text()
    custom_routes = set()
    routes_file = root / "data/custom-routes.txt"
    if routes_file.exists():
        custom_routes = {
            line.strip() for line in routes_file.read_text().splitlines() if line.strip()
        }
    gaps = set()
    gaps_file = root / "data/gaps.tsv"
    if gaps_file.exists():
        gaps = {
            line.split("\t", 1)[0]
            for line in gaps_file.read_text().splitlines()
            if line.strip()
        }
    errors, summary = check(
        operations_text,
        cases_text,
        read_inventory(root),
        custom_routes,
        read_hand_leaves(root),
        gaps,
    )
    print(
        "generated pairs: {operations} operations, {cases} cases, "
        "{inventory} inventory leaves, {custom_routes_reusing_generated} "
        "custom routes reusing generated operations, "
        "{custom_routes_without_generated} custom routes without a "
        "generated pair (not missing), {hand_written_generated_leaves} "
        "hand-written generated leaves".format(**summary)
    )
    if errors:
        for error in errors[:50]:
            print(f"error: {error}", file=sys.stderr)
        if len(errors) > 50:
            print(f"error: ... and {len(errors) - 50} more", file=sys.stderr)
        print(
            f"generated pair check failed with {len(errors)} error(s)",
            file=sys.stderr,
        )
        return 1
    print("generated operation/fixture consistency OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
