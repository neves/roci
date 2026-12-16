#!/usr/bin/env python3
"""Reviewable upgrade proposals: preview by default, publish isolated.

Connects the upgrade pipeline end to end for one explicitly selected
candidate pair against the accepted pins in ``reference-versions.json``
(resolved through ``scripts/reference_versions.py``):

1. discovery (``scripts/upstream_check.py``; recorded metadata with
   ``--metadata-file``, otherwise a live PyPI fetch),
2. candidate preparation (``scripts/reference_install.py``),
3. inventory comparison (``scripts/inventory_diff.py``),
4. option comparison (``scripts/option_diff.py``),
5. staged generation (``scripts/candidate_generation.py``),
6. differential analysis (``scripts/upgrade_report.py``).

Recorded stage artifacts can be chained instead of re-run with the
``--reuse-*`` options; every artifact is validated against the exact
accepted/candidate versions and the digest chain between stages
(staging records the diff digests it consumed, the report records the
staging manifest digest), so a stale or mismatched artifact blocks
readiness instead of silently joining the proposal.

The proposal identity is derived only from the accepted and candidate
versions (Python, OCI CLI and SDK), so retries reuse the same
proposal: the package directory, branch name and title are stable, a
repeated preview with identical inputs leaves the existing package
byte-identical, and the publish step looks up an existing proposal
pull request by head branch before creating anything. There is never
a second proposal for the same version pair.

``preview`` (the default) is nonpublishing: it executes candidate
code only through the stages above, with credential-bearing
environment variables scrubbed, and writes one package under
``target/upgrade-proposal/<identity>/`` containing ``proposal.json``
(schema version 1), ``proposal.md`` (reviewer summary / draft PR
body), ``staged.patch`` (the staged corpus change as a unified
patch, binary records included) and the stage artifacts. The staged
patch is a candidate change set for review, not an acceptance: the
pins, duplicated version declarations, manual routes and unresolved
gaps stay on the acceptance checklist, goldens are not accepted,
nothing is merged and no release is published.

Readiness is explicit. ``ready-for-review`` requires every stage to
have completed and the differential report to be complete; a failed
or incomplete comparison (stage failure, incomplete option analysis,
missing differential evidence) packages a ``blocked`` proposal with
the blockers listed, and the publish step refuses it. Semantic
differences and commands needing attention are review content, not
blockers, and are packaged as unresolved gaps.

``publish`` is the isolated authorized write step. It consumes only
a packaged proposal -- it runs no candidate code and no pipeline
stage -- and is a dry run unless ``--authorize-write`` is given
explicitly. Even then it only creates (or reuses) the identity
branch and a draft pull request; it never auto-merges, publishes a
release or accepts changed goldens. In CI the two steps are separate
jobs with separate permissions (see
``.github/workflows/upgrade-proposal.yml``): preview runs read-only
and uploads the package, publish downloads the package and is the
only job holding write credentials.

Exit codes: preview 0 ready-for-review, 1 packaged but blocked, 2 no
proposal could be produced; publish 0 dry-run plan for a ready
proposal (or published/reused when authorized), 1 refused because
the proposal is blocked, 2 invalid package or missing authorization.
``--inject-stage-failure STAGE`` exists only to verify that a failed
comparison blocks readiness; it is recorded in the package.
"""

import argparse
import hashlib
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from candidate_generation import (  # noqa: E402
    CandidateGenerationError,
    verify_staging,
)
from reference_install import (  # noqa: E402
    DEFAULT_VENV,
    ReferenceInstallError,
    candidate_venv_path,
    candidate_versions,
)
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    ReferenceVersions,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
SCHEMA_VERSION = 1
STAGES = ("discovery", "candidate-preparation", "inventory-diff",
          "option-diff", "candidate-generation",
          "differential-report")
# Environment variables that must never reach candidate execution in
# the preview: repository write credentials and cloud credentials.
_SCRUB_EXACT = {"GITHUB_TOKEN", "GH_TOKEN", "OCI_CLI_PROFILE"}
_SCRUB_MARKERS = ("TOKEN", "SECRET", "PASSWORD", "CREDENTIAL",
                  "PRIVATE_KEY")
_PATCH_PATH = re.compile(r"^diff --git a/(\S+) b/(\S+)$", re.M)


class ProposalError(RuntimeError):
    """No proposal can be produced (exit 2)."""


class PublishRefused(RuntimeError):
    """The proposal is blocked; publish must not proceed (exit 1)."""


def _sha256(data):
    if isinstance(data, str):
        data = data.encode()
    return hashlib.sha256(data).hexdigest()


def _file_sha256(path):
    return _sha256(Path(path).read_bytes())


def _versions_dict(versions):
    return {"python": versions.python, "oci_cli": versions.oci_cli,
            "sdk": versions.sdk}


def proposal_identity(accepted, candidate):
    """Stable proposal identity from the version pair only.

    Retries for the same accepted/candidate pair therefore reuse the
    same package directory, branch and title; a different pair is a
    different proposal.
    """
    slug = (f"oci-cli-{accepted.oci_cli}-sdk-{accepted.sdk}-to-"
            f"oci-cli-{candidate.oci_cli}-sdk-{candidate.sdk}")
    canonical = json.dumps(
        {"accepted": _versions_dict(accepted),
         "candidate": _versions_dict(candidate)},
        sort_keys=True, separators=(",", ":"))
    return {
        "slug": slug,
        "digest": _sha256(canonical),
        "branch": f"upgrade/{slug}",
        "title": (f"Upgrade proposal: OCI CLI {accepted.oci_cli} "
                  f"(SDK {accepted.sdk}) to {candidate.oci_cli} "
                  f"(SDK {candidate.sdk})"),
    }


def scrubbed_env(environ=None):
    """Environment for candidate execution: no write/cloud secrets."""
    source = os.environ if environ is None else environ
    return {key: value for key, value in source.items()
            if key not in _SCRUB_EXACT
            and not key.startswith("OCI_")
            and not any(marker in key.upper()
                        for marker in _SCRUB_MARKERS)}


def _default_runner(command, cwd, env):
    completed = subprocess.run(
        [str(part) for part in command], cwd=str(cwd), env=env,
        capture_output=True, text=True)
    return completed.returncode, completed.stdout, completed.stderr


def _display(command, root):
    """Command as a reproducible shell line relative to the root."""
    parts = []
    for part in command:
        text = str(part)
        try:
            relative = Path(text).resolve().relative_to(
                Path(root).resolve())
            text = str(relative)
        except (ValueError, OSError):
            pass
        parts.append(shlex.quote(text))
    return " ".join(parts)


def _load_json(path, label):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ProposalError(f"cannot read {label} {path}: {error}") \
            from error


def _check_side(record, label, side, versions):
    side_record = record.get(side) or {}
    if (side_record.get("oci_cli"), side_record.get("sdk")) != \
            (versions.oci_cli, versions.sdk):
        raise ProposalError(
            f"{label} {side} is oci-cli "
            f"{side_record.get('oci_cli')}/sdk "
            f"{side_record.get('sdk')}, not the proposal pair side "
            f"{versions.oci_cli}/{versions.sdk}; refusing to chain "
            f"a mismatched artifact")


def _refuse_tracked_output(path, root):
    resolved = Path(path).resolve()
    root = Path(root).resolve()
    if root in resolved.parents and \
            (root / "target") not in resolved.parents and \
            resolved != root / "target":
        raise ProposalError(
            f"proposal output {path} is inside the repository "
            f"outside target/; previews write only to ignored "
            f"space such as target/upgrade-proposal/")


def build_patch(root, staging_dir, manifest):
    """Unified patch of staged corpus files against the accepted tree.

    Only staged files that mirror a repository path are included
    (``data/...``, ``tests/generated.tsv``); staging-only metadata
    stays in the packaged manifest. Binary records are carried as
    git binary patches so the patch applies exactly.
    """
    chunks = []
    paths = []
    for entry in manifest.get("files") or []:
        relative = entry["path"]
        accepted_path = Path(root) / relative
        staged_path = Path(staging_dir) / relative
        if not accepted_path.is_file() or not staged_path.is_file():
            continue
        if _file_sha256(accepted_path) == entry.get("sha256"):
            continue
        completed = subprocess.run(
            ["git", "diff", "--no-index", "--binary", "--",
             relative, str(staged_path)],
            cwd=str(root), capture_output=True)
        if completed.returncode not in (0, 1):
            raise ProposalError(
                f"git diff failed for staged {relative}: "
                f"{completed.stderr.decode(errors='replace')}")
        text = completed.stdout.decode("utf-8", errors="surrogateescape")
        # Rewrite both sides to the repository path so the patch
        # applies at the repository root (git diff --no-index
        # otherwise embeds the staging path).
        text = re.sub(r"^diff --git a/\S+ b/\S+$",
                      f"diff --git a/{relative} b/{relative}",
                      text, count=1, flags=re.M)
        text = re.sub(r"^--- a/.*$", f"--- a/{relative}", text,
                      count=1, flags=re.M)
        text = re.sub(r"^\+\+\+ b/.*$", f"+++ b/{relative}",
                      text, count=1, flags=re.M)
        chunks.append(text)
        paths.append(relative)
    return "".join(chunks), paths


def _stage(name, status, command=None, exit_code=None, artifact=None,
           detail=None, root=ROOT):
    record = {"stage": name, "status": status}
    if command is not None:
        record["command"] = _display(command, root)
    if exit_code is not None:
        record["exit_code"] = exit_code
    if artifact is not None:
        record["artifact"] = artifact
    if detail:
        record["detail"] = detail
    return record


def build_proposal(*, root, accepted, candidate, output_dir,
                   runner=None, metadata_file=None,
                   candidate_venv=None, supported_venv=None,
                   roci_bin=None, seed=42, reuse=None,
                   prepare="auto", inject_failure=None,
                   differential_offline=False,
                   staging_verifier=verify_staging):
    """Run/reuse the pipeline and package one proposal.

    Returns ``(proposal, reused_existing)``. A failed or incomplete
    comparison still packages a blocked proposal; only an invalid
    request (discovery does not confirm the requested candidate,
    mismatched artifacts, unsafe output) raises ``ProposalError``
    and packages nothing.
    """
    root = Path(root)
    output_dir = Path(output_dir)
    if not output_dir.is_absolute():
        output_dir = root / output_dir
    _refuse_tracked_output(output_dir, root)
    if candidate == accepted:
        raise ProposalError(
            "candidate pair equals the accepted pins; there is no "
            "upgrade to propose")
    identity = proposal_identity(accepted, candidate)
    runner = runner or _default_runner
    env = scrubbed_env()
    reuse = dict(reuse or {})
    candidate_venv = Path(candidate_venv) if candidate_venv else \
        candidate_venv_path(candidate, root=root)
    supported_venv = Path(supported_venv) if supported_venv else \
        root / "target" / "reference"
    roci_bin = Path(roci_bin) if roci_bin else \
        root / "target" / "release" / "roci"
    work = output_dir.parent / (identity["slug"] + ".work")
    work.mkdir(parents=True, exist_ok=True)

    stages = []
    blockers = []
    artifacts = {}       # package-relative name -> source path
    records = {}         # stage -> parsed artifact record
    staging_dir = None
    patch_text, patch_paths = "", []

    def blocked_from(index, reason):
        blockers.append(reason)
        for name in STAGES[index + 1:]:
            stages.append(_stage(name, "skipped",
                                 detail="blocked by an earlier stage",
                                 root=root))

    def injected(index):
        if inject_failure != STAGES[index]:
            return False
        stages.append(_stage(
            STAGES[index], "failed",
            detail="injected stage failure (verification hook)",
            root=root))
        blocked_from(index,
                     f"{STAGES[index]} failed (injected); a failed "
                     f"comparison blocks readiness")
        return True

    # -- 1. discovery -------------------------------------------------
    if injected(0):
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    command = [sys.executable, root / "scripts/upstream_check.py",
               "--json"]
    if metadata_file is not None:
        command += ["--metadata-file", metadata_file]
    exit_code, stdout, stderr = runner(command, root, env)
    try:
        discovery = json.loads(stdout)
    except ValueError:
        discovery = None
    if discovery is None:
        stages.append(_stage("discovery", "failed", command,
                             exit_code,
                             detail=stderr.strip()[:500], root=root))
        blocked_from(0, "discovery produced no usable result; a "
                        "failed comparison blocks readiness")
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    discovery_path = work / "discovery.json"
    discovery_path.write_text(
        json.dumps(discovery, indent=2, sort_keys=True) + "\n")
    artifacts["artifacts/discovery.json"] = discovery_path
    records["discovery"] = discovery
    if discovery.get("status") == "unknown":
        stages.append(_stage("discovery", "failed", command,
                             exit_code,
                             artifact="artifacts/discovery.json",
                             detail=discovery.get("explanation"),
                             root=root))
        blocked_from(0, "discovery failed (unknown); a failed "
                        "comparison blocks readiness")
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    if discovery.get("status") != "newer":
        raise ProposalError(
            f"discovery status is {discovery.get('status')!r}, not "
            f"'newer'; no supported candidate exists to propose "
            f"({discovery.get('explanation')})")
    discovered = (discovery.get("candidate") or {}).get("version")
    if discovered != candidate.oci_cli:
        raise ProposalError(
            f"discovery found candidate oci-cli {discovered}, not "
            f"the requested {candidate.oci_cli}; refusing to "
            f"propose a different version than the one discovered")
    if (discovery.get("accepted") or {}).get("version") != \
            accepted.oci_cli:
        raise ProposalError(
            "discovery accepted version does not match the pins; "
            "refusing to propose")
    stages.append(_stage("discovery", "passed", command, exit_code,
                         artifact="artifacts/discovery.json",
                         root=root))

    # -- 2. candidate preparation ------------------------------------
    if injected(1):
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    prep_base = [sys.executable,
                 root / "scripts/reference_install.py",
                 "--candidate-oci-cli", candidate.oci_cli,
                 "--candidate-sdk", candidate.sdk,
                 "--venv", candidate_venv]
    prep_commands = []
    prep_exit = None
    if prepare in ("auto", "check"):
        prep_commands.append(prep_base + ["--check"])
        prep_exit, _out, prep_err = runner(prep_commands[-1], root,
                                           env)
    if prepare == "install" or (prepare == "auto"
                                and prep_exit != 0):
        prep_commands.append(prep_base)
        prep_exit, _out, prep_err = runner(prep_commands[-1], root,
                                           env)
        if prep_exit == 0:
            prep_commands.append(prep_base + ["--check"])
            prep_exit, _out, prep_err = runner(prep_commands[-1],
                                               root, env)
    if prep_exit != 0:
        stages.append(_stage(
            "candidate-preparation", "failed", prep_commands[-1],
            prep_exit, detail=(prep_err or "").strip()[-500:],
            root=root))
        blocked_from(1, "candidate preparation failed; a failed "
                        "comparison blocks readiness")
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    stages.append(_stage(
        "candidate-preparation", "passed", prep_commands[-1],
        prep_exit,
        detail="; ".join(_display(c, root) for c in prep_commands),
        root=root))

    # -- 3/4. inventory and option comparisons -----------------------
    diff_paths = {}
    for index, name, script, kind in (
            (2, "inventory-diff", "inventory_diff.py",
             "inventory-diff"),
            (3, "option-diff", "option_diff.py", "option-diff")):
        if injected(index):
            return _package(root, output_dir, identity, accepted,
                            candidate, stages, blockers, artifacts,
                            records, patch_text, patch_paths, seed,
                            metadata_file, reuse)
        reused = reuse.get(name)
        produced = work / f"{name}.json"
        if reused is not None:
            diff_path = Path(reused)
            if not diff_path.is_absolute():
                diff_path = root / diff_path
            command = None
            status = "reused"
            exit_code = None
        elif produced.is_file():
            diff_path = produced
            command = None
            status = "reused"
            exit_code = None
        else:
            diff_path = produced
            command = [sys.executable, root / "scripts" / script,
                       "--candidate-oci-cli", candidate.oci_cli,
                       "--candidate-sdk", candidate.sdk,
                       "--candidate-venv", candidate_venv,
                       "--accepted-venv", supported_venv,
                       "--work-dir", work / name,
                       "--output", produced]
            exit_code, _out, stderr = runner(command, root, env)
            status = "passed"
            if exit_code != 0 or not produced.is_file():
                stages.append(_stage(
                    name, "failed", command, exit_code,
                    detail=(stderr or "").strip()[-500:], root=root))
                blocked_from(
                    index, f"{name} comparison failed (exit "
                           f"{exit_code}); a failed comparison "
                           f"blocks readiness")
                return _package(root, output_dir, identity,
                                accepted, candidate, stages,
                                blockers, artifacts, records,
                                patch_text, patch_paths, seed,
                                metadata_file, reuse)
        try:
            record = _load_json(diff_path, name)
            if record.get("kind") != kind:
                raise ProposalError(
                    f"{name} artifact kind is "
                    f"{record.get('kind')!r}, not {kind!r}")
            _check_side(record, name, "accepted", accepted)
            _check_side(record, name, "candidate", candidate)
        except ProposalError as error:
            stages.append(_stage(name, "failed", command, exit_code,
                                 detail=str(error), root=root))
            blocked_from(index, f"{name} artifact cannot be "
                                f"chained: {error}")
            return _package(root, output_dir, identity, accepted,
                            candidate, stages, blockers, artifacts,
                            records, patch_text, patch_paths, seed,
                            metadata_file, reuse)
        if name == "option-diff" and record.get("complete") is not True:
            stages.append(_stage(
                name, "incomplete", command, exit_code,
                artifact=f"artifacts/{name}.json",
                detail="option analysis is incomplete", root=root))
            artifacts[f"artifacts/{name}.json"] = diff_path
            records[name] = record
            diff_paths[name] = diff_path
            blocked_from(index, "option comparison is incomplete; "
                                "a failed comparison blocks "
                                "readiness")
            return _package(root, output_dir, identity, accepted,
                            candidate, stages, blockers, artifacts,
                            records, patch_text, patch_paths, seed,
                            metadata_file, reuse)
        artifacts[f"artifacts/{name}.json"] = diff_path
        records[name] = record
        diff_paths[name] = diff_path
        stages.append(_stage(name, status, command, exit_code,
                             artifact=f"artifacts/{name}.json",
                             root=root))

    # -- 5. staged generation ----------------------------------------
    if injected(4):
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    reused_staging = reuse.get("candidate-generation")
    if reused_staging is not None:
        staging_dir = Path(reused_staging)
        if not staging_dir.is_absolute():
            staging_dir = root / staging_dir
        command, status, exit_code = None, "reused", None
    elif (work / "staging" / "manifest.json").is_file():
        staging_dir = work / "staging"
        command, status, exit_code = None, "reused", None
    else:
        staging_dir = work / "staging"
        command = [sys.executable,
                   root / "scripts/candidate_generation.py",
                   "--candidate-oci-cli", candidate.oci_cli,
                   "--candidate-sdk", candidate.sdk,
                   "--candidate-venv", candidate_venv,
                   "--inventory-diff", diff_paths["inventory-diff"],
                   "--option-diff", diff_paths["option-diff"],
                   "--staging-dir", staging_dir]
        exit_code, _out, stderr = runner(command, root, env)
        status = "passed"
        if exit_code != 0:
            stages.append(_stage(
                "candidate-generation", "failed", command,
                exit_code, detail=(stderr or "").strip()[-500:],
                root=root))
            blocked_from(4, "staged generation failed; a failed "
                            "comparison blocks readiness")
            return _package(root, output_dir, identity, accepted,
                            candidate, stages, blockers, artifacts,
                            records, patch_text, patch_paths, seed,
                            metadata_file, reuse)
    try:
        manifest = staging_verifier(staging_dir)
        _check_side(manifest, "staging manifest", "accepted",
                    accepted)
        _check_side(manifest, "staging manifest", "candidate",
                    candidate)
        inputs = manifest.get("inputs") or {}
        for name in ("inventory-diff", "option-diff"):
            key = name.replace("-", "_")
            recorded = (inputs.get(key) or {}).get("sha256")
            actual = _file_sha256(diff_paths[name])
            if recorded != actual:
                raise ProposalError(
                    f"staging consumed {name} sha256 {recorded}, "
                    f"but the chained {name} artifact is {actual}; "
                    f"the comparisons and staging do not belong "
                    f"to the same run")
    except (ProposalError, CandidateGenerationError) as error:
        stages.append(_stage("candidate-generation", "failed",
                             command, exit_code, detail=str(error),
                             root=root))
        blocked_from(4, f"staged generation cannot be chained: "
                        f"{error}")
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse)
    records["candidate-generation"] = manifest
    artifacts["artifacts/staging-manifest.json"] = \
        staging_dir / "manifest.json"
    patch_text, patch_paths = build_patch(root, staging_dir,
                                          manifest)
    stages.append(_stage(
        "candidate-generation", status, command, exit_code,
        artifact="artifacts/staging-manifest.json", root=root))

    # -- 6. differential analysis ------------------------------------
    if injected(5):
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse, staging_dir=staging_dir,
                        candidate_venv=candidate_venv,
                        supported_venv=supported_venv,
                        roci_bin=roci_bin)
    reused_report = reuse.get("differential-report")
    produced_report = work / "upgrade-report.json"
    if reused_report is not None:
        report_path = Path(reused_report)
        if not report_path.is_absolute():
            report_path = root / report_path
        command, status, exit_code = None, "reused", None
    elif produced_report.is_file():
        report_path = produced_report
        command, status, exit_code = None, "reused", None
    else:
        report_path = produced_report
        command = [sys.executable,
                   root / "scripts/upgrade_report.py",
                   "--candidate-oci-cli", candidate.oci_cli,
                   "--candidate-sdk", candidate.sdk,
                   "--supported-venv", supported_venv,
                   "--candidate-venv", candidate_venv,
                   "--staging-dir", staging_dir,
                   "--roci-bin", roci_bin,
                   "--seed", str(seed),
                   "--output", produced_report]
        if differential_offline:
            inner = " ".join(shlex.quote(str(part))
                             for part in command)
            command = ["unshare", "-Urn", "bash", "-ec",
                       "ip link set lo up; scripts/offline.sh env "
                       f"PATH=\"$PATH\" {inner}"]
        exit_code, _out, stderr = runner(command, root, env)
        status = "passed"
        if exit_code not in (0, 1) or not produced_report.is_file():
            stages.append(_stage(
                "differential-report", "failed", command, exit_code,
                detail=(stderr or "").strip()[-500:], root=root))
            blocked_from(5, "differential comparison failed (exit "
                            f"{exit_code}); a failed comparison "
                            "blocks readiness")
            return _package(root, output_dir, identity, accepted,
                            candidate, stages, blockers, artifacts,
                            records, patch_text, patch_paths, seed,
                            metadata_file, reuse,
                            staging_dir=staging_dir,
                            candidate_venv=candidate_venv,
                            supported_venv=supported_venv,
                            roci_bin=roci_bin)
    try:
        report = _load_json(report_path, "differential report")
        if report.get("kind") != "differential-upgrade-report":
            raise ProposalError(
                "differential report kind is "
                f"{report.get('kind')!r}")
        _check_side(report, "differential report", "supported",
                    accepted)
        _check_side(report, "differential report", "candidate",
                    candidate)
        recorded = (report.get("inputs") or {}).get(
            "staging_manifest_sha256")
        actual = _file_sha256(staging_dir / "manifest.json")
        if recorded != actual:
            raise ProposalError(
                f"differential report consumed staging manifest "
                f"sha256 {recorded}, but the chained staging "
                f"manifest is {actual}")
    except ProposalError as error:
        stages.append(_stage("differential-report", "failed",
                             command, exit_code, detail=str(error),
                             root=root))
        blocked_from(5, f"differential report cannot be chained: "
                        f"{error}")
        return _package(root, output_dir, identity, accepted,
                        candidate, stages, blockers, artifacts,
                        records, patch_text, patch_paths, seed,
                        metadata_file, reuse,
                        staging_dir=staging_dir,
                        candidate_venv=candidate_venv,
                        supported_venv=supported_venv,
                        roci_bin=roci_bin)
    records["differential-report"] = report
    artifacts["artifacts/upgrade-report.json"] = report_path
    markdown = report_path.with_suffix(".md")
    if markdown.is_file():
        artifacts["artifacts/upgrade-report.md"] = markdown
    if report.get("complete") is not True:
        missing = report.get("missing_evidence") or []
        stages.append(_stage(
            "differential-report", "incomplete", command, exit_code,
            artifact="artifacts/upgrade-report.json",
            detail=f"{len(missing)} missing-evidence record(s)",
            root=root))
        blockers.append(
            f"differential report is incomplete: {len(missing)} "
            f"missing-evidence record(s); a failed comparison "
            f"blocks readiness")
    else:
        stages.append(_stage(
            "differential-report", status, command, exit_code,
            artifact="artifacts/upgrade-report.json", root=root))
    return _package(root, output_dir, identity, accepted, candidate,
                    stages, blockers, artifacts, records,
                    patch_text, patch_paths, seed, metadata_file,
                    reuse, staging_dir=staging_dir,
                    candidate_venv=candidate_venv,
                    supported_venv=supported_venv,
                    roci_bin=roci_bin)


def _summary(records):
    summary = {}
    if "inventory-diff" in records:
        summary["inventory"] = records["inventory-diff"].get(
            "totals")
    if "option-diff" in records:
        summary["options"] = records["option-diff"].get("totals")
    if "candidate-generation" in records:
        summary["staging"] = records["candidate-generation"].get(
            "totals")
    if "differential-report" in records:
        summary["differential"] = records[
            "differential-report"].get("totals")
    return summary


def _unresolved_gaps(records):
    gaps = {"unsupported_commands": [], "manual_routes": [],
            "unsupported_generation_paths": [],
            "missing_evidence": [], "semantic_differences": [],
            "commands_needing_attention": [],
            "new_commands": [], "removed_commands": []}
    manifest = records.get("candidate-generation") or {}
    gaps["unsupported_commands"] = manifest.get("unsupported") or []
    gaps["manual_routes"] = manifest.get("manual_routes") or []
    gaps["unsupported_generation_paths"] = manifest.get(
        "unsupported_generation_paths") or []
    report = records.get("differential-report") or {}
    gaps["missing_evidence"] = report.get("missing_evidence") or []
    gaps["semantic_differences"] = report.get("semantic_diff") or []
    gaps["commands_needing_attention"] = report.get("attention") \
        or []
    gaps["new_commands"] = report.get("new_commands") or []
    gaps["removed_commands"] = report.get("removed_commands") or []
    return gaps


def _package(root, output_dir, identity, accepted, candidate,
             stages, blockers, artifacts, records, patch_text,
             patch_paths, seed, metadata_file, reuse,
             staging_dir=None, candidate_venv=None,
             supported_venv=None, roci_bin=None):
    readiness = "blocked" if blockers else "ready-for-review"
    gaps = _unresolved_gaps(records)
    report = records.get("differential-report") or {}
    report_seed = report.get("seed", seed)
    reproduce_mismatch = None
    semantic = gaps["semantic_differences"]
    if semantic and staging_dir is not None:
        first = semantic[0]
        reproduce_mismatch = {
            "command": first.get("command"),
            "case_id": first.get("case_id"),
            "classes": first.get("classes"),
            "instructions": (
                "unshare -Urn bash -ec 'ip link set lo up; "
                "scripts/offline.sh env PATH=\"$PATH\" python3 "
                "scripts/upgrade_report.py "
                f"--candidate-oci-cli {candidate.oci_cli} "
                f"--candidate-sdk {candidate.sdk} "
                f"--staging-dir {_display([staging_dir], root)} "
                f"--roci-bin {_display([roci_bin], root)} "
                f"--seed {report_seed} "
                f"--command {shlex.quote(first.get('command') or '')} "
                "--output target/upgrade-proposal-reproduce/"
                "report.json'"),
            "expected": (
                "exit 0 or 1 with a report whose semantic_diff "
                f"contains case {first.get('case_id')} classified "
                f"{', '.join(first.get('classes') or [])} "
                "(supported_vs_candidate)"),
        }
    preview_command = (
        "python3 scripts/upgrade_proposal.py preview "
        f"--candidate-oci-cli {candidate.oci_cli} "
        f"--candidate-sdk {candidate.sdk} --seed {seed}")
    if metadata_file is not None:
        preview_command += (
            f" --metadata-file {_display([metadata_file], root)}")
    for name, flag in (("inventory-diff", "--reuse-inventory-diff"),
                       ("option-diff", "--reuse-option-diff"),
                       ("candidate-generation",
                        "--reuse-staging-dir"),
                       ("differential-report",
                        "--reuse-upgrade-report")):
        if reuse.get(name) is not None:
            preview_command += (
                f" {flag} {_display([reuse[name]], root)}")
    proposal = {
        "schema_version": SCHEMA_VERSION,
        "kind": "upgrade-proposal",
        "identity": identity,
        "accepted": _versions_dict(accepted),
        "candidate": _versions_dict(candidate),
        "readiness": readiness,
        "blockers": blockers,
        "acceptance": {
            "decision": "pending",
            "auto_merge": False,
            "publish_release": False,
            "accept_goldens": False,
            "mergeable": False,
            "checklist": [
                "review the staged patch, summary and unresolved "
                "gaps; accepting changed goldens is an explicit "
                "reviewer decision, never automatic",
                "update reference-versions.json and every "
                "duplicated version declaration, then run "
                "python3 scripts/reference_versions.py check",
                "resolve or explicitly accept manual routes, "
                "unsupported commands and missing evidence",
                "address commands needing attention (Roci vs "
                "candidate) or record them as known differences",
                "run the full CI gates, including parity and the "
                "zero-missed coverage gate, on the proposal "
                "branch before any merge",
            ],
        },
        "stages": stages,
        "summary": _summary(records),
        "unresolved_gaps": gaps,
        "staged_patch": {
            "path": "staged.patch",
            "sha256": _sha256(patch_text),
            "bytes": len(patch_text.encode(
                "utf-8", errors="surrogateescape")),
            "files": patch_paths,
        },
        "artifacts": {
            name: {"sha256": _file_sha256(path),
                   "bytes": Path(path).stat().st_size}
            for name, path in sorted(artifacts.items())},
        "reproduction": {
            "preview": preview_command,
            "stages": [stage["command"] for stage in stages
                       if stage.get("command")],
            "reproduce_mismatch": reproduce_mismatch,
            "discard": [
                f"rm -rf {_display([output_dir], root)}",
                "if a draft proposal pull request was published: "
                "close it and delete the "
                f"{identity['branch']} branch; the accepted pins, "
                "default branch and releases are untouched either "
                "way",
            ],
        },
        "publish": {
            "mode": "dry-run-by-default",
            "branch": identity["branch"],
            "base": "main",
            "draft": True,
            "isolated_from_candidate_execution": True,
        },
    }
    # Idempotent retry: an existing package for this identity with
    # the same evidence (artifacts, patch, summary, gaps and
    # readiness) is reused byte-for-byte instead of rewritten, so
    # a repeated preview never duplicates or churns the proposal.
    existing_path = Path(output_dir) / "proposal.json"
    if existing_path.is_file():
        try:
            existing = json.loads(existing_path.read_text(
                encoding="utf-8"))
        except ValueError:
            existing = None
        if existing is not None and all(
                existing.get(key) == proposal.get(key)
                for key in ("identity", "accepted", "candidate",
                            "readiness", "blockers", "summary",
                            "unresolved_gaps", "staged_patch",
                            "artifacts")):
            return existing, True
    files = {
        "proposal.json": json.dumps(proposal, indent=2,
                                    sort_keys=True) + "\n",
        "proposal.md": render_markdown(proposal),
        "staged.patch": patch_text,
    }
    for name, path in artifacts.items():
        files[name] = Path(path).read_bytes()
    reused_existing = _write_package(output_dir, files)
    return proposal, reused_existing


def _write_package(output_dir, files):
    """Write the package atomically; identical retry reuses it."""
    output_dir = Path(output_dir)
    encoded = {name: content if isinstance(content, bytes)
               else content.encode("utf-8", errors="surrogateescape")
               for name, content in files.items()}
    if output_dir.is_dir():
        existing = {str(path.relative_to(output_dir)):
                    path.read_bytes()
                    for path in sorted(output_dir.rglob("*"))
                    if path.is_file()}
        if existing == encoded:
            return True
    output_dir.parent.mkdir(parents=True, exist_ok=True)
    temporary = Path(tempfile.mkdtemp(
        prefix=output_dir.name + ".tmp-",
        dir=str(output_dir.parent)))
    try:
        for name, content in encoded.items():
            destination = temporary / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(content)
        if output_dir.exists():
            backup = Path(tempfile.mkdtemp(
                prefix=output_dir.name + ".old-",
                dir=str(output_dir.parent)))
            backup.rmdir()
            output_dir.rename(backup)
            try:
                temporary.rename(output_dir)
            except OSError:
                backup.rename(output_dir)
                raise
            shutil.rmtree(backup)
        else:
            temporary.rename(output_dir)
    finally:
        if temporary.exists():
            shutil.rmtree(temporary)
    return False


def render_markdown(proposal):
    identity = proposal["identity"]
    accepted = proposal["accepted"]
    candidate = proposal["candidate"]
    gaps = proposal["unresolved_gaps"]
    lines = [
        f"# {identity['title']}",
        "",
        f"- Proposal identity: `{identity['slug']}` "
        f"(digest `{identity['digest']}`)",
        f"- Accepted: Python {accepted['python']}, OCI CLI "
        f"{accepted['oci_cli']}, SDK {accepted['sdk']}",
        f"- Candidate: Python {candidate['python']}, OCI CLI "
        f"{candidate['oci_cli']}, SDK {candidate['sdk']}",
        f"- Readiness: **{proposal['readiness']}**",
        "- Acceptance decision: pending. This proposal does not "
        "auto-merge, publish a release or accept changed goldens; "
        "the staged patch is a candidate change set for review and "
        "is not mergeable until the acceptance checklist is done.",
        "",
        "## Blockers",
        "",
    ]
    if proposal["blockers"]:
        lines += [f"- {blocker}" for blocker in proposal["blockers"]]
    else:
        lines.append("- None. Every comparison completed and the "
                     "differential report is complete.")
    lines += ["", "## Pipeline stages", "",
              "| Stage | Status |", "| --- | --- |"]
    lines += [f"| {stage['stage']} | {stage['status']} |"
              for stage in proposal["stages"]]
    lines += ["", "## Result summary", ""]
    for name, totals in proposal["summary"].items():
        lines.append(f"- {name}: `{json.dumps(totals, sort_keys=True)}`")
    if not proposal["summary"]:
        lines.append("- No comparison completed.")
    patch = proposal["staged_patch"]
    lines += ["", "## Staged patch", "",
              f"`staged.patch` ({patch['bytes']} bytes, sha256 "
              f"`{patch['sha256']}`) touches "
              f"{len(patch['files'])} file(s):"]
    lines += [f"- `{path}`" for path in patch["files"]]
    lines += ["", "## Unresolved gaps", "",
              f"- Unsupported commands: "
              f"{len(gaps['unsupported_commands'])}",
              f"- Manual routes: {len(gaps['manual_routes'])}",
              f"- Unsupported generation paths: "
              f"{len(gaps['unsupported_generation_paths'])}",
              f"- Missing evidence: {len(gaps['missing_evidence'])}",
              f"- Semantic differences: "
              f"{len(gaps['semantic_differences'])}",
              f"- Commands needing attention: "
              f"{len(gaps['commands_needing_attention'])}",
              f"- New commands: {len(gaps['new_commands'])}; "
              f"removed commands: {len(gaps['removed_commands'])}",
              ""]
    for entry in gaps["unsupported_commands"]:
        lines.append(f"- unsupported: `{entry.get('command')}` -- "
                     f"{entry.get('reason')}")
    for command in gaps["manual_routes"]:
        lines.append(f"- manual route: `{command}`")
    for entry in gaps["missing_evidence"]:
        lines.append(f"- missing evidence: "
                     f"`{entry.get('command')}` "
                     f"({entry.get('case_id')}): "
                     f"{entry.get('reason')}")
    for entry in gaps["semantic_differences"]:
        lines.append(f"- semantic difference: "
                     f"`{entry.get('command')}` "
                     f"({entry.get('case_id')}, "
                     f"{', '.join(entry.get('classes') or [])})")
    lines += ["", "## Acceptance checklist", ""]
    lines += [f"- [ ] {item}"
              for item in proposal["acceptance"]["checklist"]]
    reproduction = proposal["reproduction"]
    lines += ["", "## Reproduction", "",
              "Regenerate this proposal (nonpublishing preview; a "
              "repeated run reuses the same proposal identity):",
              "", "```sh", reproduction["preview"], "```", ""]
    mismatch = reproduction.get("reproduce_mismatch")
    if mismatch:
        lines += [f"Reproduce one reported mismatch "
                  f"(`{mismatch['command']}`, "
                  f"{mismatch['case_id']}):", "", "```sh",
                  mismatch["instructions"], "```", "",
                  f"Expected: {mismatch['expected']}.", ""]
    lines += ["## Discard", "",
              "Discard the candidate without touching the accepted "
              "pins, default branch or releases:", "", "```sh"]
    lines += reproduction["discard"][:1]
    lines += ["```", "", reproduction["discard"][1] + ".", ""]
    return "\n".join(lines)


def render_text(proposal, output_dir, reused_existing):
    identity = proposal["identity"]
    lines = [
        f"upgrade proposal {identity['slug']}: "
        f"{proposal['readiness']}"
        + (" (existing package reused; no duplicate)"
           if reused_existing else ""),
        f"accepted oci-cli {proposal['accepted']['oci_cli']}/sdk "
        f"{proposal['accepted']['sdk']} -> candidate oci-cli "
        f"{proposal['candidate']['oci_cli']}/sdk "
        f"{proposal['candidate']['sdk']} "
        f"(Python {proposal['candidate']['python']})",
        "stages: " + ", ".join(
            f"{stage['stage']}={stage['status']}"
            for stage in proposal["stages"]),
    ]
    lines += [f"blocker: {blocker}"
              for blocker in proposal["blockers"]]
    lines.append(f"package: {output_dir} (proposal.json, "
                 f"proposal.md, staged.patch, artifacts/); "
                 f"nonpublishing preview, nothing pushed")
    return "\n".join(lines) + "\n"


# ------------------------------------------------------------------
# Isolated publish step: consumes only the packaged proposal.
# ------------------------------------------------------------------

def load_package(proposal_dir):
    proposal_dir = Path(proposal_dir)
    proposal = _load_json(proposal_dir / "proposal.json",
                          "proposal")
    if proposal.get("schema_version") != SCHEMA_VERSION or \
            proposal.get("kind") != "upgrade-proposal":
        raise ProposalError(
            f"{proposal_dir}/proposal.json is not an "
            f"upgrade-proposal package")
    accepted = ReferenceVersions(**proposal["accepted"])
    candidate = ReferenceVersions(**proposal["candidate"])
    if proposal.get("identity") != proposal_identity(accepted,
                                                      candidate):
        raise ProposalError(
            "proposal identity does not match its exact versions; "
            "refusing to publish a tampered package")
    patch_path = proposal_dir / "staged.patch"
    if not patch_path.is_file():
        raise ProposalError("proposal package has no staged.patch")
    patch = patch_path.read_bytes()
    recorded = proposal.get("staged_patch") or {}
    if _sha256(patch) != recorded.get("sha256"):
        raise ProposalError(
            "staged.patch digest does not match proposal.json; "
            "refusing to publish a tampered package")
    paths = [first for first, second in _PATCH_PATH.findall(
        patch.decode("utf-8", errors="replace")) if first == second]
    if sorted(paths) != sorted(recorded.get("files") or []):
        raise ProposalError(
            "staged.patch file list does not match proposal.json")
    for path in paths:
        if not (path.startswith("data/")
                or path == "tests/generated.tsv"):
            raise ProposalError(
                f"staged.patch touches {path}, outside the staged "
                f"corpus allowlist; refusing to publish")
    if not (proposal_dir / "proposal.md").is_file():
        raise ProposalError("proposal package has no proposal.md")
    return proposal


def publish_plan(proposal, proposal_dir, base="main"):
    identity = proposal["identity"]
    branch = identity["branch"]
    return [
        ["git", "status", "--porcelain"],
        ["gh", "pr", "list", "--head", branch, "--state", "open",
         "--json", "number,url"],
        ["git", "switch", "-c", branch, base],
        ["git", "apply", str(Path(proposal_dir) / "staged.patch")],
        ["git", "add", "--"] + list(
            proposal["staged_patch"]["files"]),
        ["git", "commit", "-m", identity["title"]],
        ["git", "push", "-u", "origin", branch],
        ["gh", "pr", "create", "--draft", "--base", base,
         "--head", branch, "--title", identity["title"],
         "--body-file", str(Path(proposal_dir) / "proposal.md")],
    ]


def publish(proposal_dir, *, base="main", dry_run=True,
            authorize_write=False, runner=None, root=ROOT):
    """Publish one packaged proposal, or plan it (dry run).

    Dry run is the default and executes nothing. The authorized
    form reuses an existing open proposal pull request for the
    identity branch instead of duplicating it, creates a draft pull
    request otherwise, and never merges or releases. It runs no
    candidate code and no pipeline stage.
    """
    proposal = load_package(proposal_dir)
    plan = publish_plan(proposal, proposal_dir, base=base)
    if proposal.get("readiness") != "ready-for-review":
        raise PublishRefused(
            "proposal is blocked ("
            + "; ".join(proposal.get("blockers") or ["not ready"])
            + "); the publish step refuses it")
    if dry_run or not authorize_write:
        if not dry_run and not authorize_write:
            raise ProposalError(
                "publish is disabled by default: pass --dry-run "
                "to preview the write step or --authorize-write "
                "to execute it")
        return {"executed": False, "dry_run": True,
                "proposal": proposal["identity"]["slug"],
                "branch": proposal["identity"]["branch"],
                "plan": [_display(command, root)
                         for command in plan]}
    runner = runner or _default_runner
    env = dict(os.environ)

    def run(command):
        exit_code, stdout, stderr = runner(command, root, env)
        if exit_code != 0:
            raise ProposalError(
                f"publish step failed: {_display(command, root)} "
                f"(exit {exit_code}): {stderr.strip()[-500:]}")
        return stdout

    if run(plan[0]).strip():
        raise ProposalError(
            "working tree is not clean; refusing to publish")
    existing = json.loads(run(plan[1]) or "[]")
    if existing:
        return {"executed": True, "dry_run": False,
                "proposal": proposal["identity"]["slug"],
                "branch": proposal["identity"]["branch"],
                "reused_pull_request": existing[0],
                "plan": [_display(command, root)
                         for command in plan]}
    for command in plan[2:]:
        output = run(command)
    return {"executed": True, "dry_run": False,
            "proposal": proposal["identity"]["slug"],
            "branch": proposal["identity"]["branch"],
            "pull_request": output.strip(),
            "plan": [_display(command, root) for command in plan]}


def _preview_main(argv):
    parser = argparse.ArgumentParser(
        description="Generate one reviewable upgrade proposal "
                    "(nonpublishing preview by default; identity "
                    "from the accepted/candidate version pair so "
                    "retries reuse the same proposal)")
    parser.add_argument("--candidate-oci-cli", metavar="X.Y.Z",
                        required=True)
    parser.add_argument("--candidate-sdk", metavar="X.Y.Z",
                        required=True)
    parser.add_argument("--metadata-file", type=Path, default=None,
                        help="recorded PyPI JSON for discovery "
                             "instead of fetching it")
    parser.add_argument("--candidate-venv", type=Path, default=None)
    parser.add_argument("--supported-venv", type=Path,
                        default=DEFAULT_VENV)
    parser.add_argument("--roci-bin", type=Path,
                        default=ROOT / "target" / "release" / "roci")
    parser.add_argument("--seed", type=int, default=42,
                        help="differential report seed")
    parser.add_argument("--prepare-candidate",
                        choices=("auto", "check", "install"),
                        default="auto",
                        help="auto checks, installs only if the "
                             "check fails, then re-checks")
    parser.add_argument("--reuse-inventory-diff", type=Path,
                        default=None,
                        help="recorded inventory diff JSON to chain "
                             "instead of re-running the comparison")
    parser.add_argument("--reuse-option-diff", type=Path,
                        default=None)
    parser.add_argument("--reuse-staging-dir", type=Path,
                        default=None)
    parser.add_argument("--reuse-upgrade-report", type=Path,
                        default=None)
    parser.add_argument("--differential-offline",
                        action="store_true",
                        help="run the differential stage inside a "
                             "loopback-only network namespace")
    parser.add_argument("--output-dir", type=Path, default=None,
                        help="proposal package directory (default: "
                             "target/upgrade-proposal/<identity>)")
    parser.add_argument("--format", choices=("text", "json"),
                        default="text")
    parser.add_argument("--inject-stage-failure", choices=STAGES,
                        default=None,
                        help="verification hook: fail one stage "
                             "and confirm readiness is blocked")
    args = parser.parse_args(argv)
    try:
        accepted = load_reference_versions()
        candidate = candidate_versions(
            accepted, args.candidate_oci_cli, args.candidate_sdk)
        identity = proposal_identity(accepted, candidate)
        output_dir = args.output_dir or (
            ROOT / "target" / "upgrade-proposal" / identity["slug"])
        reuse = {}
        for name, value in (
                ("inventory-diff", args.reuse_inventory_diff),
                ("option-diff", args.reuse_option_diff),
                ("candidate-generation", args.reuse_staging_dir),
                ("differential-report", args.reuse_upgrade_report)):
            if value is not None:
                reuse[name] = value
        proposal, reused_existing = build_proposal(
            root=ROOT, accepted=accepted, candidate=candidate,
            output_dir=output_dir,
            metadata_file=args.metadata_file,
            candidate_venv=args.candidate_venv,
            supported_venv=args.supported_venv,
            roci_bin=args.roci_bin, seed=args.seed, reuse=reuse,
            prepare=args.prepare_candidate,
            inject_failure=args.inject_stage_failure,
            differential_offline=args.differential_offline)
    except (ProposalError, ReferenceInstallError,
            ReferenceVersionError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if args.format == "json":
        print(json.dumps(proposal, indent=2, sort_keys=True))
    else:
        sys.stdout.write(render_text(proposal, output_dir,
                                     reused_existing))
    return 0 if proposal["readiness"] == "ready-for-review" else 1


def _publish_main(argv):
    parser = argparse.ArgumentParser(
        description="Isolated authorized write step for a packaged "
                    "upgrade proposal (dry run by default; runs no "
                    "candidate code; draft pull request only, "
                    "never auto-merge or release)")
    parser.add_argument("--proposal-dir", type=Path, required=True)
    parser.add_argument("--base", default="main")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--dry-run", action="store_true",
                       help="print the exact write plan and "
                            "execute nothing (default)")
    group.add_argument("--authorize-write", action="store_true",
                       help="execute the write step: reuse or "
                            "create the identity branch and draft "
                            "pull request")
    args = parser.parse_args(argv)
    try:
        result = publish(
            args.proposal_dir, base=args.base,
            dry_run=not args.authorize_write,
            authorize_write=args.authorize_write)
    except PublishRefused as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1
    except ProposalError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if argv and argv[0] == "publish":
        return _publish_main(argv[1:])
    if argv and argv[0] == "preview":
        return _preview_main(argv[1:])
    return _preview_main(argv)


if __name__ == "__main__":
    sys.exit(main())
