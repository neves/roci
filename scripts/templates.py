"""Capture command and parameter examples from the pinned CLI."""
import json
from pathlib import Path
import zlib

import click
from oci_cli.json_skeleton_utils import generate_input_dict_for_skeleton


def store(service, commands, root=None):
    data = {}
    for path, command in commands:
        if isinstance(command, click.Group):
            continue
        source = next((p for p in command.params if p.name == "from_json"), None)
        if source is None or not hasattr(source.type, "json_input_metadata"):
            continue
        metadata = source.type.json_input_metadata
        ctx = click.Context(command, obj={"input_params_to_complex_types": metadata})
        data[" ".join(path)] = {
            "": generate_input_dict_for_skeleton(ctx),
            **{name: generate_input_dict_for_skeleton(ctx, name) for name in metadata}
        }
    out = (Path(root) if root is not None else Path(__file__).resolve().parents[1] / "data") / "templates"
    out.mkdir(parents=True, exist_ok=True)
    raw = json.dumps(data, separators=(",", ":"), sort_keys=True).encode()
    (out / f"{service}.zlib").write_bytes(zlib.compress(raw, 9))
