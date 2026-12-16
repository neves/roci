"""Audit final callback origins and direct SDK calls without executing a command.

With no arguments this regenerates the accepted ``data/inventory.tsv``
under the pinned reference (``reference-versions.json``, resolved
through ``scripts/reference_versions.py``), asserting the leaf set
still matches ``data/commands.txt``.

``--discover --output PATH`` instead extracts an isolated inventory
for comparison (see ``scripts/inventory_diff.py``): services are
discovered from the running environment itself -- the root Click
group plus the dynamic-loader service mapping -- so a service that
only exists in a candidate release is still found, and nothing is
asserted against the accepted command list. ``--expect-oci-cli`` /
``--expect-sdk`` (both required together) gate the extraction on an
explicit not-yet-accepted candidate pair instead of the accepted
pins; such an extraction refuses to write the accepted inventory.
``--metadata-output PATH`` records the interpreter and distribution
versions the inventory was extracted under, beside the TSV.

Extraction never executes a leaf command, writes its output
atomically (a failed run leaves any previous file untouched and no
partial inventory behind), and rejects duplicate or empty results
before writing.
"""
import argparse
import ast
import inspect
import json
import multiprocessing as mp
import os
import sys
from collections import Counter
from functools import lru_cache
from importlib.metadata import version as _distribution_version
from pathlib import Path
from textwrap import dedent

import click
from oci_cli.cli import cli
from oci_cli.cli_clients import CLIENT_MAP
from oci_cli.dynamic_loader import load_service, load_service_dir, service_mapping
from extract import ROOT, walk
from reference_install import ReferenceInstallError, candidate_versions
from reference_versions import (
    ReferenceVersionError,
    check_installed,
    check_interpreter,
    load_reference_versions,
)

FIELDS = ("command", "kind", "callback", "spec", "client",
          "operation", "verb", "response", "reason")
HEADER = "\t".join(FIELDS) + "\n"
ACCEPTED_INVENTORY = ROOT / "data" / "inventory.tsv"


@lru_cache(None)
def operation(client, method):
    source = dedent(inspect.getsource(getattr(client, method)))
    result = {"response": "Empty"}
    for node in ast.walk(ast.parse(source)):
        if isinstance(node, ast.Assign) and isinstance(node.value, ast.Constant):
            if isinstance(node.targets[0], ast.Name):
                result[node.targets[0].id] = node.value.value
        elif isinstance(node, ast.keyword) and node.arg == "response_type" and isinstance(node.value, ast.Constant):
            result["response"] = node.value.value or "Empty"
    return result.get("method", ""), result["response"]


def classify(command):
    callback = inspect.unwrap(command.callback)
    module = getattr(callback, "__module__", "") or "unknown"
    origin = module + "." + getattr(callback, "__name__", "anonymous")
    kind = "generated" if ".generated." in module else "custom"
    row = [kind, origin, "", "", "", "", "", "missing client" if kind == "generated" else "custom callback"]
    tree = ast.parse(dedent(inspect.getsource(callback)))
    primary = sorted((n.lineno, tuple(arg.value for arg in n.value.args[:2])) for n in ast.walk(tree)
                     if isinstance(n, ast.Assign) and ast.unparse(n.targets[0]) == "client"
                     and isinstance(n.value, ast.Call) and getattr(n.value.func,"attr",None) == "build_client"
                     and len(n.value.args)>=2 and all(isinstance(arg,ast.Constant) for arg in n.value.args[:2]))
    clients = set()
    methods = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
            if node.func.attr == "build_client" and len(node.args)>=2 and all(isinstance(a, ast.Constant) for a in node.args[:2]):
                clients.add(tuple(a.value for a in node.args[:2]))
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id == "client":
            methods.append((node.lineno, node.attr))
    if not clients:
        return row
    if primary and kind == "generated":
        # A later assignment can replace the service client with a work-request client.
        clients = {primary[0][1]}
    if len(clients) != 1:
        row[-1] = "multiple clients"
        return row
    spec, service = clients.pop()
    row[2:4] = [spec, service]
    if kind == "generated" and spec not in CLIENT_MAP:
        load_service_dir(spec)
    client = CLIENT_MAP.get(spec, {}).get(service)
    if client is None:
        row[-1] = "unregistered client"
        return row
    for _, name in sorted(methods):
        if hasattr(client, name):
            verb, response = operation(client, name)
            reason = "custom SDK call" if kind == "custom" else "direct"
            row[4:] = [name, verb, response, reason if verb else "dynamic verb"]
            return row
    row[-1] = "no direct SDK method"
    return row


def audit(service):
    load_service(service)
    root = cli.commands.get(service)
    if root is None:
        # A service-mapping entry that registers no root command
        # (for example `occ` in the accepted reference) contributes
        # no leaves, exactly as scripts/extract.py treats it.
        return []
    return [[" ".join(path), *classify(command)]
            for path, command in walk(root, (service,))
            if not isinstance(command, click.Group)]


def discover_services():
    """Top-level names this environment can load, accepted or not."""
    return sorted(set(cli.commands) | set(service_mapping))


def extract_rows(services):
    with mp.get_context("fork").Pool(3, maxtasksperchild=1) as pool:
        return sorted(row for batch in pool.imap_unordered(audit, services)
                      for row in batch)


def _write_atomically(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    staging = path.parent / f".{path.name}.tmp-{os.getpid()}"
    try:
        staging.write_text(text, encoding="utf-8", newline="\n")
        os.replace(staging, path)
    except BaseException:
        staging.unlink(missing_ok=True)
        raise


def _metadata(versions, rows):
    return {
        "schema_version": 1,
        "kind": "command-inventory",
        "python": ".".join(str(part) for part in sys.version_info[:3]),
        "oci_cli": _distribution_version("oci-cli"),
        "sdk": _distribution_version("oci"),
        "expected": {"python": versions.python,
                     "oci_cli": versions.oci_cli, "sdk": versions.sdk},
        "interpreter": sys.executable,
        "commands": len(rows),
    }


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Extract the leaf-command inventory (callback "
                    "origins and direct SDK routing) from the "
                    "interpreter running this script, without "
                    "executing any leaf command")
    parser.add_argument(
        "--output", type=Path, default=None,
        help="inventory TSV to write (default: the accepted "
             "data/inventory.tsv; isolated comparisons pass a path "
             "under ignored target/ space)")
    parser.add_argument(
        "--discover", action="store_true",
        help="discover services from this environment (root group "
             "plus service mapping) instead of asserting against "
             "the accepted data/commands.txt; required for a "
             "candidate, whose added services the accepted list "
             "cannot name")
    parser.add_argument(
        "--expect-oci-cli", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI CLI version this interpreter "
             "must hold; requires --expect-sdk and never writes "
             "the accepted inventory")
    parser.add_argument(
        "--expect-sdk", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI SDK (oci) version paired "
             "with --expect-oci-cli")
    parser.add_argument(
        "--metadata-output", type=Path, default=None,
        help="also write JSON version metadata for the extraction "
             "to this path")
    args = parser.parse_args(argv)
    if (args.expect_oci_cli is None) != (args.expect_sdk is None):
        parser.error("--expect-oci-cli and --expect-sdk must be "
                     "given together")
    output = args.output if args.output is not None \
        else ACCEPTED_INVENTORY
    try:
        accepted = load_reference_versions()
        if args.expect_oci_cli is not None:
            versions = candidate_versions(
                accepted, args.expect_oci_cli, args.expect_sdk)
            if output.resolve() == ACCEPTED_INVENTORY.resolve():
                raise ReferenceInstallError(
                    "a candidate inventory must not overwrite the "
                    f"accepted {ACCEPTED_INVENTORY}; pass an "
                    "isolated --output")
        else:
            versions = accepted
        check_interpreter(versions)
        check_installed(versions)
    except (ReferenceVersionError, ReferenceInstallError) as error:
        raise SystemExit(str(error)) from error
    if args.discover:
        services = discover_services()
        expected_paths = None
    else:
        expected_paths = (ROOT / "data/commands.txt") \
            .read_text().splitlines()
        services = sorted({p.split()[0] for p in expected_paths})
    rows = extract_rows(services)
    if not rows:
        raise SystemExit(
            "inventory extraction found no leaf commands; refusing "
            "to write an empty inventory")
    paths = [row[0] for row in rows]
    duplicates = sorted(path for path, count
                        in Counter(paths).items() if count > 1)
    if duplicates:
        raise SystemExit(
            "inventory extraction produced duplicate command "
            f"path(s): {', '.join(duplicates[:10])}"
            + (f" and {len(duplicates) - 10} more"
               if len(duplicates) > 10 else ""))
    if expected_paths is not None and paths != expected_paths:
        raise SystemExit(
            f"inventory leaf set differs from data/commands.txt "
            f"({len(paths)} extracted, {len(expected_paths)} "
            "recorded); accepted inventory left untouched")
    _write_atomically(
        output, HEADER + "".join("\t".join(row) + "\n" for row in rows))
    if args.metadata_output is not None:
        _write_atomically(
            args.metadata_output,
            json.dumps(_metadata(versions, rows),
                       indent=2, sort_keys=True) + "\n")
    print(Counter(row[-1] for row in rows))
    print(Counter(row[6] for row in rows))
    print(f"wrote {len(rows)} commands to {output}")


if __name__ == "__main__":
    main()
