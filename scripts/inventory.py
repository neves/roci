"""Audit final callback origins and direct SDK calls without executing a command."""
import ast
import inspect
import multiprocessing as mp
from collections import Counter
from functools import lru_cache
from importlib.metadata import version
from textwrap import dedent

import click
from oci_cli.cli import cli
from oci_cli.cli_clients import CLIENT_MAP
from oci_cli.dynamic_loader import load_service
from extract import ROOT, walk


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
    if ".generated." not in module:
        return ["custom", origin, "", "", "", "", "", "custom callback"]
    row = ["generated", origin, "", "", "", "", "", "missing client"]
    tree = ast.parse(dedent(inspect.getsource(callback)))
    clients = set()
    methods = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute):
            if node.func.attr == "build_client" and all(isinstance(a, ast.Constant) for a in node.args[:2]):
                clients.add(tuple(a.value for a in node.args[:2]))
        if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id == "client":
            methods.append((node.lineno, node.attr))
    if not clients:
        return row
    if len(clients) != 1:
        row[-1] = "multiple clients"
        return row
    spec, service = clients.pop()
    row[2:4] = [spec, service]
    client = CLIENT_MAP.get(spec, {}).get(service)
    if client is None:
        row[-1] = "unregistered client"
        return row
    for _, name in sorted(methods):
        if hasattr(client, name):
            verb, response = operation(client, name)
            row[4:] = [name, verb, response, "direct" if verb else "dynamic verb"]
            return row
    row[-1] = "no direct SDK method"
    return row


def audit(service):
    load_service(service)
    return [[" ".join(path), *classify(command)]
            for path, command in walk(cli.commands[service], (service,))
            if not isinstance(command, click.Group)]


def main():
    if version("oci-cli") != "3.98.0" or version("oci") != "2.194.0":
        raise SystemExit("Expected oci-cli 3.98.0 and oci 2.194.0")
    paths = (ROOT / "data/commands.txt").read_text().splitlines()
    services = sorted({p.split()[0] for p in paths})
    with mp.get_context("fork").Pool(3, maxtasksperchild=1) as pool:
        rows = sorted(row for batch in pool.imap_unordered(audit, services) for row in batch)
    assert [row[0] for row in rows] == paths
    header = "command\tkind\tcallback\tspec\tclient\toperation\tverb\tresponse\treason\n"
    (ROOT / "data/inventory.tsv").write_text(header + "".join("\t".join(row)+"\n" for row in rows), encoding="utf-8",newline="\n")
    print(Counter(row[-1] for row in rows))
    print(Counter(row[6] for row in rows))


if __name__ == "__main__":
    main()
