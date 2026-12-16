#!/usr/bin/env python3
"""Create and verify the private pinned OCI CLI reference environment.

``mise run reference`` (or ``python3 scripts/reference_install.py``
without mise) provisions ``target/reference`` -- ignored build space --
as a dedicated virtual environment holding exactly the distributions
pinned in ``reference-versions.json``, resolved through
``scripts/reference_versions.py``. Installation is online and separate
from offline comparison; recorded replay needs no Python at all.

Guarantees:

- The configured interpreter must match the pinned Python before
  anything is created; packages are installed only with the venv
  interpreter's own pip (``<venv>/bin/python -m pip``), never into the
  global environment.
- Success is declared only after probing the venv interpreter and
  confirming its Python and both distribution versions match the pins
  exactly. A partial or interrupted installation is therefore never
  accepted; rerunning repairs it.
- A matching environment is reused untouched (no network).
- An environment with the right Python but missing or wrong
  distributions is repaired in place with pip.
- An incompatible environment (wrong Python, broken interpreter) is
  rebuilt in a staging directory and swapped in only after the new
  environment verifies, so a failed rebuild leaves the old one in
  place. Console-script shebangs embed the staging path, so they are
  relocated to the final path after the swap and the ``oci`` entry
  point is part of verification: an environment whose scripts point
  elsewhere is repaired, never reused. A target that is not a recognizable venv, or a venv holding
  unrelated files, is refused untouched rather than destroyed.

Candidate environments (``--candidate-oci-cli X --candidate-sdk Y``)
compare an explicitly selected, not-yet-accepted pair against the
accepted reference in the same checkout without ever touching it:

- Both candidate versions are required, must be exact ``X.Y.Z`` pins,
  and must differ from the accepted pair. The Python pin still comes
  from ``reference-versions.json``; candidate mode never writes that
  record or any other tracked file, and never promotes a candidate.
- Default storage is keyed by interpreter and package versions under
  ignored ``target/reference-candidates/``
  (``py<python>-oci-cli-<cli>-sdk-<sdk>``), separate from the accepted
  ``target/reference``; a candidate target overlapping the accepted
  environment is refused. An explicit ``--venv`` may relocate a
  candidate (for example into a disposable directory).
- pip's resolver enforces pair compatibility from the packages' own
  metadata (for example ``oci-cli`` pins its exact ``oci`` SDK), so an
  incompatible pair fails during preparation. A candidate that does
  not already match exactly is always rebuilt in staging and swapped
  in only after verification, so a failed candidate install leaves
  any previous candidate -- and always the accepted environment --
  untouched.
- Setup outcome is recorded in ``<venv>.candidate.json`` beside the
  venv: requested and accepted versions, the explicitly resolved
  interpreter and ``oci`` entry point, the actual installed Python,
  distributions and full dependency list, and ``--version``/``--help``
  verification of the candidate CLI (the only candidate execution
  preparation performs). Comparisons must gate on
  ``require_candidate_ready`` (or ``--check`` with the candidate
  flags), which re-probes the environment and refuses missing,
  failed or drifted metadata. Only preparation downloads packages;
  candidate test traffic stays isolated from this installer.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    ReferenceVersions,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_VENV = ROOT / "target" / "reference"
DEFAULT_CANDIDATE_ROOT = ROOT / "target" / "reference-candidates"
CANDIDATE_METADATA_SCHEMA = 1
_CANDIDATE_VERSION = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")

# Top-level entries a venv created by `python -m venv` may contain.
# Anything else in an incompatible venv is treated as a developer file
# that must not be destroyed by a rebuild.
_VENV_ENTRIES = {
    "bin", "include", "lib", "lib64", "pyvenv.cfg",
    "Scripts", "Include", "Lib", "share",
}

_PROBE = """
import json, sys
from importlib.metadata import PackageNotFoundError, distributions, version
found = {}
for name in ("oci-cli", "oci"):
    try:
        found[name] = version(name)
    except PackageNotFoundError:
        found[name] = None
installed = sorted({
    (dist.metadata["Name"], dist.version)
    for dist in distributions() if dist.metadata["Name"]
})
print(json.dumps({
    "python": list(sys.version_info[:3]),
    "prefix": sys.prefix,
    "distributions": found,
    "installed": [{"name": name, "version": ver}
                  for name, ver in installed],
}))
"""


class ReferenceInstallError(RuntimeError):
    """The reference environment cannot be provisioned or verified."""


def _clean_env():
    """Environment for venv subprocesses, free of host Python state."""
    env = dict(os.environ)
    for key in ("PYTHONPATH", "PYTHONHOME", "VIRTUAL_ENV"):
        env.pop(key, None)
    env["PYTHONNOUSERSITE"] = "1"
    env["PIP_DISABLE_PIP_VERSION_CHECK"] = "1"
    return env


def _run(command, capture=False):
    """Run a command; return (returncode, stdout, stderr)."""
    if capture:
        result = subprocess.run(
            command, env=_clean_env(), stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, text=True)
        return result.returncode, result.stdout, result.stderr
    result = subprocess.run(command, env=_clean_env())
    return result.returncode, "", ""


def venv_python(venv):
    """Interpreter path inside a venv (POSIX or Windows layout)."""
    for relative in (Path("bin") / "python", Path("Scripts") / "python.exe"):
        candidate = venv / relative
        if candidate.exists() or candidate.is_symlink():
            return candidate
    return venv / "bin" / "python"


def venv_cli(venv):
    """Explicit ``oci`` entry-point path inside a venv."""
    scripts = venv_python(venv).parent
    return scripts / ("oci.exe" if scripts.name == "Scripts" else "oci")


def probe(python, runner=_run):
    """Probe an interpreter; return its info dict or None if unusable."""
    try:
        code, stdout, _ = runner([str(python), "-I", "-c", _PROBE],
                                 capture=True)
    except OSError:
        return None
    if code != 0:
        return None
    try:
        info = json.loads(stdout.strip().splitlines()[-1])
    except (ValueError, IndexError):
        return None
    if not isinstance(info, dict) or "python" not in info:
        return None
    return info


def mismatches(info, venv, versions):
    """Reasons a probed environment does not match the pins."""
    if info is None:
        return ["interpreter is missing or does not run"]
    problems = []
    if tuple(info["python"][:2]) != versions.python_tuple:
        found = ".".join(str(part) for part in info["python"][:3])
        problems.append(
            f"Python {found} is installed, expected {versions.python}")
    prefix = Path(info.get("prefix", ""))
    try:
        same_prefix = prefix.resolve() == venv.resolve()
    except OSError:
        same_prefix = False
    if not same_prefix:
        problems.append(
            f"interpreter prefix {prefix} is not the venv {venv}")
    for name, pin in versions.pins.items():
        found = info.get("distributions", {}).get(name)
        if found is None:
            problems.append(f"{name} is not installed (expected {pin})")
        elif found != pin:
            problems.append(f"{name} {found} is installed, expected {pin}")
    return problems


def _python_matches(info, versions):
    return info is not None and \
        tuple(info["python"][:2]) == versions.python_tuple


def check_base_python(python, versions, runner=_run):
    """Require the configured interpreter to match the pinned Python."""
    info = probe(python, runner)
    if info is None:
        raise ReferenceInstallError(
            f"configured Python interpreter {python} does not run; "
            f"install Python {versions.python} (mise install) and retry")
    if not _python_matches(info, versions):
        found = ".".join(str(part) for part in info["python"][:3])
        raise ReferenceInstallError(
            f"reference requires Python {versions.python}, but "
            f"{python} is Python {found}; run `mise install` and "
            f"`mise run reference`, or pass --python with a Python "
            f"{versions.python} interpreter")


def entry_point_problems(venv):
    """Problems with the venv's ``oci`` console script, if any."""
    scripts = venv_python(venv).parent
    entry = scripts / ("oci.exe" if scripts.name == "Scripts" else "oci")
    if not entry.is_file():
        return [f"oci entry point {entry} is missing"]
    if scripts.name == "Scripts":
        return []
    try:
        first = entry.read_bytes().splitlines()[0].decode(
            "utf-8", "replace")
    except (OSError, IndexError):
        return [f"oci entry point {entry} is unreadable"]
    if first.startswith("#!"):
        interpreter = Path(first[2:].strip().split()[0])
        # Compare directories without resolving the interpreter
        # itself: <venv>/bin/python is normally a symlink to the base
        # interpreter, which lives outside the venv by design.
        inside = Path(os.path.realpath(interpreter.parent)).parent == \
            venv.resolve()
        if not inside:
            return [f"oci entry point {entry} uses interpreter "
                    f"{interpreter}, outside the venv"]
    return []


def _pip_install(venv, versions, runner, force_reinstall=False):
    """Install the exact pins with the venv interpreter's pip."""
    python = venv_python(venv)
    code, _, _ = runner([str(python), "-I", "-m", "pip", "--version"],
                        capture=True)
    if code != 0:
        code, _, _ = runner(
            [str(python), "-I", "-m", "ensurepip", "--default-pip"])
        if code != 0:
            raise ReferenceInstallError(
                f"pip is unavailable in {venv} and ensurepip failed; "
                f"the environment was not accepted")
    command = [str(python), "-I", "-m", "pip", "install",
               "--disable-pip-version-check"]
    if force_reinstall:
        # Versions already match but console scripts are broken or
        # missing; only a reinstall regenerates them.
        command += ["--force-reinstall", "--no-deps"]
    code, _, _ = runner([*command, *versions.pip_requirements])
    if code != 0:
        raise ReferenceInstallError(
            f"pip install of {' '.join(versions.pip_requirements)} "
            f"failed (exit {code}); the partial environment in {venv} "
            f"was not accepted -- rerun to retry")


def _verify(venv, versions, runner, origin="reference-versions.json",
            kind="reference"):
    """Probe and require an exact pin match; return the probe info."""
    info = probe(venv_python(venv), runner)
    problems = mismatches(info, venv, versions) + \
        entry_point_problems(venv)
    if problems:
        raise ReferenceInstallError(
            f"{kind} environment {venv} does not match "
            f"{origin}: " + "; ".join(problems)
            + "; it was not accepted -- rerun to retry")
    return info


def _describe(venv, info, versions, kind="reference"):
    python = ".".join(str(part) for part in info["python"][:3])
    return (f"{kind} environment ready: {venv} "
            f"(Python {python}, oci-cli {versions.oci_cli}, "
            f"oci (SDK) {versions.sdk})")


def _refuse_unrelated(venv):
    """Refuse to destroy a target holding non-venv files."""
    if venv.is_symlink() or (venv.exists() and not venv.is_dir()):
        raise ReferenceInstallError(
            f"{venv} exists and is not a directory; refusing to "
            f"replace it -- move it aside and rerun")
    if not venv.is_dir():
        return
    if not (venv / "pyvenv.cfg").is_file():
        raise ReferenceInstallError(
            f"{venv} exists but is not a Python virtual environment "
            f"(no pyvenv.cfg); refusing to destroy unrelated files -- "
            f"move it aside and rerun")
    unrelated = sorted(
        entry.name for entry in venv.iterdir()
        if entry.name not in _VENV_ENTRIES)
    if unrelated:
        raise ReferenceInstallError(
            f"{venv} is an incompatible virtual environment but also "
            f"contains unrelated file(s): {', '.join(unrelated)}; "
            f"refusing to destroy them -- move them aside and rerun")


def _build_fresh(venv, base_python, versions, runner,
                 origin="reference-versions.json", kind="reference"):
    """Build in staging, verify, then swap into place.

    An existing (incompatible) venv stays untouched until the staged
    replacement verifies; the swap itself is two renames on the same
    filesystem.
    """
    venv.parent.mkdir(parents=True, exist_ok=True)
    staging = venv.parent / f".{venv.name}.staging-{os.getpid()}"
    previous = venv.parent / f".{venv.name}.previous-{os.getpid()}"
    for leftover in (staging, previous):
        if leftover.exists():
            shutil.rmtree(leftover)
    try:
        code, _, _ = runner(
            [str(base_python), "-I", "-m", "venv", str(staging)])
        if code != 0:
            raise ReferenceInstallError(
                f"creating a virtual environment with {base_python} "
                f"failed (exit {code}); nothing was installed")
        _pip_install(staging, versions, runner)
        _verify(staging, versions, runner, origin, kind)
    except BaseException:
        # A failed or interrupted build never replaces the target;
        # drop the partial staging tree so a retry starts clean.
        shutil.rmtree(staging, ignore_errors=True)
        raise
    if venv.exists():
        os.rename(venv, previous)
    try:
        os.rename(staging, venv)
    except BaseException:
        if previous.exists() and not venv.exists():
            os.rename(previous, venv)
        raise
    shutil.rmtree(previous, ignore_errors=True)
    _relocate_scripts(staging, venv)
    return _verify(venv, versions, runner, origin, kind)


def _relocate_scripts(staging, venv):
    """Point console-script shebangs at the venv's final location.

    pip and venv embed the absolute staging path in ``bin/*`` scripts
    and activation files; rewrite it to the swapped-in path. Binary
    launchers (Windows ``.exe``) cannot be rewritten this way and are
    left to the entry-point check in verification.
    """
    replacements = [
        (str(Path(staging).resolve()).encode(),
         str(Path(venv).resolve()).encode()),
        (str(staging).encode(), str(venv).encode()),
    ]
    candidates = [venv / "pyvenv.cfg"]
    for scripts in (venv / "bin", venv / "Scripts"):
        if scripts.is_dir():
            candidates += [entry for entry in scripts.iterdir()
                           if entry.is_file() and not entry.is_symlink()]
    for candidate in candidates:
        try:
            if candidate.stat().st_size > 1024 * 1024:
                continue
            data = candidate.read_bytes()
        except OSError:
            continue
        updated = data
        for old, new in replacements:
            if old != new:
                updated = updated.replace(old, new)
        if updated != data:
            candidate.write_bytes(updated)


def install(venv, base_python, versions, runner=_run, check_only=False,
            fresh_only=False, origin="reference-versions.json",
            kind="reference", provision_hint="`mise run reference`"):
    """Provision or verify a reference venv; return a status line.

    ``fresh_only`` (candidate mode) never repairs in place: a
    non-matching environment is rebuilt in staging and swapped in
    only after verification, so a failed install leaves the previous
    environment untouched.
    """
    venv = Path(venv)
    if venv.is_dir() and (venv / "pyvenv.cfg").is_file():
        info = probe(venv_python(venv), runner)
        problems = mismatches(info, venv, versions) + \
            entry_point_problems(venv)
        if not problems:
            return _describe(venv, info, versions, kind) + " (reused)"
        if check_only:
            raise ReferenceInstallError(
                f"{kind} environment {venv} does not match "
                f"{origin}: " + "; ".join(problems))
        prefix_ok = not any("prefix" in problem for problem in problems)
        if not fresh_only and _python_matches(info, versions) \
                and prefix_ok:
            # Right interpreter, partial or wrong distributions (for
            # example an interrupted install) or broken console
            # scripts: repair in place.
            distributions_ok = info is not None and all(
                info.get("distributions", {}).get(name) == pin
                for name, pin in versions.pins.items())
            _pip_install(venv, versions, runner,
                         force_reinstall=distributions_ok)
            info = _verify(venv, versions, runner, origin, kind)
            return _describe(venv, info, versions, kind) + " (repaired)"
        # Wrong Python or broken interpreter: rebuild, but never
        # destroy unrelated files that happen to live there.
        _refuse_unrelated(venv)
    elif check_only:
        raise ReferenceInstallError(
            f"{kind} environment {venv} does not exist or is not "
            f"a virtual environment; run {provision_hint} "
            f"(online) to provision it")
    else:
        _refuse_unrelated(venv)
    check_base_python(base_python, versions, runner)
    info = _build_fresh(venv, base_python, versions, runner,
                        origin, kind)
    return _describe(venv, info, versions, kind) + " (created)"


def candidate_versions(accepted, oci_cli, sdk):
    """Validated candidate pins on the accepted Python; never mutates
    or replaces the accepted record."""
    for field, value in (("oci-cli", oci_cli), ("sdk", sdk)):
        if not isinstance(value, str) or \
                not _CANDIDATE_VERSION.match(value):
            raise ReferenceInstallError(
                f"candidate {field} version must be an exact X.Y.Z "
                f"pin (no ranges, prefixes or pre-releases), "
                f"got {value!r}")
    if oci_cli == accepted.oci_cli and sdk == accepted.sdk:
        raise ReferenceInstallError(
            f"candidate oci-cli {oci_cli} with sdk {sdk} is the "
            f"accepted reference pair; select a different candidate "
            f"or use the accepted environment")
    return ReferenceVersions(python=accepted.python, oci_cli=oci_cli,
                             sdk=sdk)


def candidate_venv_path(versions, root=None):
    """Default candidate storage, keyed by interpreter and packages."""
    base = Path(root) / "target" / "reference-candidates" \
        if root is not None else DEFAULT_CANDIDATE_ROOT
    return base / (f"py{versions.python}-oci-cli-{versions.oci_cli}"
                   f"-sdk-{versions.sdk}")


def candidate_metadata_path(venv):
    """Metadata file recorded beside a candidate venv."""
    venv = Path(venv)
    return venv.parent / f"{venv.name}.candidate.json"


def _overlaps(first, second):
    first, second = Path(first).resolve(), Path(second).resolve()
    return first == second or first in second.parents or \
        second in first.parents


def _versions_dict(versions):
    return {"python": versions.python, "oci_cli": versions.oci_cli,
            "sdk": versions.sdk}


def _actual_dict(info):
    if info is None:
        return None
    return {
        "python": ".".join(str(part) for part in info["python"][:3]),
        "distributions": dict(info.get("distributions", {})),
        "dependencies": info.get("installed", []),
    }


def _verify_candidate_cli(venv, versions, runner):
    """Run only ``--version``/``--help`` on the explicit entry point."""
    cli = venv_cli(venv)
    verification = {}
    for flag in ("--version", "--help"):
        try:
            code, stdout, stderr = runner([str(cli), flag],
                                          capture=True)
        except OSError as error:
            raise ReferenceInstallError(
                f"candidate CLI {cli} {flag} could not run: {error}"
            ) from error
        if code != 0:
            raise ReferenceInstallError(
                f"candidate CLI {cli} {flag} failed (exit {code}); "
                f"the candidate was not accepted for comparison")
        if flag == "--version":
            output = (stdout or stderr).strip()
            if versions.oci_cli not in output:
                raise ReferenceInstallError(
                    f"candidate CLI {cli} --version reported "
                    f"{output!r}, expected oci-cli "
                    f"{versions.oci_cli}; the candidate was not "
                    f"accepted for comparison")
            verification["version"] = {"exit_code": code,
                                       "output": output}
        else:
            data = stdout.encode("utf-8", "replace")
            verification["help"] = {
                "exit_code": code, "bytes": len(data),
                "sha256": hashlib.sha256(data).hexdigest()}
    return verification


def _candidate_metadata(venv, accepted, versions, outcome, info=None,
                        verification=None, error=None):
    return {
        "schema_version": CANDIDATE_METADATA_SCHEMA,
        "kind": "candidate-reference",
        "setup_outcome": outcome,
        "requested": _versions_dict(versions),
        "accepted": _versions_dict(accepted),
        "venv": str(Path(venv).resolve()),
        "interpreter": str(venv_python(venv)),
        "cli": str(venv_cli(venv)),
        "actual": _actual_dict(info),
        "verification": verification,
        "error": error,
        "recorded_at": datetime.now(timezone.utc).isoformat(),
    }


def _write_candidate_metadata(venv, metadata):
    path = candidate_metadata_path(venv)
    path.parent.mkdir(parents=True, exist_ok=True)
    staging = path.parent / f".{path.name}.tmp-{os.getpid()}"
    staging.write_text(json.dumps(metadata, indent=2, sort_keys=True)
                       + "\n", encoding="utf-8")
    os.replace(staging, path)
    return path


def load_candidate_metadata(venv):
    """Read recorded candidate metadata; raise if absent/malformed."""
    path = candidate_metadata_path(venv)
    try:
        metadata = json.loads(path.read_text(encoding="utf-8"))
    except OSError as error:
        raise ReferenceInstallError(
            f"candidate metadata {path} is unavailable ({error}); "
            f"provision the candidate before comparing") from error
    except json.JSONDecodeError as error:
        raise ReferenceInstallError(
            f"candidate metadata {path} is not valid JSON: {error}; "
            f"re-provision the candidate before comparing") from error
    if not isinstance(metadata, dict) or \
            metadata.get("schema_version") != \
            CANDIDATE_METADATA_SCHEMA or \
            metadata.get("kind") != "candidate-reference":
        raise ReferenceInstallError(
            f"candidate metadata {path} has an unsupported schema; "
            f"re-provision the candidate before comparing")
    return metadata


def require_candidate_ready(venv, versions=None, runner=_run):
    """Gate for comparisons: recorded success plus a live re-probe.

    Returns the metadata only when setup was recorded ``ready``, the
    requested versions match ``versions`` (when given), and the
    explicitly resolved interpreter and CLI still report exactly the
    recorded Python, distributions and dependency list.
    """
    venv = Path(venv)
    metadata = load_candidate_metadata(venv)
    path = candidate_metadata_path(venv)
    if metadata.get("setup_outcome") != "ready":
        raise ReferenceInstallError(
            f"candidate {venv} is not ready for comparison: "
            f"{path} records setup_outcome "
            f"{metadata.get('setup_outcome')!r}"
            + (f" ({metadata['error']})" if metadata.get("error")
               else "")
            + "; re-provision it before comparing")
    requested = metadata.get("requested") or {}
    try:
        recorded = ReferenceVersions(
            python=requested["python"], oci_cli=requested["oci_cli"],
            sdk=requested["sdk"])
    except (KeyError, TypeError) as error:
        raise ReferenceInstallError(
            f"candidate metadata {path} lacks requested versions; "
            f"re-provision the candidate before comparing") from error
    if versions is not None and recorded != versions:
        raise ReferenceInstallError(
            f"candidate metadata {path} records "
            f"{recorded.describe()}, not the requested "
            f"{versions.describe()}; provision that candidate first")
    if metadata.get("venv") != str(venv.resolve()):
        raise ReferenceInstallError(
            f"candidate metadata {path} was recorded for "
            f"{metadata.get('venv')}, not {venv.resolve()}; "
            f"re-provision the candidate before comparing")
    info = probe(venv_python(venv), runner)
    problems = mismatches(info, venv, recorded) + \
        entry_point_problems(venv)
    if problems:
        raise ReferenceInstallError(
            f"candidate environment {venv} no longer matches its "
            f"metadata: " + "; ".join(problems)
            + "; re-provision it before comparing")
    if _actual_dict(info) != metadata.get("actual"):
        raise ReferenceInstallError(
            f"candidate environment {venv} has drifted from the "
            f"actual versions and dependencies recorded in {path}; "
            f"re-provision it before comparing")
    _verify_candidate_cli(venv, recorded, runner)
    return metadata


def install_candidate(venv, base_python, accepted, oci_cli, sdk,
                      runner=_run, check_only=False):
    """Provision or verify an isolated candidate; return status line.

    ``venv=None`` selects the keyed default under
    ``target/reference-candidates/``. A failed (non-check) setup is
    recorded as ``failed`` in the candidate metadata; ``--check``
    writes nothing and gates on ``require_candidate_ready``.
    """
    versions = candidate_versions(accepted, oci_cli, sdk)
    venv = Path(venv) if venv is not None \
        else candidate_venv_path(versions)
    if _overlaps(venv, DEFAULT_VENV):
        raise ReferenceInstallError(
            f"candidate environment {venv} overlaps the accepted "
            f"reference {DEFAULT_VENV}; candidates are stored "
            f"separately (default: {candidate_venv_path(versions)}) "
            f"and never replace the accepted pins")
    hint = (f"`python3 scripts/reference_install.py "
            f"--candidate-oci-cli {oci_cli} --candidate-sdk {sdk}`")
    if check_only:
        install(venv, base_python, versions, runner=runner,
                check_only=True, fresh_only=True,
                origin="the requested candidate versions",
                kind="candidate reference", provision_hint=hint)
        require_candidate_ready(venv, versions, runner)
        info = probe(venv_python(venv), runner)
        return _describe(venv, info, versions,
                         "candidate reference") + \
            f" (checked; metadata {candidate_metadata_path(venv)})"
    try:
        status = install(venv, base_python, versions, runner=runner,
                         fresh_only=True,
                         origin="the requested candidate versions",
                         kind="candidate reference",
                         provision_hint=hint)
        info = probe(venv_python(venv), runner)
        problems = mismatches(info, venv, versions)
        dependencies = {(entry.get("name"), entry.get("version"))
                        for entry in (info or {}).get("installed", [])
                        if isinstance(entry, dict)}
        for name, pin in versions.pins.items():
            if (name, pin) not in dependencies:
                problems.append(
                    f"dependency record does not include {name} {pin}")
        if problems:
            raise ReferenceInstallError(
                f"candidate environment {venv} does not match the "
                f"requested candidate versions: "
                + "; ".join(problems)
                + "; it was not accepted for comparison")
        verification = _verify_candidate_cli(venv, versions, runner)
    except BaseException as error:
        # Record the failure beside the candidate (ignored storage);
        # the accepted environment and pins are never touched here.
        info = probe(venv_python(venv), runner) \
            if venv.is_dir() else None
        try:
            _write_candidate_metadata(venv, _candidate_metadata(
                venv, accepted, versions, "failed", info=info,
                error=str(error) or type(error).__name__))
        except OSError:
            pass  # the original setup error is the one to report
        raise
    metadata_path = _write_candidate_metadata(
        venv, _candidate_metadata(venv, accepted, versions, "ready",
                                  info=info,
                                  verification=verification))
    return status + (f"; interpreter {venv_python(venv)}; "
                     f"cli {venv_cli(venv)}; "
                     f"metadata {metadata_path}")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Create and verify the private pinned OCI CLI "
                    "reference environment (online; recorded replay "
                    "needs no Python)")
    parser.add_argument(
        "--venv", type=Path, default=None,
        help="virtual environment directory (default: "
             "target/reference, or the keyed "
             "target/reference-candidates/py<python>-oci-cli-<cli>"
             "-sdk-<sdk> for a candidate)")
    parser.add_argument(
        "--python", default=sys.executable,
        help="configured Python interpreter used to create the venv "
             "(default: the interpreter running this script, which "
             "mise resolves to the pinned Python)")
    parser.add_argument(
        "--candidate-oci-cli", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI CLI version to provision in "
             "isolation; requires --candidate-sdk and never changes "
             "the accepted pins")
    parser.add_argument(
        "--candidate-sdk", metavar="X.Y.Z", default=None,
        help="explicit candidate OCI SDK (oci) version paired with "
             "--candidate-oci-cli; pip's resolver rejects an "
             "incompatible pair")
    parser.add_argument(
        "--check", action="store_true",
        help="verify the existing environment only; install nothing "
             "and use no network (for a candidate, also require its "
             "recorded ready metadata)")
    args = parser.parse_args(argv)
    if (args.candidate_oci_cli is None) != (args.candidate_sdk is None):
        parser.error("--candidate-oci-cli and --candidate-sdk must "
                     "be given together")
    try:
        versions = load_reference_versions()
        if args.candidate_oci_cli is not None:
            print(install_candidate(
                args.venv, args.python, versions,
                args.candidate_oci_cli, args.candidate_sdk,
                check_only=args.check))
        else:
            print(install(args.venv or DEFAULT_VENV, args.python,
                          versions, check_only=args.check))
    except (ReferenceVersionError, ReferenceInstallError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
