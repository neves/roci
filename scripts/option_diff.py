#!/usr/bin/env python3
"""Compare option/parameter behavior between accepted and candidate.

Shows which existing commands would change their invocation contract
after an upgrade, between the accepted reference
(``reference-versions.json``, resolved through
``scripts/reference_versions.py``) and an explicitly selected,
not-yet-accepted candidate provisioned by
``scripts/reference_install.py``. The candidate is never accepted,
promoted or written into the pins by this tool, no fixture is
regenerated, and nothing under ``data/`` is ever written.

Environment mode (the default) gates each side before extracting:
the accepted side must match the pins exactly
(``reference_install.install(..., check_only=True)``) and a candidate
side must pass ``require_candidate_ready`` against its recorded
metadata. It then runs this script's ``--extract`` mode under each
side's explicit ``bin/python`` interpreter -- never shell activation
-- into isolated outputs under the work directory (default
``target/option-diff/<accepted>-vs-<candidate>/``, ignored build
space), with a clean environment and an isolated ``HOME`` per side.
Pointing both sides at the same candidate (``--accepted-venv`` /
``--accepted-oci-cli`` / ``--accepted-sdk``) compares an environment
to itself. File mode (``--accepted-parameters`` +
``--candidate-parameters``) compares two already-extracted parameter
inventories without running either environment.

Extraction walks the final Click tree of the running environment
(services discovered from the root group plus the dynamic-loader
service mapping, each service isolated in a forked worker exactly as
``scripts/inventory.py`` does) and records one comparable record per
parameter of every leaf command, plus the root group's global
options under the pseudo-command ``(root)`` and any group that
carries non-help parameters of its own. No leaf command is executed.
Each record normalizes the stable parameter identity (its Click
name; the upstream tree carries duplicate names on some commands --
two ``--from-json`` options -- so same-name records pair up in
canonical-record order and a count change is an added/removed
parameter), kind (option/argument), flags and secondary (negation)
flags,
requiredness (the ``param.required`` attribute, the required flag
the OCI CLI closes over in its parameter callback, or the trailing
``[required]`` help marker -- the same sources
``scripts/parameters.py`` uses), type (class, name, allowed values,
case sensitivity and scalar constraints such as ranges and path
rules), default, repeatability (``multiple``/``nargs``/``count``),
flag value, environment variable, hidden/deprecated state and
prompting. Help text is recorded separately from the semantic
fields.

Comparison joins commands on exact canonical paths and parameters
on their stable names; renames are never inferred (a renamed option
is one removal plus one addition, and commands present on only one
side are listed separately with their parameter names -- their
addition/removal is the inventory diff's subject). Parameter and
flag ordering and allowed-value ordering are not semantic. An
absent default (Click's unset sentinel, or a flag's implicit
``False``) is distinguished from an explicit ``false``, ``0`` or
``""`` default. A value that cannot be compared reliably -- a
callable default, a non-JSON default or constraint -- is flagged
``incomparable`` for that field instead of being guessed at, and
the field is excluded from the semantic diff. Help-text-only
differences are reported separately and never count as semantic
changes. Each affected command is reported exactly once, with the
complete per-field accepted/candidate differences for every changed
parameter.

Output is stable machine-readable JSON (``schema_version`` 1) by
default -- version metadata for both sides, reconciled totals, and
sorted per-command records -- independent of input ordering;
``--format text`` renders the same diff for humans. ``--output
PATH`` writes it atomically instead of printing.

An extraction failure is incomplete analysis, never a diff: stale
isolated outputs are removed before each extraction, and a nonzero
exit, a missing/empty/duplicate/malformed parameter inventory or
version metadata that does not match the gated side abort with exit
2 and emit no diff, so a broken candidate cannot be read as mass
option removal. Exit 0 means a comparison was produced, whether or
not it is empty; differences are the result, not a failure. No
network or credentials are involved.

Callback validation logic, display-only attributes (metavar,
``show_default`` and friends) and command help text are not
compared; the record covers the declared invocation contract.
"""

import argparse
import hashlib
import inspect
import json
import math
import os
import re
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
    check_installed,
    check_interpreter,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 1
ROOT_COMMAND = "(root)"
# Semantic record fields, in report order. ``name`` is the identity
# parameters join on and ``help`` is compared separately, so neither
# appears here.
SEMANTIC_FIELDS = (
    "kind", "flags", "secondary_flags", "required", "type",
    "default", "multiple", "nargs", "count", "is_flag",
    "flag_value", "envvar", "hidden", "deprecated", "prompt",
    "confirmation_prompt", "hide_input",
)
RECORD_FIELDS = ("name",) + SEMANTIC_FIELDS + ("help",)
# Scalar type attributes worth comparing when a Click type carries
# them: numeric ranges, path/file rules, datetime formats and the
# OCI CLI's own complex-type metadata.
_TYPE_CONSTRAINTS = (
    "min", "max", "min_open", "max_open", "clamp",
    "exists", "file_okay", "dir_okay", "readable", "writable",
    "executable", "resolve_path", "allow_dash",
    "mode", "encoding", "errors", "lazy", "atomic",
    "formats", "apply_rounding", "json_input_metadata",
)
_SENTINEL_REPR = re.compile(r"<[A-Z][A-Z0-9_]*>")


class OptionDiffError(RuntimeError):
    """The parameters cannot be extracted or compared.

    Always means the analysis is incomplete; it is never a diff.
    """


# ------------------------------------------------------------------
# Value normalization (extraction side; pure and unit-testable)
# ------------------------------------------------------------------

def _incomparable(reason, value):
    return {"state": "incomparable", "reason": reason,
            "value_type": type(value).__name__}


def normalize_value(value):
    """A JSON-comparable form of ``value``, or an incomparable mark.

    Scalars, lists/tuples, string-keyed dicts and sets of scalars
    normalize structurally (``False``, ``0`` and ``""`` stay
    distinct). Named sentinels (``<DEFAULT>``) compare by name.
    Anything else -- callables, arbitrary objects, non-finite
    floats -- cannot be compared reliably across environments and
    is flagged instead of being represented by an unstable repr.
    """
    if value is None or isinstance(value, (bool, str)):
        return value
    if isinstance(value, int):
        return value
    if isinstance(value, float):
        if math.isfinite(value):
            return value
        return _incomparable("non-finite float", value)
    if isinstance(value, (list, tuple)):
        items = [normalize_value(item) for item in value]
        if any(_is_incomparable(item) for item in items):
            return _incomparable(
                "sequence containing an incomparable value", value)
        return items
    if isinstance(value, dict):
        if not all(isinstance(key, str) for key in value):
            return _incomparable("mapping with non-string keys", value)
        items = {key: normalize_value(item)
                 for key, item in value.items()}
        if any(_is_incomparable(item) for item in items.values()):
            return _incomparable(
                "mapping containing an incomparable value", value)
        return items
    if isinstance(value, (set, frozenset)):
        items = [normalize_value(item) for item in value]
        if any(_is_incomparable(item) for item in items):
            return _incomparable(
                "set containing an incomparable value", value)
        return sorted(items, key=lambda item: json.dumps(item))
    if callable(value):
        return _incomparable("callable value", value)
    if type(value).__name__.endswith("Sentinel") \
            and _SENTINEL_REPR.fullmatch(repr(value)):
        return {"sentinel": repr(value)}
    return _incomparable("non-JSON value", value)


def _is_incomparable(value):
    if isinstance(value, dict):
        if value.get("state") == "incomparable":
            return True
        return any(_is_incomparable(item) for item in value.values())
    if isinstance(value, list):
        return any(_is_incomparable(item) for item in value)
    return False


def _is_unset(value):
    # Click's "no default" sentinel (click._utils.Sentinel.UNSET in
    # the pinned Click); matched structurally so this module needs
    # no Click import outside extraction.
    return type(value).__name__ == "Sentinel" \
        and repr(value) == "Sentinel.UNSET"


def normalize_default(param):
    """Absent vs explicit default, kept distinct.

    Absent is Click's unset sentinel or a default Click filled in
    implicitly (a flag's ``False``); ``_default_explicit`` is
    Click's own record of that distinction when present. An
    explicit ``False``/``0``/``""``/``None`` stays explicit.
    """
    value = param.default
    explicit = getattr(param, "_default_explicit", None)
    if _is_unset(value) or explicit is False:
        return {"state": "absent"}
    normalized = normalize_value(value)
    if _is_incomparable(normalized):
        return normalized
    return {"state": "explicit", "value": normalized}


def _normalize_flag_value(param):
    value = getattr(param, "flag_value", None)
    if value is None:
        return {"state": "absent"}
    normalized = normalize_value(value)
    if _is_incomparable(normalized):
        return normalized
    return {"state": "explicit", "value": normalized}


def normalize_type(param_type):
    """Comparable record for a Click parameter type."""
    record = {
        "class": type(param_type).__name__,
        "name": getattr(param_type, "name", None),
        "choices": None,
        "case_sensitive": getattr(param_type, "case_sensitive", None),
        "constraints": {},
    }
    choices = getattr(param_type, "choices", None)
    if choices is not None:
        normalized = [normalize_value(choice) for choice in choices]
        if any(_is_incomparable(choice) for choice in normalized):
            record["choices"] = _incomparable(
                "allowed values containing an incomparable value",
                choices)
        else:
            record["choices"] = normalized
    for attribute in _TYPE_CONSTRAINTS:
        if hasattr(param_type, attribute):
            record["constraints"][attribute] = normalize_value(
                getattr(param_type, attribute))
    path_type = getattr(param_type, "type", None)
    if path_type is not None:
        # click.Path's path_type is a class (str or Path).
        record["constraints"]["path_type"] = getattr(
            path_type, "__name__", str(path_type))
    element_types = getattr(param_type, "types", None)
    if element_types:
        record["constraints"]["element_types"] = [
            normalize_type(element) for element in element_types]
    return record


def _is_required(param):
    # The same sources scripts/parameters.py reads: the attribute,
    # the flag the OCI CLI closes over in its callback, or the
    # trailing help marker that encoding also produces.
    if param.required:
        return True
    callback = getattr(param, "callback", None)
    if inspect.isfunction(callback):
        try:
            closure = inspect.getclosurevars(callback).nonlocals
        except Exception:  # noqa: BLE001 - unreadable closure
            closure = {}
        if closure.get("required"):
            return True
    return (getattr(param, "help", "") or "").endswith(" [required]")


def parameter_record(param, click_module):
    """One comparable record for a Click parameter."""
    envvar = getattr(param, "envvar", None)
    if isinstance(envvar, str):
        envvar = [envvar]
    elif envvar is not None:
        envvar = sorted(envvar)
    prompt = getattr(param, "prompt", None)
    confirmation = getattr(param, "confirmation_prompt", False)
    return {
        "name": param.name,
        "kind": "argument"
        if isinstance(param, click_module.Argument) else "option",
        "flags": sorted(param.opts),
        "secondary_flags": sorted(param.secondary_opts),
        "required": _is_required(param),
        "type": normalize_type(param.type),
        "default": normalize_default(param),
        "multiple": bool(param.multiple),
        "nargs": param.nargs,
        "count": bool(getattr(param, "count", False)),
        "is_flag": bool(getattr(param, "is_flag", False)),
        "flag_value": _normalize_flag_value(param),
        "envvar": envvar,
        "hidden": bool(getattr(param, "hidden", False)),
        "deprecated": getattr(param, "deprecated", False),
        "prompt": prompt if isinstance(prompt, (bool, str)) else None,
        "confirmation_prompt": confirmation
        if isinstance(confirmation, (bool, str)) else False,
        "hide_input": bool(getattr(param, "hide_input", False)),
        "help": getattr(param, "help", None) or "",
    }


# ------------------------------------------------------------------
# Extraction (runs under the reference interpreter being measured)
# ------------------------------------------------------------------

# Set in the parent before the fork pool starts; workers inherit
# them, exactly as scripts/inventory.py isolates each service.
_CLICK = None
_CLI = None
_LOAD_SERVICE = None


def _record_sort_key(record):
    return (record["name"], json.dumps(record, sort_keys=True))


def _records_for(command):
    records = [parameter_record(param, _CLICK)
               for param in command.params if param.name != "help"]
    return sorted(records, key=_record_sort_key)


def _walk(command, path):
    yield path, command
    if isinstance(command, _CLICK.Group):
        for name, child in sorted(command.commands.items()):
            yield from _walk(child, (*path, name))


def _extract_service(service):
    _LOAD_SERVICE(service)
    root = _CLI.commands.get(service)
    if root is None:
        # A service-mapping entry that registers no root command
        # contributes no leaves, as in scripts/inventory.py.
        return {}
    commands = {}
    for path, command in _walk(root, (service,)):
        records = _records_for(command)
        if isinstance(command, _CLICK.Group) and not records:
            continue
        commands[" ".join(path)] = records
    return commands


def extract_parameters():
    """Parameter records for every command of this environment."""
    global _CLICK, _CLI, _LOAD_SERVICE
    try:
        import click
        from oci_cli.cli import cli
        from oci_cli.dynamic_loader import load_service, service_mapping
    except ImportError as error:
        raise OptionDiffError(
            "parameter extraction must run under a reference "
            f"interpreter holding oci-cli: {error}") from error
    _CLICK, _CLI, _LOAD_SERVICE = click, cli, load_service
    # Global options are captured before any service loads, as
    # scripts/extract.py captures them.
    commands = {ROOT_COMMAND: _records_for(cli)}
    services = sorted(set(cli.commands) | set(service_mapping))
    import multiprocessing as mp
    with mp.get_context("fork").Pool(3, maxtasksperchild=1) as pool:
        for batch in pool.imap_unordered(_extract_service, services):
            for command, records in batch.items():
                if command in commands:
                    raise OptionDiffError(
                        f"duplicate command path {command!r} during "
                        "extraction; refusing to compare ambiguous "
                        "commands")
                commands[command] = records
    if len(commands) <= 1:
        raise OptionDiffError(
            "parameter extraction found no leaf commands; refusing "
            "to write an empty parameter inventory")
    return dict(sorted(commands.items()))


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


def _refuse_data_path(path, what):
    resolved = Path(path).resolve()
    data = (ROOT / "data").resolve()
    if resolved == data or data in resolved.parents:
        raise OptionDiffError(
            f"{what} {path} is inside data/; isolated parameter "
            "outputs belong in ignored space such as target/, and "
            "accepted data is never written by this tool")


def run_extraction(output, expect_oci_cli=None, expect_sdk=None):
    """``--extract`` mode: gate this interpreter, write records."""
    from importlib.metadata import version as distribution_version
    _refuse_data_path(output, "extraction output")
    accepted = load_reference_versions()
    if expect_oci_cli is not None:
        versions = candidate_versions(
            accepted, expect_oci_cli, expect_sdk)
    else:
        versions = accepted
    check_interpreter(versions)
    check_installed(versions)
    commands = extract_parameters()
    inventory = {
        "schema_version": SCHEMA_VERSION,
        "kind": "parameter-inventory",
        "python": ".".join(str(part) for part in sys.version_info[:3]),
        "oci_cli": distribution_version("oci-cli"),
        "sdk": distribution_version("oci"),
        "expected": {"python": versions.python,
                     "oci_cli": versions.oci_cli,
                     "sdk": versions.sdk},
        "interpreter": sys.executable,
        "commands": len(commands),
        "parameters": sum(len(records)
                          for records in commands.values()),
        "parameter_records": commands,
    }
    # Compact: a full parameter inventory carries every help text.
    _write_atomically(
        output, json.dumps(inventory, sort_keys=True,
                           separators=(",", ":")) + "\n")
    print(f"wrote {inventory['parameters']} parameters for "
          f"{inventory['commands']} commands to {output}")
    return 0


# ------------------------------------------------------------------
# Parameter-inventory parsing and comparison (pure)
# ------------------------------------------------------------------

def _reject_duplicate_keys(pairs):
    record = {}
    for key, value in pairs:
        if key in record:
            raise OptionDiffError(
                f"duplicate key {key!r} in parameter inventory")
        record[key] = value
    return record


def parse_parameter_inventory(data, source="parameter inventory"):
    """Validate an extracted inventory; return (commands, metadata).

    Anything malformed raises: a partial or ambiguous extraction is
    incomplete analysis, never an empty side of a diff.
    """
    if not isinstance(data, dict) \
            or data.get("schema_version") != SCHEMA_VERSION \
            or data.get("kind") != "parameter-inventory":
        raise OptionDiffError(
            f"{source}: unsupported parameter-inventory schema")
    commands = data.get("parameter_records")
    if not isinstance(commands, dict) or not commands:
        raise OptionDiffError(
            f"{source}: parameter inventory contains no commands; "
            "an empty extraction is a failure, not mass option "
            "removal")
    parameters = 0
    for command, records in commands.items():
        if not isinstance(command, str) or not command \
                or not isinstance(records, list):
            raise OptionDiffError(
                f"{source}: malformed records for command "
                f"{command!r}")
        names = set()
        for record in records:
            if not isinstance(record, dict) \
                    or set(record) != set(RECORD_FIELDS) \
                    or not isinstance(record["name"], str) \
                    or not record["name"] \
                    or not isinstance(record["help"], str):
                raise OptionDiffError(
                    f"{source}: malformed parameter record on "
                    f"{command!r}: {record!r}")
            # Duplicate names are real upstream (two --from-json
            # options); comparison pairs them canonically.
            names.add(record["name"])
            parameters += 1
    if data.get("commands") is not None \
            and data["commands"] != len(commands):
        raise OptionDiffError(
            f"{source}: records {data['commands']} commands but "
            f"holds {len(commands)}; refusing to pair them")
    if data.get("parameters") is not None \
            and data["parameters"] != parameters:
        raise OptionDiffError(
            f"{source}: records {data['parameters']} parameters "
            f"but holds {parameters}; refusing to pair them")
    metadata = {"python": data.get("python"),
                "oci_cli": data.get("oci_cli"),
                "sdk": data.get("sdk"),
                "commands": len(commands),
                "parameters": parameters}
    return commands, metadata


def _canonical(field, value):
    """Order-insensitive form of a semantic field for comparison."""
    if field in ("flags", "secondary_flags") \
            and isinstance(value, list):
        return sorted(value)
    if field == "type" and isinstance(value, dict):
        value = dict(value)
        choices = value.get("choices")
        if isinstance(choices, list):
            value["choices"] = sorted(
                choices, key=lambda choice: json.dumps(choice))
    if field == "envvar" and isinstance(value, list):
        return sorted(value)
    return value


def _field_change(field, accepted, candidate):
    change = {"accepted": accepted, "candidate": candidate}
    if field in ("flags", "secondary_flags") \
            and isinstance(accepted, list) \
            and isinstance(candidate, list):
        change["added"] = sorted(set(candidate) - set(accepted))
        change["removed"] = sorted(set(accepted) - set(candidate))
    if field == "type" and isinstance(accepted, dict) \
            and isinstance(candidate, dict) \
            and isinstance(accepted.get("choices"), list) \
            and isinstance(candidate.get("choices"), list):
        before = {json.dumps(choice)
                  for choice in accepted["choices"]}
        after = {json.dumps(choice)
                 for choice in candidate["choices"]}
        change["choices_added"] = sorted(
            json.loads(choice) for choice in after - before)
        change["choices_removed"] = sorted(
            json.loads(choice) for choice in before - after)
    return change


def _semantic_record(record):
    return {field: _canonical(field, record[field])
            for field in SEMANTIC_FIELDS}


def _compare_command(accepted_records, candidate_records):
    """(semantic, help, incomparable) change lists for one command."""
    def grouped(records):
        by_name = {}
        for record in sorted(records, key=_record_sort_key):
            by_name.setdefault(record["name"], []).append(record)
        return by_name
    accepted = grouped(accepted_records)
    candidate = grouped(candidate_records)
    semantic, help_changes, incomparable = [], [], []
    for name in sorted(accepted.keys() | candidate.keys()):
        before_list = accepted.get(name, [])
        after_list = candidate.get(name, [])
        duplicated = max(len(before_list), len(after_list)) > 1

        def label(entry, occurrence):
            if duplicated:
                entry["occurrence"] = occurrence
            return entry

        for occurrence in range(len(after_list), len(before_list)):
            semantic.append(label({
                "parameter": name, "change": "removed",
                "accepted": _semantic_record(
                    before_list[occurrence])}, occurrence))
        for occurrence in range(len(before_list), len(after_list)):
            semantic.append(label({
                "parameter": name, "change": "added",
                "candidate": _semantic_record(
                    after_list[occurrence])}, occurrence))
        for occurrence, (before, after) in enumerate(
                zip(before_list, after_list)):
            fields = {}
            for field in SEMANTIC_FIELDS:
                accepted_value = _canonical(field, before[field])
                candidate_value = _canonical(field, after[field])
                if _is_incomparable(accepted_value) \
                        or _is_incomparable(candidate_value):
                    incomparable.append(label({
                        "parameter": name, "field": field,
                        "accepted": accepted_value,
                        "candidate": candidate_value}, occurrence))
                    continue
                if accepted_value != candidate_value:
                    fields[field] = _field_change(
                        field, accepted_value, candidate_value)
            if fields:
                semantic.append(label({
                    "parameter": name, "change": "modified",
                    "fields": fields}, occurrence))
            if before["help"] != after["help"]:
                help_changes.append(label({
                    "parameter": name,
                    "accepted": before["help"],
                    "candidate": after["help"]}, occurrence))
    semantic.sort(key=lambda change: (
        change["parameter"], change.get("occurrence", 0)))
    return semantic, help_changes, incomparable


def compare_parameters(accepted, candidate, accepted_metadata=None,
                       candidate_metadata=None):
    """Join two parameter inventories on exact command paths."""
    added_commands = [{
        "command": command,
        "parameters": sorted(record["name"]
                             for record in candidate[command]),
    } for command in sorted(candidate.keys() - accepted.keys())]
    removed_commands = [{
        "command": command,
        "parameters": sorted(record["name"]
                             for record in accepted[command]),
    } for command in sorted(accepted.keys() - candidate.keys())]
    commands = []
    semantic_commands = help_only_commands = 0
    incomparable_commands = unchanged = 0
    added_parameters = removed_parameters = changed_parameters = 0
    help_changed_parameters = incomparable_parameters = 0
    common = sorted(accepted.keys() & candidate.keys())
    for command in common:
        semantic, help_changes, incomparable = _compare_command(
            accepted[command], candidate[command])
        if not semantic and not help_changes and not incomparable:
            unchanged += 1
            continue
        if semantic:
            semantic_commands += 1
        elif help_changes:
            help_only_commands += 1
        if incomparable:
            incomparable_commands += 1
        for change in semantic:
            if change["change"] == "added":
                added_parameters += 1
            elif change["change"] == "removed":
                removed_parameters += 1
            else:
                changed_parameters += 1
        help_changed_parameters += len(help_changes)
        incomparable_parameters += len({
            entry["parameter"] for entry in incomparable})
        commands.append({
            "command": command,
            "semantic_changes": semantic,
            "help_changes": help_changes,
            "incomparable": incomparable,
        })
    totals = {
        "accepted_commands": len(accepted),
        "candidate_commands": len(candidate),
        "common_commands": len(common),
        "added_commands": len(added_commands),
        "removed_commands": len(removed_commands),
        "semantic_changed_commands": semantic_commands,
        "help_only_changed_commands": help_only_commands,
        "incomparable_commands": incomparable_commands,
        "unchanged_commands": unchanged,
        "added_parameters": added_parameters,
        "removed_parameters": removed_parameters,
        "changed_parameters": changed_parameters,
        "help_changed_parameters": help_changed_parameters,
        "incomparable_parameters": incomparable_parameters,
    }
    # Reconciliation: every command on each side is accounted for,
    # and each affected common command is reported exactly once.
    assert totals["accepted_commands"] == \
        totals["removed_commands"] + totals["common_commands"]
    assert totals["candidate_commands"] == \
        totals["added_commands"] + totals["common_commands"]
    assert totals["common_commands"] == \
        totals["unchanged_commands"] + len(commands)
    assert len({entry["command"] for entry in commands}) == \
        len(commands)
    return {
        "schema_version": SCHEMA_VERSION,
        "kind": "option-diff",
        "complete": True,
        "accepted": accepted_metadata or {},
        "candidate": candidate_metadata or {},
        "totals": totals,
        "commands": commands,
        "added_commands": added_commands,
        "removed_commands": removed_commands,
    }


def render_text(diff):
    totals = diff["totals"]
    lines = [
        "option/parameter diff: "
        f"accepted {totals['accepted_commands']} commands "
        f"(oci-cli {diff['accepted'].get('oci_cli')}, "
        f"sdk {diff['accepted'].get('sdk')}) -> "
        f"candidate {totals['candidate_commands']} commands "
        f"(oci-cli {diff['candidate'].get('oci_cli')}, "
        f"sdk {diff['candidate'].get('sdk')})",
        f"semantic changes on {totals['semantic_changed_commands']} "
        f"commands ({totals['added_parameters']} parameters added, "
        f"{totals['removed_parameters']} removed, "
        f"{totals['changed_parameters']} modified), "
        f"help-only changes on "
        f"{totals['help_only_changed_commands']} commands, "
        f"incomparable values on "
        f"{totals['incomparable_commands']} commands, "
        f"{totals['unchanged_commands']} unchanged, "
        f"{totals['added_commands']} commands added, "
        f"{totals['removed_commands']} commands removed",
    ]
    for entry in diff["commands"]:
        for change in entry["semantic_changes"]:
            if change["change"] == "modified":
                fields = ", ".join(
                    f"{field}: {detail['accepted']!r} -> "
                    f"{detail['candidate']!r}"
                    for field, detail in change["fields"].items())
                lines.append(
                    f"~ {entry['command']} "
                    f"--{change['parameter'].replace('_', '-')}: "
                    f"{fields}")
            else:
                sign = "+" if change["change"] == "added" else "-"
                lines.append(
                    f"{sign} {entry['command']} "
                    f"--{change['parameter'].replace('_', '-')} "
                    f"({change['change']} parameter)")
        for entry_incomparable in entry["incomparable"]:
            lines.append(
                f"? {entry['command']} "
                f"--{entry_incomparable['parameter'].replace('_', '-')}"
                f" {entry_incomparable['field']}: incomparable "
                f"({entry_incomparable['accepted']!r} -> "
                f"{entry_incomparable['candidate']!r})")
        if entry["help_changes"] and not entry["semantic_changes"]:
            names = ", ".join(
                change["parameter"]
                for change in entry["help_changes"])
            lines.append(
                f"h {entry['command']}: help-only ({names})")
    for entry in diff["added_commands"]:
        lines.append(f"+ {entry['command']} (added command)")
    for entry in diff["removed_commands"]:
        lines.append(f"- {entry['command']} (removed command)")
    return "\n".join(lines) + "\n"


def _read_inventory(path, label):
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise OptionDiffError(
            f"cannot read {label} parameter inventory {path}: "
            f"{error}; analysis incomplete") from error
    try:
        data = json.loads(
            text, object_pairs_hook=_reject_duplicate_keys)
    except json.JSONDecodeError as error:
        raise OptionDiffError(
            f"{label} parameter inventory {path} is not valid "
            f"JSON: {error}; analysis incomplete") from error
    return parse_parameter_inventory(data, source=str(path))


def compare_files(accepted_path, candidate_path):
    accepted, accepted_metadata = _read_inventory(
        accepted_path, "accepted")
    candidate, candidate_metadata = _read_inventory(
        candidate_path, "candidate")
    return compare_parameters(accepted, candidate, accepted_metadata,
                              candidate_metadata)


# ------------------------------------------------------------------
# Environment orchestration (mirrors scripts/inventory_diff.py)
# ------------------------------------------------------------------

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


def extract_side(label, venv, versions, accepted, work_dir,
                 runner=_default_runner):
    """Extract one side under its explicit interpreter.

    Stale outputs are removed first; any failure raises instead of
    returning something that could be diffed as an empty side.
    """
    venv, work_dir = Path(venv), Path(work_dir)
    work_dir.mkdir(parents=True, exist_ok=True)
    output = work_dir / f"{label}-parameters.json"
    output.unlink(missing_ok=True)
    home = work_dir / f"home-{label}"
    home.mkdir(parents=True, exist_ok=True)
    command = [str(venv_python(venv)),
               str(ROOT / "scripts" / "option_diff.py"),
               "--extract", "--output", str(output)]
    if versions != accepted:
        command += ["--expect-oci-cli", versions.oci_cli,
                    "--expect-sdk", versions.sdk]
    try:
        code, _stdout, stderr = runner(command, _clean_env(home))
    except OSError as error:
        raise OptionDiffError(
            f"{label} parameter extraction could not run "
            f"{command[0]}: {error}; analysis incomplete") from error
    if code != 0:
        tail = "\n".join((stderr or "").strip().splitlines()[-5:])
        raise OptionDiffError(
            f"{label} parameter extraction failed (exit {code}); "
            "analysis incomplete, no diff was produced and the "
            "failure must not be read as option removal"
            + (f":\n{tail}" if tail else ""))
    if not output.is_file():
        raise OptionDiffError(
            f"{label} parameter extraction reported success but "
            f"left no inventory in {work_dir}; analysis incomplete, "
            "no diff was produced")
    commands, metadata = _read_inventory(output, label)
    if metadata.get("oci_cli") != versions.oci_cli \
            or metadata.get("sdk") != versions.sdk \
            or not str(metadata.get("python", "")).startswith(
                versions.python + "."):
        raise OptionDiffError(
            f"{label} parameter metadata {output} reports Python "
            f"{metadata.get('python')}, oci-cli "
            f"{metadata.get('oci_cli')}, sdk {metadata.get('sdk')}, "
            f"not the gated {versions.describe()}; analysis "
            "incomplete, no diff was produced")
    metadata["parameters_file"] = str(output)
    metadata["parameters_sha256"] = hashlib.sha256(
        output.read_bytes()).hexdigest()
    return commands, metadata


def _gate_side(label, venv, versions, accepted):
    """Verify one environment before extraction; writes nothing."""
    try:
        if versions == accepted:
            install(venv, sys.executable, versions, check_only=True)
        else:
            require_candidate_ready(venv, versions)
    except ReferenceInstallError as error:
        raise OptionDiffError(
            f"{label} environment is not ready: {error}; analysis "
            "incomplete") from error


def compare_environments(accepted_venv, accepted_versions,
                         candidate_venv, candidate_versions_pair,
                         accepted, work_dir, runner=_default_runner):
    _gate_side("accepted", accepted_venv, accepted_versions, accepted)
    _gate_side("candidate", candidate_venv, candidate_versions_pair,
               accepted)
    accepted_commands, accepted_metadata = extract_side(
        "accepted", accepted_venv, accepted_versions, accepted,
        work_dir, runner)
    candidate_commands, candidate_metadata = extract_side(
        "candidate", candidate_venv, candidate_versions_pair,
        accepted, work_dir, runner)
    return compare_parameters(accepted_commands, candidate_commands,
                              accepted_metadata, candidate_metadata)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Compare option/parameter behavior between the "
                    "accepted reference and an isolated candidate "
                    "(semantic changes separated from help text; a "
                    "candidate is never accepted and no fixture is "
                    "regenerated)")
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
        "--accepted-parameters", type=Path, default=None,
        help="file mode: already-extracted accepted parameter "
             "inventory JSON (requires --candidate-parameters; "
             "runs no environment)")
    parser.add_argument(
        "--candidate-parameters", type=Path, default=None,
        help="file mode: already-extracted candidate parameter "
             "inventory JSON")
    parser.add_argument(
        "--work-dir", type=Path, default=None,
        help="isolated extraction outputs (default: "
             "target/option-diff/<accepted>-vs-<candidate>)")
    parser.add_argument(
        "--output", type=Path, default=None,
        help="write the diff to this path atomically instead of "
             "stdout (in --extract mode, the parameter inventory)")
    parser.add_argument(
        "--format", choices=("json", "text"), default="json",
        help="output format (default: stable JSON)")
    parser.add_argument(
        "--extract", action="store_true",
        help="extraction mode, run under a reference interpreter: "
             "write this environment's parameter inventory to "
             "--output and exit (used by environment mode)")
    parser.add_argument(
        "--expect-oci-cli", metavar="X.Y.Z", default=None,
        help="extraction mode: explicit candidate OCI CLI version "
             "this interpreter must hold; requires --expect-sdk")
    parser.add_argument(
        "--expect-sdk", metavar="X.Y.Z", default=None,
        help="extraction mode: candidate SDK version paired with "
             "--expect-oci-cli")
    args = parser.parse_args(argv)
    for first, second in (
            ("candidate_oci_cli", "candidate_sdk"),
            ("accepted_oci_cli", "accepted_sdk"),
            ("accepted_parameters", "candidate_parameters"),
            ("expect_oci_cli", "expect_sdk")):
        if (getattr(args, first) is None) != \
                (getattr(args, second) is None):
            parser.error(
                f"--{first.replace('_', '-')} and "
                f"--{second.replace('_', '-')} must be given together")
    if args.extract:
        if args.output is None:
            parser.error("--extract requires --output")
        if args.candidate_oci_cli is not None \
                or args.accepted_parameters is not None:
            parser.error("--extract takes no comparison flags; "
                         "pass --expect-oci-cli/--expect-sdk to "
                         "gate a candidate interpreter")
        try:
            return run_extraction(args.output, args.expect_oci_cli,
                                  args.expect_sdk)
        except (OptionDiffError, ReferenceInstallError,
                ReferenceVersionError) as error:
            print(f"error: {error}", file=sys.stderr)
            return 2
    if args.expect_oci_cli is not None:
        parser.error("--expect-oci-cli/--expect-sdk only apply "
                     "with --extract")
    file_mode = args.accepted_parameters is not None
    if file_mode and (args.candidate_oci_cli is not None
                      or args.accepted_oci_cli is not None):
        parser.error("file mode (--accepted-parameters / "
                     "--candidate-parameters) takes no version "
                     "flags; the inventories carry their metadata")
    if not file_mode and args.candidate_oci_cli is None:
        parser.error("environment mode requires --candidate-oci-cli "
                     "and --candidate-sdk (or use file mode with "
                     "--accepted-parameters and "
                     "--candidate-parameters)")
    try:
        if args.output is not None:
            _refuse_data_path(args.output, "--output")
        if file_mode:
            diff = compare_files(args.accepted_parameters,
                                 args.candidate_parameters)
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
                else ROOT / "target" / "option-diff" / (
                    f"oci-cli-{accepted_side.oci_cli}-sdk-"
                    f"{accepted_side.sdk}-vs-oci-cli-"
                    f"{candidate.oci_cli}-sdk-{candidate.sdk}")
            _refuse_data_path(work_dir, "work directory")
            diff = compare_environments(
                args.accepted_venv, accepted_side,
                candidate_venv, candidate, accepted, work_dir)
    except (OptionDiffError, ReferenceInstallError,
            ReferenceVersionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    text = render_text(diff) if args.format == "text" else \
        json.dumps(diff, indent=2, sort_keys=True) + "\n"
    if args.output is not None:
        _write_atomically(args.output, text)
        totals = diff["totals"]
        print(f"wrote option diff to {args.output}: semantic "
              f"changes on {totals['semantic_changed_commands']} "
              f"commands, help-only on "
              f"{totals['help_only_changed_commands']}, "
              f"incomparable on {totals['incomparable_commands']}, "
              f"{totals['unchanged_commands']} unchanged")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
