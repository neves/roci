"""Walk the final Click tree offline, after all service overrides have run."""
from importlib.metadata import version
from pathlib import Path
import sys
import subprocess
import zlib

import click
import help_data
import parameters
import templates
import operations
from oci_cli.cli import cli
from oci_cli.custom_types.cli_datetime import CliDatetime
from oci_cli.dynamic_loader import load_service, service_mapping
import multiprocessing as mp

ROOT = Path(__file__).resolve().parents[1]


def walk(command, path=()):
    yield path, command
    if isinstance(command, click.Group):
        for name, child in sorted(command.commands.items()):
            yield from walk(child, (*path, name))


def inventory(service):
    # Each service mutates the root group. Isolate it exactly as an invocation does.
    load_service(service)
    command=cli.commands.get(service)
    if command is None:
        return []
    parameters.store(service, walk(command, (service,)))
    templates.store(service, walk(command, (service,)))
    help_data.store(service, command, cli)
    return [" ".join(path) for path, node in walk(command,(service,))
            if not isinstance(node,click.Group)]


def main():
    if sys.version_info[:2] != (3, 12) or version("oci-cli") != "3.98.0" or version("oci") != "2.194.0":
        raise SystemExit("Expected Python 3.12, oci-cli 3.98.0 and oci 2.194.0")
    operations.store()
    (ROOT / "data/datetime.txt").write_text(CliDatetime.VALID_DATETIME_EXCEPTION_MESSAGE.rstrip(), encoding="utf-8", newline="\n")
    options = sorted(f"{name} {'flag' if param.is_flag else 'value'}\n"
                     for param in cli.params for name in param.opts + param.secondary_opts)
    (ROOT / "data/global-options.txt").write_text("".join(options), encoding="utf-8", newline="\n")
    output=subprocess.check_output([Path(sys.executable).with_name("oci"), "--help"])
    (ROOT / "data/root.zlib").write_bytes(zlib.compress(output, 9))
    names=sorted(set(cli.commands) | set(service_mapping))
    context=mp.get_context("fork" if sys.platform=="linux" else "spawn")
    with context.Pool(2,maxtasksperchild=1) as pool:
        leaves=sorted(key for group in pool.imap(inventory,names) for key in group)
    if len(set(leaves)) != 9397 or len(leaves) != len(set(leaves)):
        raise SystemExit(f"Unexpected command count: {len(leaves)}")
    (ROOT / "data/commands.txt").write_text("\n".join(leaves) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
