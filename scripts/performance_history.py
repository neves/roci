#!/usr/bin/env python3
"""Historical storage for performance benchmark results.

Benchmarks (`scripts/performance.py`, `scripts/benchmark-builds.py`) print
one JSON document per run and forget it. This tool imports those documents
into a history directory so maintainers can retrieve comparable samples
over time, and defines the versioned record format future benchmark
families can emit directly.

Layout of a history directory:

    <history>/runs/<run-id>.json   one immutable artifact per record
    <history>/index.json           derived index of the artifacts

A record (schema 1) carries metric, unit, direction, workload, revision,
timestamp, environment, profile, sample count and the raw values; summary
statistics are always recomputed from the raw values on retrieval, never
trusted from the source document. Artifacts are write-once: importing the
same measurement again is an idempotent no-op, and an existing run id with
different content is an error, never an overwrite. The index is derived
state and can be rebuilt from the artifacts with `reindex` at any time
(e.g. after a crash between writing an artifact and updating the index,
or after manually pruning old artifacts).

Run identity is content-addressed by default: the run id is a digest of
metric, unit, direction, workload, revision, profile, environment and raw
values (not the timestamp or source path), so retrying an import of the
same benchmark output always lands on the same run. A genuinely distinct
run whose raw values happen to be identical (possible for integer metrics
such as binary size) can be kept separate with an explicit `--run-id`.

Records are only ever combined into one series when they are compatible:
same metric, unit, direction, workload and profile, and the same platform
(environment system + machine, plus the optional environment label used
to distinguish runner pools of the same platform). Incomparable records
stay stored and retrievable; they are reported as separate series.

Retention: the tool never modifies or deletes artifacts. Records are
small JSON documents; keep the whole history (as a CI artifact, a
committed directory, or an archived tarball). To prune, delete whole
artifact files and run `reindex`; never edit an artifact in place.

See docs/performance.md ("History") for the procedure.
"""

import argparse
import hashlib
import json
import math
import os
import statistics
import sys
from datetime import datetime, timezone
from pathlib import Path

try:
    import fcntl
except ImportError:  # Windows: no flock; imports are single-process there.
    fcntl = None

SCHEMA = 1
KIND = "performance-run"

# Registered metrics: name -> (canonical unit, direction). Importing a
# registered metric with any other unit or direction is rejected, so a
# milliseconds/seconds mix-up can never enter the history. Unregistered
# metrics are accepted with their declared unit and direction (that is how
# future benchmark families extend the format), but series grouping still
# keys on unit and direction, so they are never combined across units.
METRICS = {
    "startup.latency": ("ms", "lower-is-better"),
    "command-resolution.latency": ("ms", "lower-is-better"),
    "signed-request.latency": ("ms", "lower-is-better"),
    "peak-memory.bytes": ("bytes", "lower-is-better"),
    "upload.latency": ("ms", "lower-is-better"),
    "upload.throughput": ("bytes_per_second", "higher-is-better"),
    "download.latency": ("ms", "lower-is-better"),
    "download.throughput": ("bytes_per_second", "higher-is-better"),
    "binary-size.executable_bytes": ("bytes", "lower-is-better"),
    "binary-size.archive_bytes": ("bytes", "lower-is-better"),
    "compilation.seconds": ("s", "lower-is-better"),
}
DIRECTIONS = ("lower-is-better", "higher-is-better")


class HistoryError(Exception):
    """Malformed, incompatible or conflicting history data."""


def canonical_json(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"))


def digest(value):
    return hashlib.sha256(canonical_json(value).encode()).hexdigest()


def parse_timestamp(text, what="timestamp"):
    if not isinstance(text, str) or not text.strip():
        raise HistoryError(f"{what} must be a non-empty ISO 8601 string")
    candidate = text.strip()
    if candidate.endswith(("Z", "z")):
        candidate = candidate[:-1] + "+00:00"
    try:
        parsed = datetime.fromisoformat(candidate)
    except ValueError:
        raise HistoryError(f"{what} is not ISO 8601: {text!r}")
    if parsed.tzinfo is None:
        raise HistoryError(f"{what} must carry a timezone: {text!r}")
    return parsed.astimezone(timezone.utc).isoformat().replace("+00:00", "Z")


def now_timestamp():
    return datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


def _require_string(record, field):
    value = record.get(field)
    if not isinstance(value, str) or not value.strip():
        raise HistoryError(f"record field {field!r} must be a non-empty string")
    return value


def validate_values(values, what="values"):
    if not isinstance(values, list) or not values:
        raise HistoryError(f"{what} must be a non-empty list of raw samples")
    for value in values:
        if isinstance(value, bool) or not isinstance(value, (int, float)):
            raise HistoryError(f"{what} contains a non-numeric sample: {value!r}")
        if not math.isfinite(value):
            raise HistoryError(f"{what} contains a non-finite sample: {value!r}")
        if value < 0:
            raise HistoryError(f"{what} contains a negative sample: {value!r}")
    return list(values)


def validate_record(record):
    """Validate one schema-1 record; return a normalized copy.

    Normalization fixes field order, the timestamp format and the sample
    count (recomputed from the raw values). Unknown extra fields are
    preserved under `context` only if the producer put them there; stray
    top-level fields are rejected so format drift is explicit.
    """
    if not isinstance(record, dict):
        raise HistoryError("record must be a JSON object")
    allowed = {
        "schema", "kind", "run_id", "metric", "unit", "direction",
        "workload", "revision", "timestamp", "environment", "profile",
        "sample_count", "values", "context",
    }
    unknown = sorted(set(record) - allowed)
    if unknown:
        raise HistoryError(f"record has unknown fields: {', '.join(unknown)}")
    if record.get("schema") != SCHEMA:
        raise HistoryError(f"record schema must be {SCHEMA}: {record.get('schema')!r}")
    if record.get("kind") != KIND:
        raise HistoryError(f"record kind must be {KIND!r}: {record.get('kind')!r}")
    metric = _require_string(record, "metric")
    unit = _require_string(record, "unit")
    direction = _require_string(record, "direction")
    if direction not in DIRECTIONS:
        raise HistoryError(f"direction must be one of {DIRECTIONS}: {direction!r}")
    if metric in METRICS and METRICS[metric] != (unit, direction):
        want_unit, want_direction = METRICS[metric]
        raise HistoryError(
            f"metric {metric!r} is registered as {want_unit} "
            f"({want_direction}); refusing incompatible {unit} ({direction})"
        )
    environment = record.get("environment")
    if not isinstance(environment, dict):
        raise HistoryError("environment must be an object with system and machine")
    for field in ("system", "machine"):
        if not isinstance(environment.get(field), str) or not environment[field].strip():
            raise HistoryError(f"environment.{field} must be a non-empty string")
    if "label" in environment and (
        not isinstance(environment["label"], str) or not environment["label"].strip()
    ):
        raise HistoryError("environment.label must be a non-empty string when present")
    values = validate_values(record.get("values"))
    if "sample_count" in record and record["sample_count"] != len(values):
        raise HistoryError(
            f"sample_count {record['sample_count']!r} does not match "
            f"{len(values)} raw values"
        )
    context = record.get("context", {})
    if not isinstance(context, dict):
        raise HistoryError("context must be an object when present")
    normalized = {
        "schema": SCHEMA,
        "kind": KIND,
        "metric": metric,
        "unit": unit,
        "direction": direction,
        "workload": _require_string(record, "workload"),
        "revision": _require_string(record, "revision"),
        "timestamp": parse_timestamp(record.get("timestamp")),
        "environment": environment,
        "profile": _require_string(record, "profile"),
        "sample_count": len(values),
        "values": values,
        "context": context,
    }
    run_id = record.get("run_id")
    if run_id is not None:
        if not isinstance(run_id, str) or not run_id.strip():
            raise HistoryError("run_id must be a non-empty string when present")
        if any(c in run_id for c in "/\\") or run_id in (".", ".."):
            raise HistoryError(f"run_id must be a plain file name component: {run_id!r}")
        normalized["run_id"] = run_id
    return normalized


def identity_content(record):
    """The fields that make two records the same measurement."""
    return {
        field: record[field]
        for field in (
            "metric", "unit", "direction", "workload", "revision",
            "environment", "profile", "values",
        )
    }


def assign_run_id(record):
    """Return the record with its stable run id (explicit or content digest)."""
    record = dict(record)
    if "run_id" not in record:
        record["run_id"] = "run-" + digest(identity_content(record))[:24]
    return record


def summarize_values(values):
    """Statistics recomputed from raw values (nearest-rank p95)."""
    ordered = sorted(values)
    n = len(ordered)
    rank = max(1, -(-95 * n // 100))
    return {
        "count": n,
        "min": ordered[0],
        "mean": statistics.fmean(ordered),
        "median": statistics.median(ordered),
        "p95": ordered[min(rank, n) - 1],
        "max": ordered[-1],
        "spread": ordered[-1] - ordered[0],
        "stdev": statistics.pstdev(ordered) if n > 1 else 0.0,
    }


def compatibility_key(record):
    """Records may only be combined when every element matches."""
    environment = record["environment"]
    return (
        record["metric"],
        record["unit"],
        record["direction"],
        record["workload"],
        record["profile"],
        environment["system"],
        environment["machine"],
        environment.get("label", ""),
    )


def environment_key(record):
    environment = record["environment"]
    key = f"{environment['system']}/{environment['machine']}"
    if environment.get("label"):
        key += f" ({environment['label']})"
    return key


# --------------------------------------------------------------------------
# Import: benchmark documents -> records
# --------------------------------------------------------------------------

def _base_record(metric, workload, revision, timestamp, environment,
                 profile, values, context):
    unit, direction = METRICS[metric]
    return validate_record({
        "schema": SCHEMA,
        "kind": KIND,
        "metric": metric,
        "unit": unit,
        "direction": direction,
        "workload": workload,
        "revision": revision,
        "timestamp": timestamp,
        "environment": environment,
        "profile": profile,
        "values": values,
        "context": context,
    })


def _document_context(document, case=None):
    context = {
        key: document[key]
        for key in ("benchmark", "workload", "binary", "host", "cache_state",
                    "warmups", "timeout_s", "method", "order", "version",
                    "stripping", "fault_injection", "endpoint", "namespace",
                    "bucket", "object", "temporary_files_removed",
                    "expected_version")
        if key in document
    }
    if case is not None:
        context["case"] = {
            key: value for key, value in case.items()
            if not key.startswith("samples") and key not in ("summary", "throughput")
        }
    return context


def _host_environment(document, label):
    host = document.get("host")
    if not isinstance(host, dict):
        raise HistoryError("benchmark document has no host context")
    environment = dict(host)
    if label:
        environment["label"] = label
    return environment


def _binary_fields(document, revision_override):
    binary = document.get("binary")
    if not isinstance(binary, dict):
        raise HistoryError("benchmark document has no binary context")
    revision = revision_override or binary.get("revision")
    if not revision or revision == "unknown":
        raise HistoryError(
            "benchmark document carries no revision; re-run the benchmark "
            "with --revision or pass --revision to import"
        )
    profile = binary.get("profile")
    if not profile:
        raise HistoryError("benchmark document carries no build profile")
    return revision, profile


def records_from_benchmark(document, *, timestamp, revision_override=None,
                           environment_label=None):
    """Convert one performance.py document. Returns (records, skipped)."""
    if not isinstance(document, dict) or document.get("schema") != 1:
        raise HistoryError("not a schema-1 benchmark document")
    benchmark = document.get("benchmark")
    records, skipped = [], []

    if benchmark == "binary-size":
        revision = revision_override or document.get("revision")
        if not revision or revision == "unknown":
            raise HistoryError("binary-size document carries no revision")
        for row in document.get("targets", []):
            platform_name = row.get("platform")
            if row.get("status") != "present":
                skipped.append({
                    "workload": platform_name,
                    "reason": "platform artifact absent; never stored as zero",
                })
                continue
            environment = {"system": platform_name, "machine": row.get("target")}
            if environment_label:
                environment["label"] = environment_label
            context = _document_context(document, row)
            for metric, field in (
                ("binary-size.executable_bytes", "executable_bytes"),
                ("binary-size.archive_bytes", "archive_bytes"),
            ):
                records.append(_base_record(
                    metric, platform_name, revision, timestamp, environment,
                    document.get("profile", "release"), [row[field]], context,
                ))
        return records, skipped

    revision, profile = _binary_fields(document, revision_override)
    environment = _host_environment(document, environment_label)

    if benchmark == "startup":
        records.append(_base_record(
            "startup.latency", document.get("workload", "--version"),
            revision, timestamp, environment, profile,
            document.get("samples_ms"), _document_context(document),
        ))
        return records, skipped

    case_metrics = {
        "command-resolution": [("command-resolution.latency", "samples_ms")],
        "signed-request": [("signed-request.latency", "samples_ms")],
        "peak-memory": [("peak-memory.bytes", "samples_peak_bytes")],
        "upload-throughput": [
            ("upload.throughput", "samples_verified_useful_bytes_per_second"),
            ("upload.latency", "samples_ms"),
        ],
        "download-throughput": [
            ("download.throughput", "samples_verified_useful_bytes_per_second"),
            ("download.latency", "samples_ms"),
        ],
    }
    if benchmark not in case_metrics:
        raise HistoryError(f"unknown benchmark family: {benchmark!r}")
    cases = document.get("cases")
    if not isinstance(cases, list) or not cases:
        raise HistoryError(f"{benchmark} document has no cases")
    for case in cases:
        workload = case.get("case")
        if not isinstance(workload, str) or not workload:
            raise HistoryError(f"{benchmark} case has no case label")
        for metric, field in case_metrics[benchmark]:
            values = case.get(field)
            if values == []:
                # e.g. download throughput of an empty payload: no rate
                # exists, and none is manufactured.
                skipped.append({
                    "metric": metric, "workload": workload,
                    "reason": f"{field} is empty; no samples to store",
                })
                continue
            records.append(_base_record(
                metric, workload, revision, timestamp, environment, profile,
                values, _document_context(document, case),
            ))
    return records, skipped


def records_from_compilation(lines, *, timestamp, revision_override=None,
                             environment_label=None):
    """Convert benchmark-builds.py JSON-lines output (context + summary)."""
    context_doc = summary_doc = None
    for line in lines:
        line = line.strip()
        if not line:
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as exc:
            raise HistoryError(f"compilation output is not JSON lines: {exc}")
        if row.get("record") == "context":
            context_doc = row
        elif row.get("record") == "summary":
            summary_doc = row
    if context_doc is None or summary_doc is None:
        raise HistoryError(
            "compilation output needs both context and summary records; "
            "a partial run is not imported"
        )
    if not revision_override:
        raise HistoryError(
            "compilation output carries no revision; pass --revision to import"
        )
    machine = context_doc.get("machine") or {}
    environment = dict(machine)
    if environment_label:
        environment["label"] = environment_label
    context = {
        key: context_doc[key]
        for key in ("benchmark", "workload", "freshness_note", "reps",
                    "skip_clean", "compiler", "jobs", "wrapper",
                    "profile_definitions", "source_digest", "cache_state")
        if key in context_doc
    }
    records = []
    for profile, scenarios in sorted(summary_doc.get("profiles", {}).items()):
        for scenario, stats in sorted(scenarios.items()):
            records.append(_base_record(
                "compilation.seconds", scenario, revision_override, timestamp,
                environment, profile, stats.get("seconds"),
                {**context, "case": {
                    "rebuilt": stats.get("rebuilt"),
                    "rebuilt_count": stats.get("rebuilt_count"),
                    "rebuilt_sets_consistent":
                        stats.get("rebuilt_sets_consistent"),
                }},
            ))
    if not records:
        raise HistoryError("compilation summary has no profile/scenario rows")
    return records, []


def load_import_file(path, *, timestamp, revision_override=None,
                     environment_label=None):
    """Records from one file: history record, benchmark doc, or JSON lines."""
    text = Path(path).read_text()
    try:
        document = json.loads(text)
    except json.JSONDecodeError:
        document = None
    if isinstance(document, dict) and document.get("kind") == KIND:
        record = validate_record(document)
        if revision_override:
            record["revision"] = revision_override
        if environment_label:
            record["environment"] = {**record["environment"],
                                     "label": environment_label}
        return [validate_record(record)], []
    if isinstance(document, dict) and "benchmark" in document:
        return records_from_benchmark(
            document, timestamp=timestamp,
            revision_override=revision_override,
            environment_label=environment_label,
        )
    if document is None:
        return records_from_compilation(
            text.splitlines(), timestamp=timestamp,
            revision_override=revision_override,
            environment_label=environment_label,
        )
    raise HistoryError(
        f"{path}: neither a history record, a benchmark document, "
        "nor compilation JSON lines"
    )


# --------------------------------------------------------------------------
# Storage: immutable artifacts + derived index
# --------------------------------------------------------------------------

class History:
    def __init__(self, root):
        self.root = Path(root)
        self.runs_dir = self.root / "runs"
        self.index_path = self.root / "index.json"

    def _lock(self):
        self.root.mkdir(parents=True, exist_ok=True)
        handle = open(self.root / ".lock", "a+")
        if fcntl is not None:
            fcntl.flock(handle, fcntl.LOCK_EX)
        return handle

    def artifact_path(self, run_id):
        return self.runs_dir / f"{run_id}.json"

    def read_artifact(self, run_id):
        path = self.artifact_path(run_id)
        if not path.is_file():
            raise HistoryError(f"no such run in history: {run_id}")
        try:
            record = json.loads(path.read_text())
        except json.JSONDecodeError as exc:
            raise HistoryError(f"artifact {path} is not valid JSON: {exc}")
        record = validate_record(record)
        if record.get("run_id") != run_id:
            raise HistoryError(
                f"artifact {path} carries run_id {record.get('run_id')!r}"
            )
        return record

    def _index_entry(self, record):
        return {
            "run_id": record["run_id"],
            "metric": record["metric"],
            "unit": record["unit"],
            "direction": record["direction"],
            "workload": record["workload"],
            "revision": record["revision"],
            "timestamp": record["timestamp"],
            "profile": record["profile"],
            "environment": environment_key(record),
            "sample_count": record["sample_count"],
            "artifact": f"runs/{record['run_id']}.json",
            "artifact_sha256": hashlib.sha256(
                self.artifact_path(record["run_id"]).read_bytes()
            ).hexdigest(),
        }

    def _write_index(self, entries):
        entries = sorted(
            entries, key=lambda e: (e["timestamp"], e["run_id"])
        )
        payload = {"schema": SCHEMA, "kind": "performance-history-index",
                   "runs": entries}
        tmp = self.root / f".index.json.tmp-{os.getpid()}"
        tmp.write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n")
        os.replace(tmp, self.index_path)
        return entries

    def read_index(self):
        if not self.index_path.is_file():
            return []
        try:
            payload = json.loads(self.index_path.read_text())
        except json.JSONDecodeError as exc:
            raise HistoryError(
                f"index {self.index_path} is not valid JSON ({exc}); "
                "rebuild it with reindex"
            )
        if payload.get("kind") != "performance-history-index" or \
                not isinstance(payload.get("runs"), list):
            raise HistoryError(
                f"index {self.index_path} is malformed; rebuild it with reindex"
            )
        ids = [entry.get("run_id") for entry in payload["runs"]]
        if len(ids) != len(set(ids)):
            raise HistoryError("index contains duplicate run ids; run reindex")
        return payload["runs"]

    def scan_artifacts(self):
        records = []
        if self.runs_dir.is_dir():
            for path in sorted(self.runs_dir.glob("*.json")):
                records.append(self.read_artifact(path.stem))
        return records

    def reindex(self):
        with self._lock():
            records = self.scan_artifacts()
            return self._write_index([self._index_entry(r) for r in records])

    def import_records(self, records):
        """Store records immutably. Returns one result dict per record."""
        prepared = [assign_run_id(validate_record(r)) for r in records]
        # Validate the whole batch against itself before writing anything,
        # so a conflicting batch imports nothing.
        by_id = {}
        for record in prepared:
            prior = by_id.get(record["run_id"])
            if prior is not None and \
                    identity_content(prior) != identity_content(record):
                raise HistoryError(
                    f"run id {record['run_id']} is used for two different "
                    "measurements in one import"
                )
            by_id[record["run_id"]] = record
        with self._lock():
            self.runs_dir.mkdir(parents=True, exist_ok=True)
            for record in by_id.values():
                path = self.artifact_path(record["run_id"])
                if path.is_file():
                    existing = self.read_artifact(record["run_id"])
                    if identity_content(existing) != identity_content(record):
                        raise HistoryError(
                            f"run id {record['run_id']} already exists with "
                            "different content; artifacts are immutable, "
                            "choose another --run-id"
                        )
            results = []
            for record in prepared:
                path = self.artifact_path(record["run_id"])
                if path.is_file():
                    results.append({**self._summary(record),
                                    "status": "already-present"})
                    continue
                tmp = self.runs_dir / f".{record['run_id']}.tmp-{os.getpid()}"
                tmp.write_text(
                    json.dumps(record, indent=2, sort_keys=True) + "\n"
                )
                try:
                    os.link(tmp, path)  # fails rather than overwriting
                except FileExistsError:
                    results.append({**self._summary(record),
                                    "status": "already-present"})
                else:
                    path.chmod(0o444)
                    results.append({**self._summary(record),
                                    "status": "stored"})
                finally:
                    tmp.unlink(missing_ok=True)
            # The index is rebuilt from the artifacts, so a retry after a
            # crash between artifact and index writes heals the index.
            self._write_index(
                [self._index_entry(r) for r in self.scan_artifacts()]
            )
            return results

    @staticmethod
    def _summary(record):
        return {
            "run_id": record["run_id"],
            "metric": record["metric"],
            "unit": record["unit"],
            "workload": record["workload"],
            "revision": record["revision"],
            "profile": record["profile"],
            "environment": environment_key(record),
            "sample_count": record["sample_count"],
        }

    def verify(self):
        """Check index/artifact consistency; return a report dict."""
        records = self.scan_artifacts()
        entries = self.read_index()
        indexed = {entry["run_id"]: entry for entry in entries}
        problems = []
        for record in records:
            entry = indexed.get(record["run_id"])
            if entry is None:
                problems.append(f"{record['run_id']}: artifact not in index")
                continue
            expected = self._index_entry(record)
            for field, value in expected.items():
                if entry.get(field) != value:
                    problems.append(
                        f"{record['run_id']}: index {field} "
                        f"{entry.get(field)!r} != artifact {value!r}"
                    )
        for run_id in indexed:
            if not self.artifact_path(run_id).is_file():
                problems.append(f"{run_id}: index entry without artifact")
        return {"runs": len(records), "indexed": len(entries),
                "problems": problems, "ok": not problems}


def series_groups(records):
    """Group records into compatible series; never combine incompatible."""
    groups = {}
    for record in records:
        groups.setdefault(compatibility_key(record), []).append(record)
    result = []
    for key in sorted(groups):
        runs = sorted(groups[key],
                      key=lambda r: (r["timestamp"], r["run_id"]))
        pooled = [value for run in runs for value in run["values"]]
        result.append({
            "metric": key[0], "unit": key[1], "direction": key[2],
            "workload": key[3], "profile": key[4],
            "environment": environment_key(runs[0]),
            "runs": [{
                "run_id": run["run_id"],
                "revision": run["revision"],
                "timestamp": run["timestamp"],
                "values": run["values"],
                "statistics": summarize_values(run["values"]),
            } for run in runs],
            "pooled_statistics": summarize_values(pooled),
        })
    return result


# --------------------------------------------------------------------------
# CLI
# --------------------------------------------------------------------------

def cmd_import(args):
    timestamp = parse_timestamp(args.timestamp) if args.timestamp \
        else now_timestamp()
    records, skipped = [], []
    for path in args.files:
        file_records, file_skipped = load_import_file(
            path, timestamp=timestamp,
            revision_override=args.revision,
            environment_label=args.environment_label,
        )
        records.extend(file_records)
        skipped.extend({**item, "source": str(path)} for item in file_skipped)
    if args.run_id:
        if len(records) != 1:
            raise HistoryError(
                "--run-id applies to a single record; this import "
                f"produces {len(records)}"
            )
        records[0]["run_id"] = args.run_id
        records[0] = validate_record(records[0])
    history = History(args.history)
    results = history.import_records(records)
    return {"history": str(history.root), "imported": results,
            "skipped": skipped}


def cmd_list(args):
    history = History(args.history)
    entries = history.read_index()
    if args.metric:
        entries = [e for e in entries if e["metric"] == args.metric]
    if args.revision:
        entries = [e for e in entries if e["revision"] == args.revision]
    return {"history": str(history.root), "runs": entries}


def cmd_show(args):
    history = History(args.history)
    record = history.read_artifact(args.run_id)
    return {**record, "statistics": summarize_values(record["values"])}


def cmd_series(args):
    history = History(args.history)
    records = [
        record for record in history.scan_artifacts()
        if record["metric"] == args.metric
        and (args.workload is None or record["workload"] == args.workload)
        and (args.profile is None or record["profile"] == args.profile)
        and (args.environment is None
             or environment_key(record) == args.environment)
    ]
    return {"history": str(history.root), "metric": args.metric,
            "series": series_groups(records)}


def cmd_reindex(args):
    history = History(args.history)
    entries = history.reindex()
    return {"history": str(history.root), "indexed": len(entries)}


def cmd_verify(args):
    history = History(args.history)
    report = history.verify()
    if not report["ok"]:
        raise HistoryError(
            "history verification failed: " + "; ".join(report["problems"])
        )
    return {"history": str(history.root), **report}


def add_history_argument(parser):
    parser.add_argument(
        "--history", default="target/performance-history",
        help="history directory (default: target/performance-history)",
    )


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    import_parser = sub.add_parser(
        "import", help="import benchmark JSON, compilation JSON lines, "
                       "or a history record")
    add_history_argument(import_parser)
    import_parser.add_argument("files", nargs="+")
    import_parser.add_argument(
        "--timestamp", default=None,
        help="ISO 8601 run timestamp (default: now, UTC); ignored on "
             "idempotent reimport of an existing run")
    import_parser.add_argument(
        "--revision", default=None,
        help="revision override; required for compilation output, which "
             "carries none")
    import_parser.add_argument(
        "--environment-label", default=None,
        help="label distinguishing this runner pool from other machines "
             "of the same platform; part of comparability")
    import_parser.add_argument(
        "--run-id", default=None,
        help="explicit run identity (single-record imports only)")
    import_parser.set_defaults(func=cmd_import)

    list_parser = sub.add_parser("list", help="list indexed runs")
    add_history_argument(list_parser)
    list_parser.add_argument("--metric", default=None)
    list_parser.add_argument("--revision", default=None)
    list_parser.set_defaults(func=cmd_list)

    show_parser = sub.add_parser(
        "show", help="show one run with statistics recomputed from raw values")
    add_history_argument(show_parser)
    show_parser.add_argument("run_id")
    show_parser.set_defaults(func=cmd_show)

    series_parser = sub.add_parser(
        "series", help="comparable series for a metric; incompatible "
                       "environments/profiles/units stay separate")
    add_history_argument(series_parser)
    series_parser.add_argument("--metric", required=True)
    series_parser.add_argument("--workload", default=None)
    series_parser.add_argument("--profile", default=None)
    series_parser.add_argument(
        "--environment", default=None,
        help="exact environment key as shown by list, e.g. Linux/x86_64")
    series_parser.set_defaults(func=cmd_series)

    reindex_parser = sub.add_parser(
        "reindex", help="rebuild the derived index from the artifacts")
    add_history_argument(reindex_parser)
    reindex_parser.set_defaults(func=cmd_reindex)

    verify_parser = sub.add_parser(
        "verify", help="check index/artifact consistency and hashes")
    add_history_argument(verify_parser)
    verify_parser.set_defaults(func=cmd_verify)

    args = parser.parse_args(argv)
    try:
        result = args.func(args)
    except HistoryError as exc:
        print(f"performance history failed: {exc}", file=sys.stderr)
        return 1
    except OSError as exc:
        print(f"performance history failed: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
