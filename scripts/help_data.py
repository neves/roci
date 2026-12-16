"""Render Click help using the final registered commands, without invoking callbacks."""
import json
import zlib
from pathlib import Path

import click


def collect(command, path, parent, records):
    ctx = command.make_context(path[-1], [], parent=parent, resilient_parsing=True)
    records[" ".join(path)] = command.get_help(ctx) + "\n"
    if isinstance(command, click.Group):
        for name, child in sorted(command.commands.items()):
            collect(child, (*path, name), ctx, records)


def store(service, command, cli, root=None):
    records = {}
    parent = cli.make_context("oci", [], resilient_parsing=True)
    collect(command, (service,), parent, records)
    raw = json.dumps(records, ensure_ascii=False, separators=(",", ":")).encode()
    if str(Path.home()).encode() in raw:
        raise ValueError(f"Home directory leaked in {service} help")
    out = (Path(root) if root is not None else Path(__file__).resolve().parents[1] / "data") / "help"
    out.mkdir(parents=True, exist_ok=True)
    (out / f"{service}.zlib").write_bytes(zlib.compress(raw, 9))
