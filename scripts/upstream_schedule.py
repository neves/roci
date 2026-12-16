#!/usr/bin/env python3
"""Scheduled upstream detection with duplicate-notice suppression.

This is the entry point of ``.github/workflows/upstream-check.yml``;
the workflow itself only checks out the repository, restores and
saves the state cache, uploads the report artifact and calls this
script, so the whole decision logic can be rehearsed locally with
recorded metadata:

    python3 scripts/upstream_schedule.py \
        --metadata-file recorded-pypi.json \
        --state-file /tmp/state/state.json \
        --report-dir /tmp/report

It runs ``scripts/upstream_check.py --json`` as a subprocess (the
detector stays the single source of detection semantics and exit
codes), then decides what a maintainer should see:

- A candidate status (``newer``, ``prerelease``, ``withdrawn`` or
  ``incompatible``) whose candidate identity differs from the last
  successfully reported one emits one ``::notice::`` annotation and
  a "new candidate" summary. Repeating the identical candidate is
  reported in the summary as already reported, with no notice.
- ``unchanged`` never notices and preserves the last reported
  candidate identity, so a candidate that disappears and reappears
  unchanged is not announced twice.
- Detector failure (``unknown``, a local configuration error, or an
  unusable detector result) emits ``::error::``, exits 1 so the
  workflow run is visibly red, and never writes the state file:
  failure cannot advance, erase or create the last successfully
  reported candidate. Retrying is a manual workflow dispatch (or
  re-running the failed run) once the cause is gone.

The state file is deliberately separate from the accepted pins in
``reference-versions.json``. The workflow persists it in the
Actions cache (no repository write, ``contents: read`` only); if
that cache is evicted or corrupt, the next candidate is announced
once more rather than silently dropped. Nothing here opens a
proposal or modifies the active reference.

Exit codes: 0 for every successfully determined status (including
a new candidate), 1 when detection failed. The detector's own exit
code is preserved in the summary, the report and the step outputs.
"""

import argparse
import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
DETECTOR = HERE / "upstream_check.py"
STATE_SCHEMA_VERSION = 1
CANDIDATE_STATUSES = ("newer", "prerelease", "withdrawn",
                      "incompatible")
SUCCESS_STATUSES = ("unchanged",) + CANDIDATE_STATUSES
# Mirrors upstream_check.EXIT_CODES; a mismatch means the detector
# result cannot be trusted and is treated as a failure.
DETECTOR_EXIT_CODES = {
    "unchanged": 0,
    "newer": 10,
    "prerelease": 11,
    "withdrawn": 12,
    "incompatible": 13,
    "unknown": 2,
}


def candidate_identity(result):
    """Stable identity of the reported candidate, or ``None``.

    Covers the status, the accepted pins it was compared against
    and the candidate's version, classification and file identity
    (filename, SHA-256 digest, yanked flag), so a re-uploaded or
    newly yanked file for the same version counts as a new report.
    ``unchanged`` has no candidate identity.
    """
    if result["status"] not in CANDIDATE_STATUSES:
        return None
    candidate = result.get("candidate")
    if candidate is None:
        # The accepted pin itself was withdrawn and nothing newer
        # exists; the accepted record is the identity.
        identity = {
            "status": result["status"],
            "accepted": result["accepted"],
            "candidate": None,
        }
    else:
        identity = {
            "status": result["status"],
            "accepted": result["accepted"],
            "candidate": {
                "version": candidate["version"],
                "classification": candidate["classification"],
                "files": sorted(
                    [entry["filename"], entry.get("sha256"),
                     bool(entry.get("yanked"))]
                    for entry in candidate.get("files", [])),
            },
        }
    canonical = json.dumps(identity, sort_keys=True,
                           separators=(",", ":"))
    return hashlib.sha256(canonical.encode()).hexdigest()


def load_state(path):
    """Return ``(state, warning)``; missing history is not an error.

    A corrupt state file is reported as a warning and treated as
    missing history: the next candidate is announced once more
    instead of every run failing until the cache expires.
    """
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return None, None
    except OSError as error:
        return None, f"cannot read state file {path}: {error}"
    try:
        state = json.loads(raw)
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        return None, f"ignoring corrupt state file {path}: {error}"
    if not isinstance(state, dict) or \
            state.get("schema_version") != STATE_SCHEMA_VERSION or \
            not (state.get("candidate_identity") is None or
                 isinstance(state.get("candidate_identity"), str)):
        return None, f"ignoring unrecognized state file {path}"
    return state, None


def write_state(path, state):
    """Write state atomically so a killed run cannot corrupt it."""
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_text(
        json.dumps(state, indent=2, sort_keys=True) + "\n")
    temporary.replace(path)


def run_detector(args):
    """Run the detector; return ``(exit_code, result_or_None, stderr)``."""
    command = [sys.executable, str(DETECTOR), "--json",
               "--timeout", str(args.timeout)]
    if args.metadata_file is not None:
        command += ["--metadata-file", str(args.metadata_file)]
    if args.reference_file is not None:
        command += ["--reference-file", str(args.reference_file)]
    try:
        completed = subprocess.run(
            command, capture_output=True, text=True,
            # The detector bounds its own fetch by --timeout; this
            # outer bound only guards a wedged subprocess.
            timeout=args.timeout + 30)
    except subprocess.TimeoutExpired:
        return None, None, "detector subprocess timed out"
    except OSError as error:
        return None, None, f"cannot run detector: {error}"
    result = None
    if completed.stdout.strip():
        try:
            parsed = json.loads(completed.stdout)
        except json.JSONDecodeError:
            parsed = None
        if isinstance(parsed, dict) and \
                parsed.get("schema_version") == 1 and \
                parsed.get("status") in DETECTOR_EXIT_CODES and \
                isinstance(parsed.get("accepted"), dict) and \
                isinstance(parsed.get("explanation"), str):
            result = parsed
    return completed.returncode, result, completed.stderr.strip()


def _annotation(kind, title, message):
    escaped = (message.replace("%", "%25")
               .replace("\r", "%0D").replace("\n", "%0A"))
    return f"::{kind} title={title}::{escaped}"


def _candidate_label(result):
    candidate = result.get("candidate")
    if candidate is not None:
        return candidate["version"]
    if result["status"] == "withdrawn":
        return f"{result['accepted']['version']} (accepted pin)"
    return None


def summarize(result, detector_exit, decision, identity,
              prior_identity, warning, error_detail):
    """Markdown run summary; also the uploaded report's summary."""
    lines = ["## Upstream OCI CLI check", ""]
    if result is None:
        lines += [
            "- **Result:** detection failed; no candidate state "
            "was advanced.",
            f"- **Detector exit code:** {detector_exit}",
        ]
        if error_detail:
            lines.append(f"- **Error:** {error_detail}")
    else:
        accepted = result["accepted"]
        label = _candidate_label(result)
        lines += [
            f"- **Status:** `{result['status']}`",
            f"- **Accepted pin:** oci-cli {accepted['version']} "
            f"(Python {accepted['python']})",
        ]
        if label is not None:
            lines.append(f"- **Candidate:** {label}")
        lines += [
            f"- **Detector exit code:** {detector_exit}",
            f"- **Explanation:** {result['explanation']}",
        ]
    if decision == "notice":
        lines.append(
            "- **Notice:** new candidate; this is the single "
            "announcement for this candidate identity.")
    elif decision == "duplicate":
        lines.append(
            "- **Notice:** suppressed; this candidate identity "
            "was already reported by an earlier successful run.")
    elif decision == "unchanged":
        lines.append("- **Notice:** none; no newer candidate.")
    elif decision == "failure":
        lines.append(
            "- **Notice:** detection failed, so the last "
            "successfully reported candidate was left unchanged. "
            "Retry with **Run workflow** on the default branch "
            "(or re-run this run) once the cause is gone.")
    if identity is not None:
        lines.append(f"- **Candidate identity:** `{identity}`")
    if prior_identity is not None and prior_identity != identity:
        lines.append(
            f"- **Previously reported identity:** "
            f"`{prior_identity}`")
    if warning:
        lines.append(f"- **Warning:** {warning}")
    lines += [
        "",
        "The accepted pins in `reference-versions.json` were not "
        "modified and no proposal was opened. The full detector "
        "result is in this run's `upstream-check-*` artifact "
        "(`result.json`); see the README development section for "
        "how to inspect the latest run.",
        "",
    ]
    return "\n".join(lines)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Run upstream detection for the scheduled "
                    "workflow, suppressing duplicate candidate "
                    "notices via a state file kept outside the "
                    "repository (Actions cache)")
    parser.add_argument(
        "--state-file", type=Path, required=True,
        help="last successfully reported candidate identity; "
             "written only after successful detection")
    parser.add_argument(
        "--report-dir", type=Path, required=True,
        help="directory for result.json and summary.md "
             "(uploaded as the run artifact)")
    parser.add_argument(
        "--metadata-file", type=Path, default=None,
        help="recorded PyPI JSON to replay instead of fetching "
             "(rehearsals and tests)")
    parser.add_argument(
        "--reference-file", type=Path, default=None,
        help="reference record to read "
             "(default: reference-versions.json)")
    parser.add_argument(
        "--timeout", type=float, default=15.0,
        help="detector fetch timeout in seconds (default: 15)")
    parser.add_argument(
        "--renotify", action="store_true",
        help="announce the candidate even if its identity was "
             "already reported (manual dispatch option)")
    args = parser.parse_args(argv)
    if not 0 < args.timeout <= 60:
        parser.error("--timeout must be in (0, 60] seconds")

    prior_state, warning = load_state(args.state_file)
    prior_identity = (prior_state or {}).get("candidate_identity")
    detector_exit, result, stderr = run_detector(args)

    failure = None
    if result is None:
        failure = stderr or "detector produced no usable result"
    elif DETECTOR_EXIT_CODES[result["status"]] != detector_exit:
        failure = (f"detector exit code {detector_exit} does not "
                   f"match status {result['status']!r}")
        result = None
    elif result["status"] == "unknown":
        failure = result["explanation"]

    identity = candidate_identity(result) if result else None
    if failure is not None:
        decision = "failure"
    elif identity is None:
        decision = "unchanged"
    elif identity == prior_identity and not args.renotify:
        decision = "duplicate"
    else:
        decision = "notice"

    if failure is None:
        # Only a successful determination may advance the state.
        # Unchanged preserves the last reported candidate identity;
        # a candidate replaces it with its own.
        write_state(args.state_file, {
            "schema_version": STATE_SCHEMA_VERSION,
            "candidate_identity": (
                identity if identity is not None
                else prior_identity),
            "candidate_version": (
                _candidate_label(result)
                if identity is not None
                else (prior_state or {}).get("candidate_version")),
            "last_status": result["status"],
            "accepted_version": result["accepted"]["version"],
        })

    summary = summarize(
        result, detector_exit, decision, identity, prior_identity,
        warning, failure if result is None else None)

    args.report_dir.mkdir(parents=True, exist_ok=True)
    report = result if result is not None else {
        "status": "unknown",
        "detector_exit_code": detector_exit,
        "error": failure,
    }
    (args.report_dir / "result.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n")
    (args.report_dir / "summary.md").write_text(summary)

    print(summary)
    if warning:
        print(_annotation("warning", "Upstream check state",
                          warning))
    if decision == "notice":
        label = _candidate_label(result)
        print(_annotation(
            "notice", "New upstream OCI CLI candidate",
            f"oci-cli {label} ({result['status']}) differs from "
            f"the accepted {result['accepted']['version']}; "
            f"{result['explanation']}"))
    elif decision == "failure":
        print(_annotation(
            "error", "Upstream OCI CLI check failed",
            f"detection failed (detector exit {detector_exit}): "
            f"{failure}; the last successfully reported candidate "
            f"was not advanced"))

    step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if step_summary:
        with open(step_summary, "a", encoding="utf-8") as handle:
            handle.write(summary)
    step_output = os.environ.get("GITHUB_OUTPUT")
    if step_output:
        with open(step_output, "a", encoding="utf-8") as handle:
            handle.write(
                f"status={result['status'] if result else 'unknown'}\n"
                f"detector-exit-code={detector_exit}\n"
                f"notice={'true' if decision == 'notice' else 'false'}\n"
                f"candidate-identity={identity or ''}\n")
    return 1 if failure is not None else 0


if __name__ == "__main__":
    sys.exit(main())
