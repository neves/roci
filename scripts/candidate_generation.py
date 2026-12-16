#!/usr/bin/env python3
"""Stage candidate operation and fixture regeneration for review.

Combines the affected command identities from an inventory diff
(``scripts/inventory_diff.py``: added / removed / rerouted) and an
option diff (``scripts/option_diff.py``: semantic option changes and
help-only changes) between the accepted reference
(``reference-versions.json``, resolved through
``scripts/reference_versions.py``) and an explicitly selected,
not-yet-accepted candidate provisioned by
``scripts/reference_install.py``, then regenerates the affected
command data and fixtures under the candidate environment into a
disposable staging directory. The accepted corpus, the pins and the
candidate are never modified, promoted or published in place, and no
live service is contacted: capture replaces transport in-process
exactly as ``scripts/generate.py`` does for the accepted corpus.

Generation runs the existing generators under the candidate's
explicit ``bin/python`` (clean environment, isolated ``HOME``, never
shell activation) after ``require_candidate_ready`` gates the
environment: ``scripts/inventory.py --discover`` re-extracts the
candidate inventory (its digest must match the inventory diff, so a
stale diff cannot stage), a worker mode of this script runs
``scripts/generate.py`` capture for the affected generated commands,
``scripts/parameters.py`` / ``scripts/templates.py`` /
``scripts/help_data.py`` shared-record extraction for every affected
service, ``scripts/custom.py`` callback analysis for manual and
unsupported routes, and ``scripts/operations.py`` when a manual
operations route is affected; ``scripts/publish_cases.py`` validates
and publishes each operation with its parity fixture. Staged files
mirror the accepted layout (``data/generated.tsv``,
``tests/generated.tsv``, ``data/gaps.tsv``, ``data/inventory.tsv``,
``data/commands.txt`` and the affected services' shared records) as
full merged replacements: untouched accepted records are carried
byte-for-byte, affected records are added, replaced or removed, so
the staging directory diffs directly against the accepted tree.

Manual routes (``data/custom-routes.txt`` and the
``data/operations.json`` routes) are kept separate: their accepted
operation/case records are carried unchanged and listed for manual
review instead of being auto-regenerated. Generation paths the
existing generators cannot attempt -- custom callbacks outside the
manual routes, unsupported verbs, root/global records -- and paths
this tool does not stage (the custom queue, hand-written manifest
cases, Rust dispatch) are reported in the manifest for review, with
a gap record staged where the corpus records gaps. Removals carry
every dependent shared record (inventory, command list, operation,
case, gap, parameters, help, templates, custom route/queue,
operations, manifest case, error-only) in the staged change
manifest, and the staged files reflect the deletions.

Staging is all-or-nothing: work happens in a temporary sibling
directory, ``manifest.json`` (schema version 1, ``complete: true``,
explicit accepted/candidate version and environment metadata, diff
input digests, per-command change records, staged file digests and
operation-to-case correspondence) is written last and verified, and
only then is the directory renamed to the requested destination. A
generator failure discards the temporary directory, leaves any
existing destination and the tracked tree untouched, and exits 2;
partial output has no complete manifest and ``--verify-staging``
rejects it. ``--compare-staging A B`` compares two staging
directories by normalized digests (environment paths normalized
away) so repeat generation can be checked for determinism.
``--inject-generator-failure`` exists only to verify that discard
behavior end to end.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import zlib
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import publish_cases  # noqa: E402
from inventory_diff import InventoryDiffError, parse_inventory  # noqa: E402
from reference_install import (  # noqa: E402
    ReferenceInstallError,
    candidate_venv_path,
    candidate_versions,
    require_candidate_ready,
    venv_python,
)
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 1
SUPPORTED_VERBS = ("GET", "HEAD", "DELETE", "POST", "PUT", "PATCH")
ROOT_COMMAND = "(root)"


class CandidateGenerationError(RuntimeError):
    """Staging cannot be produced or verified; never a partial stage."""


def _sha256(data):
    return hashlib.sha256(data).hexdigest()


def _file_sha256(path):
    return _sha256(Path(path).read_bytes())


def _record_sha256(value):
    return _sha256(json.dumps(value, sort_keys=True,
                              separators=(",", ":")).encode())


def _load_json(path, label):
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except OSError as error:
        raise CandidateGenerationError(
            f"cannot read {label} {path}: {error}") from error
    except json.JSONDecodeError as error:
        raise CandidateGenerationError(
            f"{label} {path} is not valid JSON: {error}") from error
    if not isinstance(data, dict):
        raise CandidateGenerationError(
            f"{label} {path} must contain a JSON object")
    return data


def _check_side(diff, label, side, versions):
    recorded = diff.get(side) or {}
    if recorded.get("oci_cli") != versions.oci_cli \
            or recorded.get("sdk") != versions.sdk:
        raise CandidateGenerationError(
            f"{label} diff records {side} oci-cli "
            f"{recorded.get('oci_cli')} / sdk {recorded.get('sdk')}, "
            f"not {versions.describe()}; refusing to stage from "
            f"diffs for a different pair")


def _commands(records, label):
    commands = []
    for record in records or []:
        if not isinstance(record, dict) \
                or not isinstance(record.get("command"), str):
            raise CandidateGenerationError(
                f"{label} record lacks a command identity: {record!r}")
        commands.append(record["command"])
    if len(commands) != len(set(commands)):
        raise CandidateGenerationError(
            f"{label} records contain duplicate command identities")
    return commands


def combine_diffs(inventory_diff, option_diff, accepted, candidate):
    """Affected identities from both diffs, keyed by command.

    Returns ``{command: {"categories": [...], "option_changes": ...}}``
    after reconciling the two diffs against each other and the
    accepted/candidate pair; inconsistent diffs stage nothing.
    """
    if inventory_diff.get("schema_version") != 1 \
            or inventory_diff.get("kind") != "inventory-diff":
        raise CandidateGenerationError(
            "inventory diff has an unsupported schema; expected "
            "schema_version 1 kind inventory-diff")
    if option_diff.get("schema_version") != 1 \
            or option_diff.get("kind") != "option-diff":
        raise CandidateGenerationError(
            "option diff has an unsupported schema; expected "
            "schema_version 1 kind option-diff")
    if option_diff.get("complete") is not True:
        raise CandidateGenerationError(
            "option diff is not marked complete; incomplete analysis "
            "cannot stage candidate generation")
    for label, diff in (("inventory", inventory_diff),
                        ("option", option_diff)):
        _check_side(diff, label, "accepted", accepted)
        _check_side(diff, label, "candidate", candidate)
    added = _commands(inventory_diff.get("added"), "inventory added")
    removed = _commands(inventory_diff.get("removed"),
                        "inventory removed")
    rerouted = _commands(inventory_diff.get("rerouted"),
                         "inventory rerouted")
    totals = inventory_diff.get("totals") or {}
    for field, records in (("added", added), ("removed", removed),
                           ("rerouted", rerouted)):
        if totals.get(field) != len(records):
            raise CandidateGenerationError(
                f"inventory diff totals record {field}="
                f"{totals.get(field)} but list {len(records)} records")
    if set(added) & set(removed) or set(rerouted) & (set(added)
                                                     | set(removed)):
        raise CandidateGenerationError(
            "inventory diff added/removed/rerouted sets overlap")
    option_added = _commands(option_diff.get("added_commands"),
                             "option added")
    option_removed = _commands(option_diff.get("removed_commands"),
                               "option removed")
    if set(option_added) != set(added) \
            or set(option_removed) != set(removed):
        raise CandidateGenerationError(
            "inventory and option diffs disagree on added/removed "
            "commands; regenerate both diffs for the same pair "
            "before staging")
    affected = {}

    def entry(command):
        return affected.setdefault(command, {
            "categories": [], "option_changes": None})

    for command in added:
        entry(command)["categories"].append("added")
    for command in removed:
        entry(command)["categories"].append("removed")
    for command in rerouted:
        entry(command)["categories"].append("rerouted")
    changed = _commands(option_diff.get("commands"), "option changed")
    if set(changed) & (set(added) | set(removed)):
        raise CandidateGenerationError(
            "option diff reports changes on added/removed commands")
    semantic = help_only = 0
    for record in option_diff.get("commands") or []:
        command = record["command"]
        summary = {
            "semantic": [{"parameter": change.get("parameter"),
                          "change": change.get("change")}
                         for change in
                         record.get("semantic_changes") or []],
            "help": [change.get("parameter") for change in
                     record.get("help_changes") or []],
            "incomparable": record.get("incomparable") or [],
        }
        item = entry(command)
        item["option_changes"] = summary
        if summary["semantic"]:
            item["categories"].append("option-changed")
            semantic += 1
        elif summary["help"]:
            item["categories"].append("help-only")
            help_only += 1
        if summary["incomparable"]:
            item["categories"].append("incomparable")
        if not summary["semantic"] and not summary["help"] \
                and not summary["incomparable"]:
            raise CandidateGenerationError(
                f"option diff lists {command} with no semantic, "
                f"help or incomparable change")
    option_totals = option_diff.get("totals") or {}
    if option_totals.get("semantic_changed_commands") != semantic \
            or option_totals.get("help_only_changed_commands") \
            != help_only:
        raise CandidateGenerationError(
            "option diff totals do not reconcile with its command "
            "records")
    for item in affected.values():
        item["categories"] = sorted(set(item["categories"]))
    return affected


def _read_tsv_records(path, label):
    """``command<TAB>json`` corpus file -> {command: raw json text}."""
    records = {}
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise CandidateGenerationError(
            f"cannot read {label} {path}: {error}") from error
    for number, line in enumerate(text.splitlines(), start=1):
        if not line:
            continue
        command, separator, value = line.partition("\t")
        if not separator or not command:
            raise CandidateGenerationError(
                f"{label} {path}:{number}: malformed record")
        if command in records:
            raise CandidateGenerationError(
                f"{label} {path}:{number}: duplicate command "
                f"{command!r}")
        try:
            json.loads(value)
        except json.JSONDecodeError as error:
            raise CandidateGenerationError(
                f"{label} {path}:{number}: record is not JSON: "
                f"{error}") from error
        records[command] = value
    return records


def _read_shared(path):
    """Per-service zlib JSON dict, or {} when the file is absent."""
    path = Path(path)
    if not path.is_file():
        return {}
    try:
        return json.loads(zlib.decompress(path.read_bytes()))
    except (OSError, ValueError, zlib.error) as error:
        raise CandidateGenerationError(
            f"cannot read shared records {path}: {error}") from error


class _AcceptedCorpus:
    """Accepted records staging merges against; read-only."""

    def __init__(self, root):
        self.root = Path(root)
        data = self.root / "data"
        self.operations = _read_tsv_records(
            data / "generated.tsv", "accepted operations")
        self.cases = _read_tsv_records(
            self.root / "tests" / "generated.tsv", "accepted cases")
        self.gaps = _read_tsv_records(data / "gaps.tsv",
                                      "accepted gaps")
        if set(self.operations) != set(self.cases):
            raise CandidateGenerationError(
                "accepted operation/case correspondence is broken "
                f"({len(self.operations)} operations, "
                f"{len(self.cases)} cases); refusing to stage "
                "against it")
        self.inventory_path = data / "inventory.tsv"
        try:
            self.inventory = parse_inventory(
                self.inventory_path.read_text(encoding="utf-8"),
                source=str(self.inventory_path))
        except (OSError, InventoryDiffError) as error:
            raise CandidateGenerationError(str(error)) from error
        self.manual_routes = set(
            (data / "custom-routes.txt").read_text(
                encoding="utf-8").splitlines())
        self.operations_record = _load_json(
            data / "operations.json", "accepted operations record")
        self.manual_operations = set(self.operations_record)
        self.custom_queue = set()
        queue = data / "custom.tsv"
        if queue.is_file():
            for line in queue.read_text(
                    encoding="utf-8").splitlines()[1:]:
                cells = line.split("\t")
                if len(cells) >= 3:
                    self.custom_queue.add(cells[2])
        self.manifest_keys = set()
        manifest = self.root / "tests" / "cases" / "manifest.json"
        if manifest.is_file():
            try:
                entries = json.loads(manifest.read_text(
                    encoding="utf-8"))
            except (OSError, json.JSONDecodeError):
                entries = []
            if isinstance(entries, list):
                self.manifest_keys = {
                    entry.get("key") for entry in entries
                    if isinstance(entry, dict)}
        self.error_only = set()
        error_only = data / "error-only.tsv"
        if error_only.is_file():
            self.error_only = {
                line.split("\t", 1)[0] for line in
                error_only.read_text(encoding="utf-8").splitlines()
                if line}
        self._shared = {}

    def shared(self, kind, service):
        key = (kind, service)
        if key not in self._shared:
            self._shared[key] = _read_shared(
                self.root / "data" / kind / f"{service}.zlib")
        return self._shared[key]


def classify(command, categories, candidate_row, corpus):
    """Generation path for one affected identity.

    Mirrors ``scripts/generate.py`` eligibility: manual routes are
    separate, custom callbacks outside them and unsupported verbs
    are unsupported, everything else generated is attempted.
    """
    if "removed" in categories:
        return "removed", "command removed in the candidate"
    if command == ROOT_COMMAND or candidate_row is None:
        return "unsupported", \
            "root/global record; no leaf generation path"
    if command in corpus.manual_routes:
        return "manual", "manual route in data/custom-routes.txt"
    if command in corpus.manual_operations:
        return "manual", "manual route in data/operations.json"
    if candidate_row["kind"] == "custom":
        return "unsupported", \
            "custom callback outside data/custom-routes.txt; " \
            "the generator does not attempt it"
    if candidate_row["kind"] != "generated":
        return "unsupported", \
            f"inventory kind {candidate_row['kind']!r} has no " \
            f"generation path"
    if candidate_row["verb"] not in SUPPORTED_VERBS:
        return "unsupported", \
            f"generated verb {candidate_row['verb']!r} is not " \
            f"supported by the generator"
    return "generated", None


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


def _run_step(label, command, env, runner):
    try:
        code, _stdout, stderr = runner(command, env)
    except OSError as error:
        raise CandidateGenerationError(
            f"{label} could not run {command[0]}: {error}; "
            f"staging discarded") from error
    if code != 0:
        tail = "\n".join((stderr or "").strip().splitlines()[-5:])
        raise CandidateGenerationError(
            f"{label} failed (exit {code}); staging discarded and "
            f"partial output cannot be accepted"
            + (f":\n{tail}" if tail else ""))


def _resolve_input(path, root):
    path = Path(path)
    return path if path.is_absolute() else Path(root) / path


def _candidate_inventory(inventory_diff, override, root):
    """Candidate inventory rows the diff was computed from."""
    recorded = inventory_diff.get("candidate") or {}
    path = override or recorded.get("inventory")
    if not path:
        raise CandidateGenerationError(
            "inventory diff records no candidate inventory file; "
            "pass --candidate-inventory so affected route metadata "
            "comes from the candidate extraction")
    path = _resolve_input(path, root)
    try:
        data = path.read_bytes()
    except OSError as error:
        raise CandidateGenerationError(
            f"cannot read candidate inventory {path}: {error}"
        ) from error
    digest = _sha256(data)
    if recorded.get("inventory_sha256") \
            and recorded["inventory_sha256"] != digest:
        raise CandidateGenerationError(
            f"candidate inventory {path} sha256 {digest} does not "
            f"match the inventory diff's recorded "
            f"{recorded['inventory_sha256']}; regenerate the diffs")
    try:
        rows = parse_inventory(data.decode("utf-8"), source=str(path))
    except (UnicodeDecodeError, InventoryDiffError) as error:
        raise CandidateGenerationError(str(error)) from error
    return rows, digest


def _check_inventory_rows(inventory_diff, accepted_rows,
                          candidate_rows, affected):
    for record in inventory_diff.get("added") or []:
        command = record["command"]
        row = candidate_rows.get(command)
        if row is None or any(row[field] != record.get(field)
                              for field in row):
            raise CandidateGenerationError(
                f"added command {command} does not match the "
                f"candidate inventory row; regenerate the diffs")
        if command in accepted_rows:
            raise CandidateGenerationError(
                f"added command {command} is already in the "
                f"accepted inventory; regenerate the diffs")
    for record in inventory_diff.get("removed") or []:
        command = record["command"]
        row = accepted_rows.get(command)
        if row is None or any(row[field] != record.get(field)
                              for field in row):
            raise CandidateGenerationError(
                f"removed command {command} does not match the "
                f"accepted inventory row; regenerate the diffs")
        if command in candidate_rows:
            raise CandidateGenerationError(
                f"removed command {command} is still in the "
                f"candidate inventory; regenerate the diffs")
    for command, item in affected.items():
        if "removed" not in item["categories"] \
                and command != ROOT_COMMAND \
                and command not in candidate_rows:
            raise CandidateGenerationError(
                f"affected command {command} is absent from the "
                f"candidate inventory; regenerate the diffs")


def _shared_records(command, categories, path_kind, corpus, staged,
                    services):
    """Dependent shared records for one affected identity."""
    service = command.split()[0] if command != ROOT_COMMAND else None
    records = []

    def add(record, staged_file, accepted_present,
            candidate_present, action):
        records.append({
            "record": record, "staged_file": staged_file,
            "accepted_present": accepted_present,
            "candidate_present": candidate_present,
            "action": action})

    def merge_action(accepted_present, candidate_present):
        if accepted_present and candidate_present:
            return "replace"
        if candidate_present:
            return "add"
        if accepted_present:
            return "remove"
        return "absent"

    removed = "removed" in categories
    add("inventory", "data/inventory.tsv",
        command in corpus.inventory,
        command in staged["inventory"],
        merge_action(command in corpus.inventory,
                     command in staged["inventory"]))
    add("command-list", "data/commands.txt",
        command in corpus.inventory,
        command in staged["inventory"],
        merge_action(command in corpus.inventory,
                     command in staged["inventory"]))
    for record, staged_file, accepted_map, staged_map in (
            ("generated-operation", "data/generated.tsv",
             corpus.operations, staged["operations"]),
            ("generated-case", "tests/generated.tsv",
             corpus.cases, staged["cases"]),
            ("gap", "data/gaps.tsv", corpus.gaps, staged["gaps"])):
        action = merge_action(command in accepted_map,
                              command in staged_map)
        if path_kind == "manual" and record != "gap" \
                and command in staged_map:
            action = "keep-manual"
        add(record, staged_file, command in accepted_map,
            command in staged_map, action)
    for kind in ("parameters", "help", "templates"):
        if service in services:
            accepted_present = command in corpus.shared(kind, service)
            candidate_present = command in staged[kind].get(
                service, {})
            add(kind, f"data/{kind}/{service}.zlib",
                accepted_present, candidate_present,
                merge_action(accepted_present, candidate_present))
        else:
            add(kind, None, False, None, "review")
    add("custom-route", None, command in corpus.manual_routes,
        None, "manual-review" if command in corpus.manual_routes
        else "absent")
    add("custom-queue", None, command in corpus.custom_queue, None,
        "review" if command in corpus.custom_queue or removed
        else "absent")
    operations_staged = staged.get("operations_record") is not None
    add("operations",
        "data/operations.json" if operations_staged else None,
        command in corpus.manual_operations,
        command in staged["operations_record"]
        if operations_staged else None,
        "manual-review" if command in corpus.manual_operations
        else "absent")
    add("manifest-case", None, command in corpus.manifest_keys,
        None, "manual-review" if command in corpus.manifest_keys
        else "absent")
    add("error-only", None, command in corpus.error_only, None,
        "manual-review" if command in corpus.error_only
        else "absent")
    return records


def _write_tsv(path, records):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        "".join(f"{command}\t{records[command]}\n"
                for command in sorted(records)),
        encoding="utf-8", newline="\n")


def _staged_files(staging):
    return sorted(
        str(path.relative_to(staging))
        for path in Path(staging).rglob("*") if path.is_file())


def stage_candidate(*, accepted, candidate, candidate_venv,
                    inventory_diff, option_diff, inventory_diff_path,
                    option_diff_path, staging_dir, root=ROOT,
                    candidate_inventory=None, runner=_default_runner,
                    gate=require_candidate_ready,
                    inject_failure=False):
    """Stage candidate generation; return the manifest dict.

    Raises ``CandidateGenerationError`` and leaves no staging
    destination behind on any failure.
    """
    root = Path(root)
    staging_dir = Path(staging_dir)
    if not staging_dir.is_absolute():
        staging_dir = root / staging_dir
    staging_dir = staging_dir.resolve()
    resolved_root = root.resolve()
    target = (root / "target").resolve()
    venv = Path(candidate_venv).resolve()
    inside_repo = staging_dir == resolved_root \
        or resolved_root in staging_dir.parents
    inside_target = target in staging_dir.parents
    if (inside_repo and not inside_target) \
            or staging_dir == venv or venv in staging_dir.parents \
            or staging_dir in venv.parents:
        raise CandidateGenerationError(
            f"staging directory {staging_dir} overlaps the "
            f"repository or candidate environment; staging belongs "
            f"in disposable space such as target/, never in the "
            f"accepted corpus")
    if staging_dir.exists() and any(staging_dir.iterdir()):
        raise CandidateGenerationError(
            f"staging directory {staging_dir} already exists and "
            f"is not empty; discard it explicitly before staging "
            f"again so stale output cannot be accepted")
    affected = combine_diffs(inventory_diff, option_diff, accepted,
                             candidate)
    corpus = _AcceptedCorpus(root)
    recorded_accepted = inventory_diff.get("accepted") or {}
    if recorded_accepted.get("inventory_sha256") and \
            recorded_accepted["inventory_sha256"] != _file_sha256(
                corpus.inventory_path):
        raise CandidateGenerationError(
            "inventory diff was computed against a different "
            "accepted inventory than data/inventory.tsv; "
            "regenerate the diffs")
    candidate_rows, candidate_inventory_sha = _candidate_inventory(
        inventory_diff, candidate_inventory, root)
    _check_inventory_rows(inventory_diff, corpus.inventory,
                          candidate_rows, affected)
    try:
        metadata = gate(candidate_venv, candidate)
    except ReferenceInstallError as error:
        raise CandidateGenerationError(
            f"candidate environment is not ready: {error}") from error
    classification = {}
    for command, item in affected.items():
        classification[command] = classify(
            command, item["categories"],
            candidate_rows.get(command), corpus)
    selected = sorted(command for command, (kind, _reason)
                      in classification.items() if kind == "generated")
    manual = sorted(command for command, (kind, _reason)
                    in classification.items() if kind == "manual")
    unsupported = sorted(command for command, (kind, _reason)
                         in classification.items()
                         if kind == "unsupported")
    removed = sorted(command for command, (kind, _reason)
                     in classification.items() if kind == "removed")
    services = sorted({command.split()[0] for command in affected
                       if command != ROOT_COMMAND})
    staging_dir.parent.mkdir(parents=True, exist_ok=True)
    temporary = staging_dir.parent / (
        f".{staging_dir.name}.tmp-{os.getpid()}")
    if temporary.exists():
        shutil.rmtree(temporary)
    temporary.mkdir(parents=True)
    try:
        home = temporary / ".home"
        home.mkdir()
        env = _clean_env(home)
        interpreter = str(venv_python(candidate_venv))
        (temporary / "data").mkdir()
        _run_step(
            "candidate inventory extraction",
            [interpreter, str(ROOT / "scripts" / "inventory.py"),
             "--discover",
             "--expect-oci-cli", candidate.oci_cli,
             "--expect-sdk", candidate.sdk,
             "--output", str(temporary / "data" / "inventory.tsv"),
             "--metadata-output",
             str(temporary / "inventory-metadata.json")],
            env, runner)
        staged_inventory_sha = _file_sha256(
            temporary / "data" / "inventory.tsv")
        if staged_inventory_sha != candidate_inventory_sha:
            raise CandidateGenerationError(
                "re-extracted candidate inventory sha256 "
                f"{staged_inventory_sha} does not match the "
                f"inventory diff's candidate inventory "
                f"{candidate_inventory_sha}; the diffs are stale "
                f"for this candidate environment, staging discarded")
        request = {
            "candidate": {"python": candidate.python,
                          "oci_cli": candidate.oci_cli,
                          "sdk": candidate.sdk},
            "staging_dir": str(temporary),
            "home": str(home / "generate-home"),
            "manual_routes": sorted(corpus.manual_routes),
            "selected": [{"command": command,
                          **candidate_rows[command]}
                         for command in selected],
            "shared_services": services,
            "analyze": sorted(manual + unsupported),
            "operations": bool(set(manual)
                               & corpus.manual_operations),
            "inject_failure": bool(inject_failure),
        }
        request_path = temporary / ".candidate-request.json"
        request_path.write_text(
            json.dumps(request, indent=2, sort_keys=True) + "\n",
            encoding="utf-8", newline="\n")
        _run_step(
            "candidate generation",
            [interpreter,
             str(ROOT / "scripts" / "candidate_generation.py"),
             "--worker", str(request_path)],
            env, runner)
        results = _load_json(temporary / "candidate-generated.json",
                             "candidate generator output")
        if set(results) != set(selected):
            raise CandidateGenerationError(
                "candidate generator output identities do not match "
                f"the selected affected commands (missing "
                f"{sorted(set(selected) - set(results))}, extra "
                f"{sorted(set(results) - set(selected))}); staging "
                f"discarded")
        try:
            published_ops, published_cases, published_gaps = \
                publish_cases.split_results(results)
        except (AssertionError, KeyError, TypeError,
                ValueError) as error:
            raise CandidateGenerationError(
                f"candidate operation/fixture publication failed "
                f"validation: {error}; staging discarded") from error
        analysis = {}
        analysis_path = temporary / "analysis.json"
        if analysis_path.is_file():
            analysis = _load_json(analysis_path,
                                  "manual/unsupported analysis")
        staged_ops = dict(corpus.operations)
        staged_cases = dict(corpus.cases)
        staged_gaps = dict(corpus.gaps)
        for command in removed:
            staged_ops.pop(command, None)
            staged_cases.pop(command, None)
            staged_gaps.pop(command, None)
        for command in unsupported:
            staged_ops.pop(command, None)
            staged_cases.pop(command, None)
            staged_gaps[command] = json.dumps(
                classification[command][1])
        for command, operation in published_ops.items():
            staged_ops[command] = json.dumps(
                operation, separators=(",", ":"))
            staged_cases[command] = json.dumps(
                published_cases[command], separators=(",", ":"))
            staged_gaps.pop(command, None)
        for command, reason in published_gaps.items():
            staged_ops.pop(command, None)
            staged_cases.pop(command, None)
            staged_gaps[command] = json.dumps(reason)
        _write_tsv(temporary / "data" / "generated.tsv", staged_ops)
        _write_tsv(temporary / "tests" / "generated.tsv",
                   staged_cases)
        _write_tsv(temporary / "data" / "gaps.tsv", staged_gaps)
        (temporary / "data" / "commands.txt").write_text(
            "".join(f"{command}\n" for command
                    in sorted(candidate_rows)),
            encoding="utf-8", newline="\n")
        staged_shared = {
            kind: {service: _read_shared(
                temporary / "data" / kind / f"{service}.zlib")
                for service in services}
            for kind in ("parameters", "help", "templates")}
        for kind in ("parameters", "help", "templates"):
            for service in services:
                if not (temporary / "data" / kind
                        / f"{service}.zlib").is_file():
                    raise CandidateGenerationError(
                        f"candidate {kind} extraction left no "
                        f"{service} shared record; staging discarded")
        operations_record = None
        if (temporary / "data" / "operations.json").is_file():
            # operations.store regenerates only its ENABLED subset;
            # merge over the accepted record so hand-added manual
            # entries are preserved for review, never dropped.
            operations_record = dict(corpus.operations_record)
            operations_record.update(_load_json(
                temporary / "data" / "operations.json",
                "staged operations record"))
            (temporary / "data" / "operations.json").write_text(
                json.dumps(operations_record, indent=2) + "\n",
                encoding="utf-8", newline="\n")
        staged = {
            "inventory": candidate_rows,
            "operations": staged_ops, "cases": staged_cases,
            "gaps": staged_gaps, "operations_record":
            operations_record, **staged_shared}
        records = []
        for command in sorted(affected):
            item = affected[command]
            kind, reason = classification[command]
            if kind == "generated":
                status = "published" if command in published_ops \
                    else "gap"
                if status == "gap":
                    reason = published_gaps[command]
            elif kind == "manual":
                status = "manual-review"
            elif kind == "unsupported":
                status = "unsupported"
            else:
                status = "removed"
            generation = {"path": kind, "status": status,
                          "reason": reason}
            if command in published_ops:
                generation["operation_sha256"] = _record_sha256(
                    published_ops[command])
                generation["case_sha256"] = _record_sha256(
                    published_cases[command])
                generation["accepted_operation_sha256"] = \
                    _record_sha256(json.loads(
                        corpus.operations[command])) \
                    if command in corpus.operations else None
                generation["accepted_case_sha256"] = \
                    _record_sha256(json.loads(corpus.cases[command])) \
                    if command in corpus.cases else None
                generation["record_changed"] = (
                    command not in corpus.operations
                    or published_ops[command] != json.loads(
                        corpus.operations[command])
                    or published_cases[command] != json.loads(
                        corpus.cases[command]))
            if command in analysis:
                generation["analysis"] = analysis[command]
            records.append({
                "command": command,
                "categories": item["categories"],
                "accepted_route": corpus.inventory.get(command),
                "candidate_route": candidate_rows.get(command),
                "option_changes": item["option_changes"],
                "generation": generation,
                "shared_records": _shared_records(
                    command, item["categories"], kind, corpus,
                    staged, set(services)),
            })
        totals = {
            "affected": len(affected),
            "added": sum("added" in item["categories"]
                         for item in affected.values()),
            "removed": len(removed),
            "rerouted": sum("rerouted" in item["categories"]
                            for item in affected.values()),
            "option_changed": sum(
                "option-changed" in item["categories"]
                for item in affected.values()),
            "help_only": sum("help-only" in item["categories"]
                             for item in affected.values()),
            "attempted": len(selected),
            "published": len(published_ops),
            "gaps": len(published_gaps),
            "manual": len(manual),
            "unsupported": len(unsupported),
            "shared_services": services,
            "staged_operations": len(staged_ops),
            "staged_cases": len(staged_cases),
            "staged_gaps": len(staged_gaps),
            "candidate_commands": len(candidate_rows),
        }
        manifest = {
            "schema_version": SCHEMA_VERSION,
            "kind": "candidate-generation",
            "complete": True,
            "accepted": {"python": accepted.python,
                         "oci_cli": accepted.oci_cli,
                         "sdk": accepted.sdk},
            "candidate": {
                "python": candidate.python,
                "oci_cli": candidate.oci_cli,
                "sdk": candidate.sdk,
                "venv": str(Path(candidate_venv).resolve()),
                "interpreter": interpreter,
                "actual": (metadata or {}).get("actual"),
            },
            "inputs": {
                "inventory_diff": {
                    "file": Path(inventory_diff_path).name,
                    "sha256": _file_sha256(inventory_diff_path)},
                "option_diff": {
                    "file": Path(option_diff_path).name,
                    "sha256": _file_sha256(option_diff_path)},
                "accepted_inventory_sha256": _file_sha256(
                    corpus.inventory_path),
                "candidate_inventory_sha256":
                    candidate_inventory_sha,
            },
            "totals": totals,
            "affected": records,
            "manual_routes": manual,
            "unsupported": [
                {"command": command,
                 "reason": classification[command][1]}
                for command in unsupported],
            "removals": [
                {"command": record["command"],
                 "shared_records": record["shared_records"]}
                for record in records
                if record["generation"]["status"] == "removed"],
            "unsupported_generation_paths": [
                {"path": "custom queue (data/custom.tsv)",
                 "status": "not-staged",
                 "reason": "queue regeneration joins the full "
                           "custom inventory against generated and "
                           "manual records; review affected custom "
                           "commands instead of auto-regenerating",
                 "affected": sorted(
                     set(affected) & corpus.custom_queue)},
                {"path": "hand-written manifest cases "
                         "(tests/cases/manifest.json)",
                 "status": "manual-review",
                 "reason": "recorded cases are captured and "
                           "reviewed by hand, never regenerated",
                 "affected": sorted(
                     set(affected) & corpus.manifest_keys)},
                {"path": "root/global records "
                         "(data/global-options.txt, data/root.zlib, "
                         "data/datetime.txt)",
                 "status": "not-staged",
                 "reason": "extract.py regenerates globals for "
                           "the whole tree; only staged when a "
                           "reviewed upgrade accepts them",
                 "affected": [ROOT_COMMAND]
                 if ROOT_COMMAND in affected else []},
                {"path": "Rust dispatch and custom implementations",
                 "status": "manual-review",
                 "reason": "candidate data does not implement "
                           "new or changed behavior in Rust",
                 "affected": sorted(manual + unsupported)},
            ],
            "correspondence": {
                "operations": len(staged_ops),
                "cases": len(staged_cases),
                "operation_case_keys_equal":
                    set(staged_ops) == set(staged_cases),
                "published_pairs": len(published_ops),
            },
        }
        for transient in (request_path, analysis_path):
            transient.unlink(missing_ok=True)
        shutil.rmtree(home, ignore_errors=True)
        manifest["files"] = [
            {"path": relative,
             "sha256": _file_sha256(temporary / relative),
             "bytes": (temporary / relative).stat().st_size}
            for relative in _staged_files(temporary)]
        manifest_path = temporary / "manifest.json"
        staging_manifest = temporary / ".manifest.json.tmp"
        staging_manifest.write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n",
            encoding="utf-8", newline="\n")
        os.replace(staging_manifest, manifest_path)
        verify_staging(temporary)
        if staging_dir.exists():
            staging_dir.rmdir()
        os.replace(temporary, staging_dir)
        return manifest
    except BaseException:
        shutil.rmtree(temporary, ignore_errors=True)
        raise


def verify_staging(staging_dir):
    """Verify a complete staging directory; return its manifest.

    Partial output -- no manifest, an incomplete manifest, missing
    or extra files, digest mismatches, broken operation-to-case
    correspondence, a removal still present in staged records -- is
    rejected, so it cannot be accepted as a candidate stage.
    """
    staging = Path(staging_dir)
    manifest_path = staging / "manifest.json"
    if not manifest_path.is_file():
        raise CandidateGenerationError(
            f"{staging} has no manifest.json; partial staging "
            f"output cannot be accepted")
    manifest = _load_json(manifest_path, "staging manifest")
    if manifest.get("schema_version") != SCHEMA_VERSION \
            or manifest.get("kind") != "candidate-generation" \
            or manifest.get("complete") is not True:
        raise CandidateGenerationError(
            f"{manifest_path} is not a complete candidate-"
            f"generation manifest; partial output cannot be "
            f"accepted")
    listed = {}
    for entry in manifest.get("files") or []:
        listed[entry["path"]] = entry
    actual = set(_staged_files(staging)) - {"manifest.json"}
    if set(listed) != actual:
        raise CandidateGenerationError(
            f"staging file set does not match the manifest "
            f"(missing {sorted(set(listed) - actual)}, extra "
            f"{sorted(actual - set(listed))}); partial or tampered "
            f"staging cannot be accepted")
    for relative, entry in listed.items():
        path = staging / relative
        if _file_sha256(path) != entry.get("sha256") \
                or path.stat().st_size != entry.get("bytes"):
            raise CandidateGenerationError(
                f"staged file {relative} does not match its "
                f"manifest digest; staging cannot be accepted")
    operations = _read_tsv_records(staging / "data/generated.tsv",
                                   "staged operations")
    cases = _read_tsv_records(staging / "tests/generated.tsv",
                              "staged cases")
    gaps = _read_tsv_records(staging / "data/gaps.tsv",
                             "staged gaps")
    if set(operations) != set(cases):
        raise CandidateGenerationError(
            "staged operation-to-case correspondence is broken: "
            f"{len(operations)} operations, {len(cases)} cases")
    if set(gaps) & set(operations):
        raise CandidateGenerationError(
            "staged gaps overlap staged operations")
    for command, raw in cases.items():
        case = json.loads(raw)
        if case.get("id") != "generated-" + "-".join(
                command.split()) \
                or case.get("argv", [])[:len(command.split())] \
                != command.split():
            raise CandidateGenerationError(
                f"staged case for {command} does not correspond "
                f"to its operation identity")
    try:
        inventory = parse_inventory(
            (staging / "data/inventory.tsv").read_text(
                encoding="utf-8"),
            source=str(staging / "data/inventory.tsv"))
    except (OSError, InventoryDiffError) as error:
        raise CandidateGenerationError(str(error)) from error
    commands = (staging / "data/commands.txt").read_text(
        encoding="utf-8").splitlines()
    if commands != sorted(inventory):
        raise CandidateGenerationError(
            "staged data/commands.txt does not match the staged "
            "candidate inventory")
    services = (manifest.get("totals") or {}).get(
        "shared_services") or []
    shared = {}
    for kind in ("parameters", "help", "templates"):
        shared[kind] = {}
        for service in services:
            records = _read_shared(
                staging / "data" / kind / f"{service}.zlib")
            shared[kind][service] = records
            leaves = {command for command in inventory
                      if command.split()[0] == service}
            if kind == "parameters" and set(records) != leaves:
                raise CandidateGenerationError(
                    f"staged parameters for {service} do not match "
                    f"the candidate inventory leaves")
            if kind == "help" and not leaves <= set(records):
                raise CandidateGenerationError(
                    f"staged help for {service} misses candidate "
                    f"inventory leaves")
            if kind == "templates" and not set(records) <= leaves:
                raise CandidateGenerationError(
                    f"staged templates for {service} name commands "
                    f"outside the candidate inventory")
    for record in manifest.get("affected") or []:
        command = record["command"]
        status = (record.get("generation") or {}).get("status")
        categories = record.get("categories") or []
        if status == "removed":
            present = [name for name, mapping in (
                ("operations", operations), ("cases", cases),
                ("gaps", gaps), ("inventory", inventory))
                if command in mapping]
            for kind in ("parameters", "help", "templates"):
                service = command.split()[0]
                if command in shared[kind].get(service, {}):
                    present.append(kind)
            if present:
                raise CandidateGenerationError(
                    f"removed command {command} is still present "
                    f"in staged {', '.join(present)}")
        if "added" in categories and command not in inventory:
            raise CandidateGenerationError(
                f"added command {command} is absent from the "
                f"staged candidate inventory")
        if status == "published" and (command not in operations
                                      or command not in cases):
            raise CandidateGenerationError(
                f"published command {command} lacks its staged "
                f"operation/case pair")
        if status in ("gap", "unsupported") \
                and (command in operations or command not in gaps):
            raise CandidateGenerationError(
                f"{status} command {command} must carry a staged "
                f"gap and no operation")
    correspondence = manifest.get("correspondence") or {}
    if correspondence.get("operations") != len(operations) \
            or correspondence.get("cases") != len(cases) \
            or correspondence.get("operation_case_keys_equal") \
            is not True:
        raise CandidateGenerationError(
            "manifest correspondence does not match the staged "
            "operation/case records")
    return manifest


def _normalized_manifest(manifest):
    normalized = json.loads(json.dumps(manifest))
    candidate = normalized.get("candidate") or {}
    for field in ("venv", "interpreter"):
        candidate.pop(field, None)
    normalized.pop("files", None)
    return normalized


def _normalized_file_digest(staging, relative):
    path = Path(staging) / relative
    if relative == "inventory-metadata.json":
        metadata = _load_json(path, "inventory metadata")
        metadata.pop("interpreter", None)
        return _record_sha256(metadata)
    return _file_sha256(path)


def compare_staging(first, second):
    """Normalized digest comparison of two staging directories."""
    manifests = [verify_staging(first), verify_staging(second)]
    differences = []
    if _normalized_manifest(manifests[0]) \
            != _normalized_manifest(manifests[1]):
        differences.append("normalized manifests differ")
    digests = []
    for staging, manifest in zip((first, second), manifests):
        digests.append({
            entry["path"]: _normalized_file_digest(
                staging, entry["path"])
            for entry in manifest["files"]})
    for relative in sorted(set(digests[0]) | set(digests[1])):
        if digests[0].get(relative) != digests[1].get(relative):
            differences.append(f"normalized digest differs: "
                               f"{relative}")
    return {"equal": not differences, "differences": differences,
            "files": len(digests[0])}


def render_text(manifest):
    totals = manifest["totals"]
    candidate = manifest["candidate"]
    accepted = manifest["accepted"]
    lines = [
        "candidate generation staging: "
        f"accepted oci-cli {accepted['oci_cli']} / sdk "
        f"{accepted['sdk']} -> candidate oci-cli "
        f"{candidate['oci_cli']} / sdk {candidate['sdk']} "
        f"(Python {candidate['python']}, {candidate['venv']})",
        f"affected {totals['affected']} (added {totals['added']}, "
        f"removed {totals['removed']}, rerouted "
        f"{totals['rerouted']}, option-changed "
        f"{totals['option_changed']}, help-only "
        f"{totals['help_only']}); attempted {totals['attempted']}, "
        f"published {totals['published']}, gaps {totals['gaps']}, "
        f"manual {totals['manual']}, unsupported "
        f"{totals['unsupported']}",
        f"staged {totals['staged_operations']} operations / "
        f"{totals['staged_cases']} cases / "
        f"{totals['staged_gaps']} gaps for "
        f"{totals['candidate_commands']} candidate commands; "
        f"shared services: "
        f"{', '.join(totals['shared_services']) or 'none'}",
    ]
    for record in manifest["affected"]:
        generation = record["generation"]
        lines.append(
            f"{generation['status']}: {record['command']} "
            f"({', '.join(record['categories'])})"
            + (f" -- {generation['reason']}"
               if generation.get("reason") else ""))
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------
# Worker: runs only under the explicit candidate interpreter.
# ------------------------------------------------------------------

def _shared_batch(entry):
    service, staging = entry
    import click
    import help_data
    import parameters
    import templates
    from extract import walk
    from oci_cli.cli import cli
    from oci_cli.dynamic_loader import load_service

    load_service(service)
    command = cli.commands.get(service)
    if command is None:
        raise RuntimeError(
            f"candidate environment registers no {service} service")
    data = Path(staging) / "data"
    parameters.store(service, walk(command, (service,)), root=data)
    templates.store(service, walk(command, (service,)), root=data)
    help_data.store(service, command, cli, root=data)
    return service


def _analyze_batch(entry):
    service, commands = entry
    import custom
    from oci_cli.cli import cli
    from oci_cli.dynamic_loader import load_service

    load_service(service)
    results = {}
    for path in commands:
        command = cli
        try:
            for word in path.split():
                command = command.commands[word]
            targets, actions = custom.analyze(command)
            results[path] = {"targets": targets, "actions": actions}
        except Exception as error:  # reported, never guessed
            results[path] = {"error": f"{type(error).__name__}: "
                                      f"{error}"}
    return results


def worker_main(request_path):
    """Generate under the candidate interpreter; see module docs."""
    import multiprocessing as mp

    from reference_versions import check_installed, check_interpreter

    request = json.loads(Path(request_path).read_text(
        encoding="utf-8"))
    accepted = load_reference_versions()
    recorded = request["candidate"]
    candidate = candidate_versions(
        accepted, recorded["oci_cli"], recorded["sdk"])
    if candidate.python != recorded["python"]:
        raise SystemExit(
            "candidate request Python does not match the pinned "
            "Python")
    check_interpreter(candidate)
    check_installed(candidate)
    staging = Path(request["staging_dir"])
    if request.get("inject_failure"):
        (staging / "candidate-generated.json").write_text(
            json.dumps({"partial": "injected failure"}) + "\n",
            encoding="utf-8", newline="\n")
        raise SystemExit(
            "injected generator failure after partial output")
    import generate
    import operations as operations_module

    manual = set(request["manual_routes"])
    tasks = defaultdict(list)
    for row in request["selected"]:
        if not generate.eligible(row, manual):
            raise SystemExit(
                f"selected command {row['command']} is not "
                f"eligible for generation; staging must classify "
                f"it manual or unsupported")
        tasks[row["command"].split()[0]].append(row)
    services = request["shared_services"]
    if services:
        with mp.get_context("fork").Pool(
                3, maxtasksperchild=1) as pool:
            list(pool.imap_unordered(
                _shared_batch,
                [(service, str(staging)) for service in services]))
    analyze = defaultdict(list)
    for command in request["analyze"]:
        analyze[command.split()[0]].append(command)
    analysis = {}
    if analyze:
        with mp.get_context("fork").Pool(
                3, maxtasksperchild=1) as pool:
            for group in pool.imap_unordered(
                    _analyze_batch, analyze.items()):
                analysis.update(group)
    (staging / "analysis.json").write_text(
        json.dumps(analysis, indent=2, sort_keys=True) + "\n",
        encoding="utf-8", newline="\n")
    if request.get("operations"):
        operations_module.store(
            staging / "data" / "operations.json", versions=candidate)
    home = Path(request["home"])
    home.mkdir(parents=True, exist_ok=True)
    generate.setup(home)
    os.environ["OCI_PYSDK_PROPAGATION_REQUEST_ID_FILE"] = str(
        home / "request-id")
    results = {}
    if tasks:
        with mp.get_context("fork").Pool(
                3, maxtasksperchild=1) as pool:
            results = {key: value for group in pool.imap_unordered(
                generate.batch, tasks.items())
                for key, value in group.items()}
    # Validate publication before writing anything reviewable.
    publish_cases.split_results(results)
    # Preserve generator key order so published records diff
    # against the accepted corpus without ordering noise.
    (staging / "candidate-generated.json").write_text(
        json.dumps(dict(sorted(results.items())), indent=2) + "\n",
        encoding="utf-8", newline="\n")
    print(f"generated {len(results)} candidate records for "
          f"{len(services)} shared service(s)")
    return 0


def _default_diff_path(kind, accepted, candidate):
    return ROOT / "target" / kind / (
        f"oci-cli-{accepted.oci_cli}-sdk-{accepted.sdk}-vs-"
        f"oci-cli-{candidate.oci_cli}-sdk-{candidate.sdk}") \
        / "diff.json"


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Stage candidate operation and fixture "
                    "regeneration from inventory/option diffs "
                    "without overwriting the accepted corpus "
                    "(manual routes separate, unsupported paths "
                    "reported, partial staging discarded)")
    parser.add_argument(
        "--candidate-oci-cli", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI CLI version (requires "
             "--candidate-sdk)")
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
        "--inventory-diff", type=Path, default=None,
        help="inventory diff JSON (default: target/inventory-diff/"
             "<accepted>-vs-<candidate>/diff.json)")
    parser.add_argument(
        "--option-diff", type=Path, default=None,
        help="option diff JSON (default: target/option-diff/"
             "<accepted>-vs-<candidate>/diff.json)")
    parser.add_argument(
        "--candidate-inventory", type=Path, default=None,
        help="candidate inventory TSV (default: the file recorded "
             "in the inventory diff, digest-checked)")
    parser.add_argument(
        "--staging-dir", type=Path, default=None,
        help="disposable staging destination (default: "
             "target/candidate-generation/<accepted>-vs-"
             "<candidate>/staging); must not already hold output")
    parser.add_argument(
        "--format", choices=("json", "text"), default="text",
        help="summary format (default: text; the full manifest is "
             "staging/manifest.json)")
    parser.add_argument(
        "--inject-generator-failure", action="store_true",
        help="verification hook: fail generation after partial "
             "output and discard staging")
    parser.add_argument(
        "--verify-staging", type=Path, default=None,
        help="verify a staging directory is complete and "
             "correspondent, then exit")
    parser.add_argument(
        "--compare-staging", type=Path, nargs=2, default=None,
        metavar=("A", "B"),
        help="compare two staging directories by normalized "
             "digests, then exit")
    parser.add_argument(
        "--worker", type=Path, default=None,
        help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.worker is not None:
        return worker_main(args.worker)
    try:
        if args.verify_staging is not None:
            manifest = verify_staging(args.verify_staging)
            totals = manifest["totals"]
            print(f"staging verified complete: "
                  f"{args.verify_staging} (affected "
                  f"{totals['affected']}, published "
                  f"{totals['published']}, manual "
                  f"{totals['manual']}, unsupported "
                  f"{totals['unsupported']}, removed "
                  f"{totals['removed']})")
            return 0
        if args.compare_staging is not None:
            comparison = compare_staging(*args.compare_staging)
            if comparison["equal"]:
                print(f"staging directories match by normalized "
                      f"digests ({comparison['files']} files)")
                return 0
            for difference in comparison["differences"]:
                print(difference)
            return 1
        if (args.candidate_oci_cli is None) \
                != (args.candidate_sdk is None):
            parser.error("--candidate-oci-cli and --candidate-sdk "
                         "must be given together")
        if args.candidate_oci_cli is None:
            parser.error("staging requires --candidate-oci-cli and "
                         "--candidate-sdk (or --verify-staging / "
                         "--compare-staging)")
        accepted = load_reference_versions()
        candidate = candidate_versions(
            accepted, args.candidate_oci_cli, args.candidate_sdk)
        candidate_venv = args.candidate_venv \
            if args.candidate_venv is not None \
            else candidate_venv_path(candidate)
        inventory_diff_path = args.inventory_diff \
            if args.inventory_diff is not None else _default_diff_path(
                "inventory-diff", accepted, candidate)
        option_diff_path = args.option_diff \
            if args.option_diff is not None else _default_diff_path(
                "option-diff", accepted, candidate)
        staging_dir = args.staging_dir \
            if args.staging_dir is not None else ROOT / "target" \
            / "candidate-generation" / (
                f"oci-cli-{accepted.oci_cli}-sdk-{accepted.sdk}-vs-"
                f"oci-cli-{candidate.oci_cli}-sdk-{candidate.sdk}") \
            / "staging"
        manifest = stage_candidate(
            accepted=accepted, candidate=candidate,
            candidate_venv=candidate_venv,
            inventory_diff=_load_json(inventory_diff_path,
                                      "inventory diff"),
            option_diff=_load_json(option_diff_path, "option diff"),
            inventory_diff_path=inventory_diff_path,
            option_diff_path=option_diff_path,
            staging_dir=staging_dir,
            candidate_inventory=args.candidate_inventory,
            inject_failure=args.inject_generator_failure)
    except (CandidateGenerationError, ReferenceInstallError,
            ReferenceVersionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if args.format == "json":
        print(json.dumps(manifest, indent=2, sort_keys=True))
    else:
        sys.stdout.write(render_text(manifest))
        print(f"staged candidate generation in {staging_dir} "
              f"(manifest.json); accepted corpus unchanged")
    return 0


if __name__ == "__main__":
    sys.exit(main())
