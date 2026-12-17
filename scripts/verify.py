#!/usr/bin/env python3
"""Unified agent verification: one plan composing existing entry points.

`mise run verify` (or `bash scripts/verify.sh` without mise) runs every
required check exactly once at the granularity that matters:

- cheap static checks (reference pins, workspace boundaries, doc
  references, generated pairs, agent rules, agent-eval scenarios) run
  as individual stages so each outcome is reported; `scripts/ci.sh`
  re-runs them (~2 s total) as part of its own unchanged pipeline;
- dependency governance runs offline against the prepared cargo-deny
  binary and advisory database (network preparation is separate:
  `scripts/dependency-check.sh fetch`);
- golden-fixture integrity is required when a trusted `--base-ref` is
  supplied or the corpus differs from HEAD, and explicitly
  inapplicable when the corpus is unchanged (then independent
  recapture is inapplicable and the recorded replay stays
  Python-free);
- the full suite — formatting, linting, fast-profile build, required
  tests, the SoftHSM token exercise, the full parity replay and
  coverage — runs once, inside `scripts/ci.sh`, in a loopback-only
  network namespace with only approved settings passed in. There is
  no fallback to unrestricted execution when namespace creation
  fails: the stage reports missing-prerequisite and the run fails.

Optional research tools (Kani, TLA+), advisory comment checks and
live agent evaluations stay outside the required gates and are
reported as skipped/advisory, never as passes. A missing, skipped or
failed required check makes the final status nonzero.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

PASSED = "passed"
FAILED = "failed"
MISSING = "missing-prerequisite"
SKIPPED = "skipped"
INAPPLICABLE = "inapplicable"

# Only these settings cross into the isolated CI namespace.
APPROVED_ENV = (
    "PATH", "HOME", "TMPDIR", "CARGO_HOME", "RUSTUP_HOME",
    "CARGO_TARGET_DIR", "ROCI_TEST_SOFTHSM", "ROCI_COMPATIBILITY_DIR",
    "ROCI_TESTED_REVISION",
)

SOFTHSM_CANDIDATES = (
    "/usr/lib/softhsm/libsofthsm2.so",
    "/usr/lib/pkcs11/libsofthsm2.so",
    "/usr/local/lib/softhsm/libsofthsm2.so",
    "target/tools/softhsm/usr/lib/softhsm/libsofthsm2.so",
)

CORPUS_PATHS = ("tests/cases", "tests/generated.tsv",
                "tests/fuzz-regressions.json",
                "tests/rover-add-workload.json")


@dataclass
class Stage:
    name: str
    required: bool
    command: list = None          # argv, or None for special stages
    reproduce: str = ""
    inapplicable_reason: str = ""  # set => explicitly inapplicable
    detail: str = ""


@dataclass
class Result:
    stage: Stage
    outcome: str
    detail: str = ""
    evidence: dict = field(default_factory=dict)


def aggregate(results):
    """Final exit status: any required check that did not pass (or is
    not explicitly inapplicable) fails the run. Advisory outcomes
    never affect the status."""
    for result in results:
        if not result.stage.required:
            continue
        if result.outcome not in (PASSED, INAPPLICABLE):
            return 1
    return 0


def softhsm_path(root, env):
    override = env.get("ROCI_TEST_SOFTHSM", "")
    if override:
        return override if Path(override).is_file() else None
    for candidate in SOFTHSM_CANDIDATES:
        path = Path(candidate)
        if not path.is_absolute():
            path = root / candidate
        if path.is_file():
            return str(path)
    return None


def namespace_available(runner):
    try:
        completed = runner(
            ["unshare", "-Urn", "bash", "-ec", "ip link set lo up"],
            capture_output=True, text=True)
    except OSError:
        return False
    return completed.returncode == 0


def prerequisite_problems(root, env, which=shutil.which,
                          runner=subprocess.run):
    problems = []
    for tool in ("cargo", "rustc", "python3", "unshare", "ip", "strace"):
        if not which(tool):
            problems.append(f"{tool} not on PATH")
    if which("cargo"):
        for component in ("fmt", "clippy", "llvm-cov"):
            try:
                ok = runner(["cargo", component, "--version"],
                            capture_output=True, text=True).returncode == 0
            except OSError:
                ok = False
            if not ok:
                problems.append(f"cargo {component} unavailable")
    if not softhsm_path(root, env):
        problems.append(
            "SoftHSM library not found (install softhsm2, run "
            "scripts/fetch-softhsm.sh, or set ROCI_TEST_SOFTHSM)")
    if which("unshare") and which("ip") and not namespace_available(runner):
        problems.append(
            "loopback-only namespace creation denied (unshare -Urn); "
            "isolated checks will not fall back to unrestricted "
            "execution")
    return problems


def corpus_dirty(root, runner=subprocess.run):
    completed = runner(
        ["git", "-C", str(root), "diff", "--quiet", "HEAD", "--",
         *CORPUS_PATHS], capture_output=True, text=True)
    return completed.returncode != 0


def build_plan(root, base_ref=None, reference_python=None,
               corpus_changed=False):
    """The shared execution plan. Pure: no commands are run here."""
    python = sys.executable or "python3"
    stages = [
        Stage("prerequisites", True, None,
              "bash scripts/doctor.sh"),
        Stage("reference-pins", True,
              [python, "scripts/reference_versions.py", "check"],
              "python3 scripts/reference_versions.py check"),
        Stage("architecture-boundaries", True,
              [python, "scripts/check_workspace_boundaries.py"],
              "python3 scripts/check_workspace_boundaries.py"),
        Stage("documentation-references", True,
              [python, "scripts/check_doc_references.py"],
              "python3 scripts/check_doc_references.py"),
        Stage("generated-pairs", True,
              [python, "scripts/check_generated_pairs.py"],
              "python3 scripts/check_generated_pairs.py"),
        Stage("agent-rules", True,
              [python, "scripts/agent_rule_conflicts.py"],
              "python3 scripts/agent_rule_conflicts.py"),
        Stage("agent-evals-validate", True,
              [python, "scripts/agent_evals.py", "validate"],
              "python3 scripts/agent_evals.py validate"),
        Stage("dependency-governance", True,
              ["bash", "scripts/dependency-check.sh", "--offline", "ci"],
              "scripts/dependency-check.sh fetch  # online preparation\n"
              "    scripts/dependency-check.sh --offline ci"),
    ]
    if base_ref:
        command = [python, "scripts/golden_integrity.py",
                   "--base-ref", base_ref]
        reproduce = (f"python3 scripts/golden_integrity.py "
                     f"--base-ref {base_ref}")
        if reference_python:
            command += ["--reference-python", reference_python]
            reproduce += f" --reference-python {reference_python}"
        stages.append(Stage("golden-integrity", True, command, reproduce))
    elif corpus_changed:
        stages.append(Stage(
            "golden-integrity", True, None,
            "bash scripts/verify.sh --base-ref <trusted-ref>",
            detail="parity corpus differs from HEAD but no trusted "
                   "--base-ref was supplied; changed goldens cannot "
                   "be verified without one"))
    else:
        stages.append(Stage(
            "golden-integrity", True, None,
            "bash scripts/verify.sh --base-ref <trusted-ref>",
            inapplicable_reason="parity corpus unchanged from HEAD; "
                                "independent recapture inapplicable, "
                                "recorded replay stays Python-free"))
    stages.append(Stage(
        "local-ci", True, None,
        "unshare -Urn bash -ec 'ip link set lo up; scripts/ci.sh'",
        detail="fmt, clippy, fast-profile build, required tests, SoftHSM "
               "token exercise, full parity replay and coverage, "
               "once, via scripts/ci.sh in a loopback-only namespace"))
    if base_ref:
        stages.append(Stage(
            "comment-quality", False,
            [python, "scripts/comment_quality.py",
             "--base-ref", base_ref],
            f"python3 scripts/comment_quality.py --base-ref {base_ref}",
            detail="advisory only; never gates"))
    else:
        stages.append(Stage(
            "comment-quality", False, None,
            "python3 scripts/comment_quality.py --base-ref <trusted-ref>",
            inapplicable_reason="advisory check needs a trusted "
                                "--base-ref; outside required gates"))
    stages.append(Stage(
        "live-agent-evaluations", False, None,
        "python3 scripts/agent_evals.py list  # then score a live run",
        inapplicable_reason="live agent evaluations are optional and "
                            "outside required gates"))
    stages.append(Stage(
        "research-tools", False, None,
        "bash scripts/kani-multipart.sh; bash scripts/tla-sync.sh",
        inapplicable_reason="optional Kani/TLA+ research tools are "
                            "outside required gates"))
    return stages


def parse_ci_evidence(log_text, summary):
    """Reconcile the local-ci stage with its own artifacts/log."""
    evidence = {}
    match = re.search(r"(\d+) of (\d+) cases passed, (\d+) remaining",
                      log_text)
    if match:
        evidence["manifest_cases_passed"] = int(match.group(1))
        evidence["manifest_cases_total"] = int(match.group(2))
        evidence["manifest_cases_remaining"] = int(match.group(3))
    match = re.search(r"(\d+) verified leaves, (\d+) request-only, "
                      r"(\d+) error-only, (\d+) engine features, "
                      r"(\d+) untested", log_text)
    if match:
        evidence["verified_leaves"] = int(match.group(1))
        evidence["request_only"] = int(match.group(2))
        evidence["error_only"] = int(match.group(3))
        evidence["engine_features"] = int(match.group(4))
        evidence["untested"] = int(match.group(5))
    match = re.search(r"(\d+) pinned leaves, (\d+) without a manifest "
                      r"entry", log_text)
    if match:
        evidence["pinned_leaves"] = int(match.group(1))
        evidence["leaves_without_manifest_entry"] = int(match.group(2))
    evidence["token_exercise"] = (
        "ROCI_REQUIRED_EVIDENCE pkcs11-signed-loopback-verified"
        in log_text)
    total = re.search(r"^TOTAL\s+(.*)$", log_text, re.M)
    if total:
        evidence["coverage_total_row"] = "TOTAL " + total.group(1).strip()
    if isinstance(summary, dict):
        for key, value in summary.items():
            if isinstance(value, (int, float, str)):
                evidence[f"summary_{key}"] = value
        # The coverage replay's stdout is captured by libtest, so the
        # manifest counts reconcile from the compatibility summary
        # totals the same replay wrote, not from log lines.
        totals = summary.get("totals")
        if isinstance(totals, dict):
            for key, value in totals.items():
                if isinstance(value, (int, float)):
                    evidence[f"summary_totals_{key}"] = value
            if "cases" in totals:
                evidence.setdefault("manifest_cases_total",
                                    totals["cases"])
            if "cases_passed" in totals:
                evidence.setdefault("manifest_cases_passed",
                                    totals["cases_passed"])
            if "cases_failed" in totals:
                evidence.setdefault("manifest_cases_remaining",
                                    totals["cases_failed"])
    return evidence


def evidence_complete(evidence):
    return (
        evidence.get("manifest_cases_total", 0) > 0
        and evidence.get("manifest_cases_remaining") == 0
        and evidence.get("token_exercise") is True
        and "coverage_total_row" in evidence)


def approved_env(env, root):
    approved = {key: env[key] for key in APPROVED_ENV if env.get(key)}
    approved.setdefault("PATH", os.defpath)
    approved.setdefault("TMPDIR", str(root / "target" / "tmp"))
    softhsm = softhsm_path(root, env)
    if softhsm:
        approved["ROCI_TEST_SOFTHSM"] = softhsm
    return approved


def run_command_stage(stage, root, env, runner=subprocess.run):
    print(f"\n=== {stage.name} ===", flush=True)
    try:
        completed = runner(stage.command, cwd=root, env=env)
    except OSError as error:
        return Result(stage, MISSING, f"could not start: {error}")
    if completed.returncode == 0:
        return Result(stage, PASSED)
    if completed.returncode == 2:
        return Result(stage, MISSING,
                      "exit 2: incomplete verification / missing "
                      "prerequisite (see output above)")
    return Result(stage, FAILED, f"exit {completed.returncode}")


def run_local_ci(stage, root, env, runner=subprocess.run,
                 popen=subprocess.Popen):
    print(f"\n=== {stage.name} ===", flush=True)
    problems = []
    for tool in ("unshare", "ip", "strace", "cargo"):
        if not shutil.which(tool, path=env.get("PATH")):
            problems.append(f"{tool} not on PATH")
    if not softhsm_path(root, env):
        problems.append("SoftHSM library not found")
    if not problems and not namespace_available(runner):
        problems.append("namespace creation failed (unshare -Urn)")
    if problems:
        # Never fall back to running the suite unrestricted.
        return Result(stage, MISSING,
                      "; ".join(problems) + "; refusing to run "
                      "scripts/ci.sh outside a loopback-only namespace")
    approved = approved_env(env, root)
    Path(approved["TMPDIR"]).mkdir(parents=True, exist_ok=True)
    log_dir = root / "target" / "verify"
    log_dir.mkdir(parents=True, exist_ok=True)
    log_path = log_dir / "ci.log"
    print("approved settings passed into isolation: "
          + ", ".join(sorted(approved)), flush=True)
    print(f"ci log: {log_path}", flush=True)
    command = ["unshare", "-Urn", "bash", "-ec",
               "ip link set lo up; exec scripts/ci.sh"]
    chunks = []
    with open(log_path, "w", encoding="utf-8") as log:
        process = popen(command, cwd=root, env=approved,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT, text=True)
        for line in process.stdout:
            sys.stdout.write(line)
            log.write(line)
            chunks.append(line)
        status = process.wait()
    compat = Path(approved.get("ROCI_COMPATIBILITY_DIR")
                  or root / "target" / "compatibility")
    summary = None
    summary_path = compat / "summary.json"
    if summary_path.is_file():
        try:
            summary = json.loads(summary_path.read_text())
        except (OSError, ValueError):
            summary = None
    evidence = parse_ci_evidence("".join(chunks), summary)
    if status != 0:
        return Result(stage, FAILED, f"scripts/ci.sh exit {status}",
                      evidence)
    if not evidence_complete(evidence):
        return Result(stage, FAILED,
                      "ci.sh exited 0 but reconciliation evidence is "
                      "incomplete (manifest count, token exercise or "
                      "coverage totals missing); missing evidence is "
                      "not success", evidence)
    return Result(stage, PASSED,
                  "reconciled with ci.sh log and compatibility "
                  "summary", evidence)


def execute(plan, root, env, only=None):
    results = []
    for stage in plan:
        if only and stage.name not in only:
            results.append(Result(
                stage, SKIPPED,
                "not selected (--only); a skipped required check is "
                "not a pass" if stage.required else "not selected"))
            continue
        if stage.inapplicable_reason:
            results.append(Result(stage, INAPPLICABLE,
                                  stage.inapplicable_reason))
            continue
        if stage.name == "prerequisites":
            print(f"\n=== {stage.name} ===", flush=True)
            problems = prerequisite_problems(root, env)
            for problem in problems:
                print(f"  MISSING {problem}")
            if problems:
                results.append(Result(stage, MISSING,
                                      "; ".join(problems)))
            else:
                print("  all required capabilities present")
                results.append(Result(stage, PASSED))
            continue
        if stage.name == "golden-integrity" and stage.command is None:
            results.append(Result(stage, MISSING, stage.detail))
            continue
        if stage.name == "local-ci":
            results.append(run_local_ci(stage, root, env))
            continue
        results.append(run_command_stage(stage, root, env))
    return results


def report(results):
    print("\n=== verification summary ===")
    for result in results:
        kind = "required" if result.stage.required else "advisory"
        line = f"{result.outcome:21} [{kind}] {result.stage.name}"
        if result.detail:
            line += f" — {result.detail}"
        print(line)
        for key, value in sorted(result.evidence.items()):
            print(f"{'':21}   {key}: {value}")
        if result.outcome in (FAILED, MISSING) or (
                result.outcome == SKIPPED and result.stage.required):
            print(f"{'':21}   reproduce: {result.stage.reproduce}")
    status = aggregate(results)
    print(f"final status: {'passed' if status == 0 else 'FAILED'} "
          f"(exit {status})")
    return status


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Unified agent verification (see docs/verification.md)")
    parser.add_argument("--base-ref",
                        help="trusted base git ref for golden-integrity "
                             "and advisory comment-quality")
    parser.add_argument("--reference-python",
                        help="pinned reference interpreter for golden "
                             "recapture")
    parser.add_argument("--only", action="append", default=[],
                        metavar="STAGE",
                        help="run only this stage (repeatable); "
                             "unselected required stages are skipped "
                             "and the final status stays nonzero")
    parser.add_argument("--plan", action="store_true",
                        help="print the execution plan and exit; this "
                             "is not a verification run")
    parser.add_argument("--json", metavar="PATH",
                        help="also write the outcome summary as JSON")
    args = parser.parse_args(argv)

    plan = build_plan(ROOT, base_ref=args.base_ref,
                      reference_python=args.reference_python,
                      corpus_changed=(not args.base_ref
                                      and corpus_dirty(ROOT)))
    names = [stage.name for stage in plan]
    unknown = [name for name in args.only if name not in names]
    if unknown:
        parser.error(f"unknown stage(s): {', '.join(unknown)}; "
                     f"known: {', '.join(names)}")
    if args.plan:
        print("verification plan (not a verification run):")
        for stage in plan:
            kind = "required" if stage.required else "advisory"
            note = stage.inapplicable_reason or stage.detail
            print(f"  [{kind}] {stage.name}"
                  + (f" — {note}" if note else ""))
            print(f"      reproduce: {stage.reproduce}")
        return 0
    results = execute(plan, ROOT, dict(os.environ),
                      only=set(args.only) or None)
    status = report(results)
    if args.json:
        Path(args.json).write_text(json.dumps({
            "exit": status,
            "stages": [{
                "name": r.stage.name, "required": r.stage.required,
                "outcome": r.outcome, "detail": r.detail,
                "evidence": r.evidence,
                "reproduce": r.stage.reproduce,
            } for r in results],
        }, indent=2) + "\n")
    return status


if __name__ == "__main__":
    sys.exit(main())
