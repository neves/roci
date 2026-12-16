#!/usr/bin/env python3
"""Compare command inventories between accepted and candidate references.

Identifies added, removed and rerouted leaf commands between the
accepted reference (``reference-versions.json``, resolved through
``scripts/reference_versions.py``) and an explicitly selected,
not-yet-accepted candidate provisioned by
``scripts/reference_install.py``. The candidate is never accepted,
promoted or written into the pins by this tool, and the accepted
inventory (``data/inventory.tsv``) is never touched.

Environment mode (the default) gates each side before extracting:
the accepted side must match the pins exactly
(``reference_install.install(..., check_only=True)``) and a candidate
side must pass ``require_candidate_ready`` against its recorded
metadata. It then runs the existing extraction
(``scripts/inventory.py --discover``) under each side's explicit
``bin/python`` interpreter -- never shell activation -- into isolated
outputs under the work directory (default
``target/inventory-diff/<accepted>-vs-<candidate>/``, ignored build
space), with a clean environment and an isolated ``HOME`` per side.
Discovery comes from each environment itself, so a service that only
exists in the candidate is found. Pointing both sides at the same
candidate (``--accepted-venv`` / ``--accepted-oci-cli`` /
``--accepted-sdk``) compares an environment to itself.

File mode (``--accepted-inventory`` + ``--candidate-inventory``,
with optional ``--accepted-metadata`` / ``--candidate-metadata``
sidecars as written by ``inventory.py --metadata-output``) compares
two already-extracted inventories without running either
environment.

Comparison joins on exact canonical command paths. Route metadata
(``kind``, ``callback``, ``spec``, ``client``, ``operation``,
``verb``, ``response``, ``reason``) is compared separately, so a
command present on both sides with different routing is reported as
rerouted with per-field accepted/candidate values. Renames are never
inferred from similar names: a renamed command appears as one
removal plus one addition. Option-level differences are out of
scope here.

Output is stable machine-readable JSON (``schema_version`` 1) by
default -- version metadata for both sides, reconciled totals, and
sorted added / removed / rerouted records -- independent of input
row order; ``--format text`` renders the same diff for humans.
``--output PATH`` writes it atomically instead of printing.

A failed extraction is never a diff: stale isolated outputs are
removed before each extraction, and a nonzero exit, a missing or
empty inventory, duplicate paths, malformed rows or version metadata
that does not match the gated side abort with exit 2 and emit no
diff, so a broken candidate cannot be read as mass command removal.
Exit 0 means a comparison was produced, whether or not it is empty;
differences are the result, not a failure. No leaf command is
executed and no network or credentials are involved.
"""

import argparse
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reference_install import (  # noqa: E402
    DEFAULT_VENV,
    ReferenceInstallError,
    candidate_venv_path,
    candidate_versions,
    install,
    require_candidate_ready,
    venv_python,
)
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 1
FIELDS = ("command", "kind", "callback", "spec", "client",
          "operation", "verb", "response", "reason")
ROUTE_FIELDS = FIELDS[1:]
ACCEPTED_INVENTORY = ROOT / "data" / "inventory.tsv"


class InventoryDiffError(RuntimeError):
    """The inventories cannot be extracted or compared."""


def parse_inventory(text, source="inventory"):
    """Inventory TSV -> {command: route dict}; strict on shape.

    Duplicate paths, a wrong header, malformed rows and an empty
    inventory are errors, never an empty side of a diff.
    """
    lines = text.splitlines()
    if not lines or tuple(lines[0].split("\t")) != FIELDS:
        raise InventoryDiffError(
            f"{source}: missing or unexpected inventory header; "
            f"expected tab-separated {'/'.join(FIELDS)}")
    rows = {}
    for number, line in enumerate(lines[1:], start=2):
        if not line:
            raise InventoryDiffError(
                f"{source}:{number}: blank line in inventory")
        cells = line.split("\t")
        if len(cells) != len(FIELDS):
            raise InventoryDiffError(
                f"{source}:{number}: expected {len(FIELDS)} "
                f"tab-separated fields, found {len(cells)}")
        command = cells[0]
        if not command or command != command.strip() \
                or "  " in command:
            raise InventoryDiffError(
                f"{source}:{number}: malformed command path "
                f"{command!r}")
        if command in rows:
            raise InventoryDiffError(
                f"{source}:{number}: duplicate command path "
                f"{command!r}; refusing to compare ambiguous "
                "inventories")
        rows[command] = dict(zip(ROUTE_FIELDS, cells[1:]))
    if not rows:
        raise InventoryDiffError(
            f"{source}: inventory contains no commands; an empty "
            "extraction is a failure, not a mass removal")
    return rows


def _side_metadata(metadata):
    if not metadata:
        return {"python": None, "oci_cli": None, "sdk": None}
    return {"python": metadata.get("python"),
            "oci_cli": metadata.get("oci_cli"),
            "sdk": metadata.get("sdk")}


def compare_inventories(accepted, candidate, accepted_metadata=None,
                        candidate_metadata=None):
    """Join two parsed inventories on exact canonical paths."""
    added = [{"command": command, **candidate[command]}
             for command in sorted(candidate.keys() - accepted.keys())]
    removed = [{"command": command, **accepted[command]}
               for command in sorted(accepted.keys() - candidate.keys())]
    rerouted = []
    unchanged = 0
    for command in sorted(accepted.keys() & candidate.keys()):
        before, after = accepted[command], candidate[command]
        if before == after:
            unchanged += 1
            continue
        rerouted.append({
            "command": command,
            "changes": {
                field: {"accepted": before[field],
                        "candidate": after[field]}
                for field in ROUTE_FIELDS
                if before[field] != after[field]
            },
            "accepted": dict(before),
            "candidate": dict(after),
        })
    totals = {
        "accepted": len(accepted),
        "candidate": len(candidate),
        "added": len(added),
        "removed": len(removed),
        "rerouted": len(rerouted),
        "unchanged": unchanged,
    }
    # Reconciliation: every command on each side is accounted for.
    assert totals["accepted"] == totals["removed"] \
        + totals["rerouted"] + totals["unchanged"]
    assert totals["candidate"] == totals["added"] \
        + totals["rerouted"] + totals["unchanged"]
    return {
        "schema_version": SCHEMA_VERSION,
        "kind": "inventory-diff",
        "accepted": _side_metadata(accepted_metadata),
        "candidate": _side_metadata(candidate_metadata),
        "totals": totals,
        "added": added,
        "removed": removed,
        "rerouted": rerouted,
    }


def render_text(diff):
    totals = diff["totals"]
    lines = [
        "command inventory diff: "
        f"accepted {totals['accepted']} "
        f"(oci-cli {diff['accepted']['oci_cli']}, "
        f"sdk {diff['accepted']['sdk']}) -> "
        f"candidate {totals['candidate']} "
        f"(oci-cli {diff['candidate']['oci_cli']}, "
        f"sdk {diff['candidate']['sdk']})",
        f"added {totals['added']}, removed {totals['removed']}, "
        f"rerouted {totals['rerouted']}, "
        f"unchanged {totals['unchanged']}",
    ]
    for record in diff["added"]:
        lines.append(f"+ {record['command']}")
    for record in diff["removed"]:
        lines.append(f"- {record['command']}")
    for record in diff["rerouted"]:
        changes = ", ".join(
            f"{field}: {change['accepted']!r} -> "
            f"{change['candidate']!r}"
            for field, change in record["changes"].items())
        lines.append(f"~ {record['command']} ({changes})")
    return "\n".join(lines) + "\n"


def _read_inventory(path, label):
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise InventoryDiffError(
            f"cannot read {label} inventory {path}: {error}") \
            from error
    return parse_inventory(text, source=str(path))


def _read_metadata(path, label, rows):
    if path is None:
        return None
    try:
        metadata = json.loads(Path(path).read_text(encoding="utf-8"))
    except OSError as error:
        raise InventoryDiffError(
            f"cannot read {label} metadata {path}: {error}") from error
    except json.JSONDecodeError as error:
        raise InventoryDiffError(
            f"{label} metadata {path} is not valid JSON: {error}") \
            from error
    if not isinstance(metadata, dict) \
            or metadata.get("schema_version") != 1 \
            or metadata.get("kind") != "command-inventory":
        raise InventoryDiffError(
            f"{label} metadata {path} has an unsupported schema")
    if metadata.get("commands") != len(rows):
        raise InventoryDiffError(
            f"{label} metadata {path} records "
            f"{metadata.get('commands')} commands but the inventory "
            f"holds {len(rows)}; refusing to pair them")
    return metadata


def compare_files(accepted_path, candidate_path,
                  accepted_metadata_path=None,
                  candidate_metadata_path=None):
    accepted = _read_inventory(accepted_path, "accepted")
    candidate = _read_inventory(candidate_path, "candidate")
    return compare_inventories(
        accepted, candidate,
        _read_metadata(accepted_metadata_path, "accepted", accepted),
        _read_metadata(candidate_metadata_path, "candidate",
                       candidate))


def _clean_env(home):
    env = dict(os.environ)
    for key in ("PYTHONPATH", "PYTHONHOME", "VIRTUAL_ENV"):
        env.pop(key, None)
    env["PYTHONNOUSERSITE"] = "1"
    env["HOME"] = str(home)
    return env


def _default_runner(command, env):
    result = subprocess.run(
        command, cwd=ROOT, env=env, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True)
    return result.returncode, result.stdout, result.stderr


def extract_inventory(label, venv, versions, accepted, work_dir,
                      runner=_default_runner):
    """Extract one side's inventory under its explicit interpreter.

    Stale outputs are removed first; any failure raises instead of
    returning something that could be diffed as an empty side.
    """
    venv, work_dir = Path(venv), Path(work_dir)
    work_dir.mkdir(parents=True, exist_ok=True)
    output = work_dir / f"{label}.tsv"
    metadata_output = work_dir / f"{label}.json"
    for stale in (output, metadata_output):
        stale.unlink(missing_ok=True)
    home = work_dir / f"home-{label}"
    home.mkdir(parents=True, exist_ok=True)
    command = [str(venv_python(venv)),
               str(ROOT / "scripts" / "inventory.py"),
               "--discover",
               "--output", str(output),
               "--metadata-output", str(metadata_output)]
    if versions != accepted:
        command += ["--expect-oci-cli", versions.oci_cli,
                    "--expect-sdk", versions.sdk]
    try:
        code, _stdout, stderr = runner(command, _clean_env(home))
    except OSError as error:
        raise InventoryDiffError(
            f"{label} inventory extraction could not run "
            f"{command[0]}: {error}") from error
    if code != 0:
        tail = "\n".join((stderr or "").strip().splitlines()[-5:])
        raise InventoryDiffError(
            f"{label} inventory extraction failed (exit {code}); "
            "no diff was produced and the failure must not be read "
            "as command removal"
            + (f":\n{tail}" if tail else ""))
    if not output.is_file() or not metadata_output.is_file():
        raise InventoryDiffError(
            f"{label} inventory extraction reported success but "
            f"left no inventory/metadata in {work_dir}; no diff "
            "was produced")
    rows = _read_inventory(output, label)
    metadata = _read_metadata(metadata_output, label, rows)
    if metadata.get("oci_cli") != versions.oci_cli \
            or metadata.get("sdk") != versions.sdk \
            or not str(metadata.get("python", "")).startswith(
                versions.python + "."):
        raise InventoryDiffError(
            f"{label} inventory metadata {metadata_output} reports "
            f"Python {metadata.get('python')}, oci-cli "
            f"{metadata.get('oci_cli')}, sdk {metadata.get('sdk')}, "
            f"not the gated {versions.describe()}; no diff was "
            "produced")
    metadata["inventory"] = str(output)
    metadata["inventory_sha256"] = hashlib.sha256(
        output.read_bytes()).hexdigest()
    return rows, metadata


def _gate_side(label, venv, versions, accepted):
    """Verify one environment before extraction; writes nothing."""
    try:
        if versions == accepted:
            install(venv, sys.executable, versions, check_only=True)
        else:
            require_candidate_ready(venv, versions)
    except ReferenceInstallError as error:
        raise InventoryDiffError(
            f"{label} environment is not ready: {error}") from error


def compare_environments(accepted_venv, accepted_versions,
                         candidate_venv, candidate_versions_pair,
                         accepted, work_dir, runner=_default_runner):
    _gate_side("accepted", accepted_venv, accepted_versions, accepted)
    _gate_side("candidate", candidate_venv, candidate_versions_pair,
               accepted)
    accepted_rows, accepted_metadata = extract_inventory(
        "accepted", accepted_venv, accepted_versions, accepted,
        work_dir, runner)
    candidate_rows, candidate_metadata = extract_inventory(
        "candidate", candidate_venv, candidate_versions_pair,
        accepted, work_dir, runner)
    diff = compare_inventories(accepted_rows, candidate_rows,
                               accepted_metadata, candidate_metadata)
    for side, metadata in (("accepted", accepted_metadata),
                           ("candidate", candidate_metadata)):
        diff[side]["inventory"] = metadata["inventory"]
        diff[side]["inventory_sha256"] = \
            metadata["inventory_sha256"]
    return diff


def _write_atomically(path, text):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    staging = path.parent / f".{path.name}.tmp-{os.getpid()}"
    try:
        staging.write_text(text, encoding="utf-8", newline="\n")
        os.replace(staging, path)
    except BaseException:
        staging.unlink(missing_ok=True)
        raise


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Compare leaf-command inventories between the "
                    "accepted reference and an isolated candidate "
                    "(added / removed / rerouted; renames are never "
                    "inferred and a candidate is never accepted)")
    parser.add_argument(
        "--candidate-oci-cli", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI CLI version (environment "
             "mode; requires --candidate-sdk)")
    parser.add_argument(
        "--candidate-sdk", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI SDK (oci) version paired "
             "with --candidate-oci-cli")
    parser.add_argument(
        "--candidate-venv", type=Path, default=None,
        help="candidate environment (default: the keyed "
             "target/reference-candidates/py<python>-oci-cli-<cli>"
             "-sdk-<sdk>)")
    parser.add_argument(
        "--accepted-venv", type=Path, default=DEFAULT_VENV,
        help="accepted environment (default: target/reference)")
    parser.add_argument(
        "--accepted-oci-cli", metavar="X.Y.Z", default=None,
        help="compare this candidate pair as the accepted side "
             "instead of the pins (requires --accepted-sdk; for "
             "self-comparison or candidate-vs-candidate)")
    parser.add_argument(
        "--accepted-sdk", metavar="X.Y.Z", default=None,
        help="SDK version paired with --accepted-oci-cli")
    parser.add_argument(
        "--accepted-inventory", type=Path, default=None,
        help="file mode: already-extracted accepted inventory TSV "
             "(requires --candidate-inventory; runs no environment)")
    parser.add_argument(
        "--candidate-inventory", type=Path, default=None,
        help="file mode: already-extracted candidate inventory TSV")
    parser.add_argument(
        "--accepted-metadata", type=Path, default=None,
        help="file mode: accepted inventory metadata sidecar JSON")
    parser.add_argument(
        "--candidate-metadata", type=Path, default=None,
        help="file mode: candidate inventory metadata sidecar JSON")
    parser.add_argument(
        "--work-dir", type=Path, default=None,
        help="isolated extraction outputs (default: "
             "target/inventory-diff/<accepted>-vs-<candidate>)")
    parser.add_argument(
        "--output", type=Path, default=None,
        help="write the diff to this path atomically instead of "
             "stdout")
    parser.add_argument(
        "--format", choices=("json", "text"), default="json",
        help="output format (default: stable JSON)")
    args = parser.parse_args(argv)
    for first, second in (
            ("candidate_oci_cli", "candidate_sdk"),
            ("accepted_oci_cli", "accepted_sdk"),
            ("accepted_inventory", "candidate_inventory")):
        if (getattr(args, first) is None) != \
                (getattr(args, second) is None):
            parser.error(
                f"--{first.replace('_', '-')} and "
                f"--{second.replace('_', '-')} must be given together")
    file_mode = args.accepted_inventory is not None
    if file_mode and (args.candidate_oci_cli is not None
                      or args.accepted_oci_cli is not None):
        parser.error("file mode (--accepted-inventory / "
                     "--candidate-inventory) takes no version flags; "
                     "pass metadata sidecars instead")
    if not file_mode and args.candidate_oci_cli is None:
        parser.error("environment mode requires --candidate-oci-cli "
                     "and --candidate-sdk (or use file mode with "
                     "--accepted-inventory and "
                     "--candidate-inventory)")
    if args.output is not None and \
            args.output.resolve() == ACCEPTED_INVENTORY.resolve():
        parser.error("--output must not overwrite the accepted "
                     "data/inventory.tsv")
    try:
        if file_mode:
            diff = compare_files(
                args.accepted_inventory, args.candidate_inventory,
                args.accepted_metadata, args.candidate_metadata)
        else:
            accepted = load_reference_versions()
            candidate = candidate_versions(
                accepted, args.candidate_oci_cli, args.candidate_sdk)
            accepted_side = candidate_versions(
                accepted, args.accepted_oci_cli, args.accepted_sdk) \
                if args.accepted_oci_cli is not None else accepted
            candidate_venv = args.candidate_venv \
                if args.candidate_venv is not None \
                else candidate_venv_path(candidate)
            work_dir = args.work_dir if args.work_dir is not None \
                else ROOT / "target" / "inventory-diff" / (
                    f"oci-cli-{accepted_side.oci_cli}-sdk-"
                    f"{accepted_side.sdk}-vs-oci-cli-"
                    f"{candidate.oci_cli}-sdk-{candidate.sdk}")
            if work_dir.resolve() == (ROOT / "data").resolve() or \
                    (ROOT / "data").resolve() in \
                    work_dir.resolve().parents:
                raise InventoryDiffError(
                    f"work directory {work_dir} is inside data/; "
                    "isolated extraction outputs belong in ignored "
                    "space such as target/")
            diff = compare_environments(
                args.accepted_venv, accepted_side,
                candidate_venv, candidate, accepted, work_dir)
    except (InventoryDiffError, ReferenceInstallError,
            ReferenceVersionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    text = render_text(diff) if args.format == "text" else \
        json.dumps(diff, indent=2, sort_keys=True) + "\n"
    if args.output is not None:
        _write_atomically(args.output, text)
        totals = diff["totals"]
        print(f"wrote inventory diff to {args.output}: "
              f"added {totals['added']}, removed "
              f"{totals['removed']}, rerouted {totals['rerouted']}, "
              f"unchanged {totals['unchanged']}")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
