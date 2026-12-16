"""Capture Click parameter names and callbacks after CLI overrides."""
import inspect
import json
import zlib
from pathlib import Path

import click


def option(param):
    callback = getattr(param, "callback", None)
    closure = inspect.getclosurevars(callback).nonlocals if inspect.isfunction(callback) else {}
    info = {"name": param.name, "flags": param.opts, "type": param.type.name}
    if param.required or closure.get("required") or (getattr(param, "help", "") or "").endswith(" [required]"):
        info["required"] = True
    if param.multiple:
        info["multiple"] = True
    if getattr(param, "is_flag", False):
        info["flag"] = True
    if isinstance(param.type, click.IntRange):
        info["min"] = param.type.min
        info["max"] = param.type.max
        info["range"] = param.type._describe_range()
    if isinstance(param.type, click.Choice):
        info["choices"] = list(param.type.choices)
    return info


def store(service, commands, root=None):
    data = {" ".join(path): [option(p) for p in command.params if p.name != "help"]
            for path, command in commands if not isinstance(command, click.Group)}
    out = (Path(root) if root is not None else Path(__file__).resolve().parents[1] / "data") / "parameters"
    out.mkdir(parents=True, exist_ok=True)
    raw = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()
    (out / f"{service}.zlib").write_bytes(zlib.compress(raw, 9))
