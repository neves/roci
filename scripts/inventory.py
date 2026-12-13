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
from oci_cli.dynamic_loader import load_service, load_service_dir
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
