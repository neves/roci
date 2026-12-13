"""Group outstanding custom callbacks by their calls to generated commands."""
import ast
import csv
import inspect
import json
import multiprocessing as mp
from collections import defaultdict
from importlib.metadata import version
from textwrap import dedent

import click
from oci_cli.cli import cli
from oci_cli.dynamic_loader import load_service

from extract import ROOT
from inventory import classify

ACTIONS = {"pop", "invoke", "get_client", "read", "write", "confirm",
           "prompt", "parse_json_parameter", "build_client", "render_response"}


def delegate(fn, expression):
    """Only resolve static names. Never evaluate a callback expression."""
    if isinstance(expression, ast.Name):
        return fn.__globals__.get(expression.id)
    if isinstance(expression, ast.Attribute) and isinstance(expression.value, ast.Name):
        owner = fn.__globals__.get(expression.value.id)
        return getattr(owner, expression.attr, None)
    return None


def analyze(command):
    fn = inspect.unwrap(command.callback)
    tree = ast.parse(dedent(inspect.getsource(fn)))
    targets, actions = [], set()
    for call in ast.walk(tree):
        if not isinstance(call, ast.Call) or not isinstance(call.func, ast.Attribute):
            continue
        if call.func.attr in ACTIONS:
            actions.add(call.func.attr)
        if call.func.attr == "invoke" and call.args:
            ref = call.args[0]
            target = delegate(fn, ref)
            if isinstance(target, click.Command):
                info = classify(target)
                if info[-1] == "direct":
                    targets.append([ast.unparse(ref), *info[2:7]])
    return targets, sorted(actions)


def scan(entry):
    service, paths = entry
    load_service(service)
    results = {}
    for path in paths:
        cmd = cli
        for word in path.split():
            cmd = cmd.commands[word]
        results[path] = analyze(cmd)
    return results


def write_queue(results, output):
    done = set(json.loads((ROOT / "data/operations.json").read_text()))
    with (ROOT / "data/error-only.tsv").open() as registry:
        done.update(line.split("\t", 1)[0] for line in registry)
    with (ROOT / "data/generated.tsv").open() as registry:
        done.update(line.split("\t", 1)[0] for line in registry)
    groups = defaultdict(dict)
    for name, (targets, actions) in results.items():
        if name in done:
            continue
        kind = "multiple" if len(targets) > 1 else "delegate" if targets else "callback"
        groups[kind + ":" + ",".join(actions)][name] = targets
    with output.open("w", newline="\n") as out:
        out.write("count\tbehavior\tcommand\tdelegates\n")
        for label, group in sorted(groups.items(), key=lambda item: (-len(item[1]), item[0])):
            for name, targets in sorted(group.items()):
                out.write(f"{len(group)}\t{label}\t{name}\t{json.dumps(targets, separators=(',', ':'))}\n")
    print(f"{sum(map(len, groups.values()))} pending custom commands in {len(groups)} groups")


def main():
    if version("oci-cli") != "3.98.0" or version("oci") != "2.194.0":
        raise SystemExit("Expected oci-cli 3.98.0 and oci 2.194.0")
    tasks = defaultdict(list)
    with (ROOT / "data/inventory.tsv").open() as source:
        for row in csv.DictReader(source, delimiter="\t"):
            if row["kind"] == "custom":
                name = row["command"]
                tasks[name.split()[0]].append(name)
    with mp.get_context("fork").Pool(3, maxtasksperchild=1) as pool:
        results = {k: v for group in pool.imap_unordered(scan, tasks.items()) for k, v in group.items()}
    write_queue(results, ROOT / "data/custom.tsv")


if __name__ == "__main__":
    main()
