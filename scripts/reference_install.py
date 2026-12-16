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
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reference_versions import (  # noqa: E402
    ReferenceVersionError,
    load_reference_versions,
)

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_VENV = ROOT / "target" / "reference"

# Top-level entries a venv created by `python -m venv` may contain.
# Anything else in an incompatible venv is treated as a developer file
# that must not be destroyed by a rebuild.
_VENV_ENTRIES = {
    "bin", "include", "lib", "lib64", "pyvenv.cfg",
    "Scripts", "Include", "Lib", "share",
}

_PROBE = """
import json, sys
from importlib.metadata import PackageNotFoundError, version
found = {}
for name in ("oci-cli", "oci"):
    try:
        found[name] = version(name)
    except PackageNotFoundError:
        found[name] = None
print(json.dumps({
    "python": list(sys.version_info[:3]),
    "prefix": sys.prefix,
    "distributions": found,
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


def _verify(venv, versions, runner):
    """Probe and require an exact pin match; return the probe info."""
    info = probe(venv_python(venv), runner)
    problems = mismatches(info, venv, versions) + \
        entry_point_problems(venv)
    if problems:
        raise ReferenceInstallError(
            f"reference environment {venv} does not match "
            f"reference-versions.json: " + "; ".join(problems)
            + "; it was not accepted -- rerun to retry")
    return info


def _describe(venv, info, versions):
    python = ".".join(str(part) for part in info["python"][:3])
    return (f"reference environment ready: {venv} "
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


def _build_fresh(venv, base_python, versions, runner):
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
        _verify(staging, versions, runner)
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
    return _verify(venv, versions, runner)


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


def install(venv, base_python, versions, runner=_run, check_only=False):
    """Provision or verify the reference venv; return a status line."""
    venv = Path(venv)
    if venv.is_dir() and (venv / "pyvenv.cfg").is_file():
        info = probe(venv_python(venv), runner)
        problems = mismatches(info, venv, versions) + \
            entry_point_problems(venv)
        if not problems:
            return _describe(venv, info, versions) + " (reused)"
        if check_only:
            raise ReferenceInstallError(
                f"reference environment {venv} does not match "
                f"reference-versions.json: " + "; ".join(problems))
        prefix_ok = not any("prefix" in problem for problem in problems)
        if _python_matches(info, versions) and prefix_ok:
            # Right interpreter, partial or wrong distributions (for
            # example an interrupted install) or broken console
            # scripts: repair in place.
            distributions_ok = info is not None and all(
                info.get("distributions", {}).get(name) == pin
                for name, pin in versions.pins.items())
            _pip_install(venv, versions, runner,
                         force_reinstall=distributions_ok)
            info = _verify(venv, versions, runner)
            return _describe(venv, info, versions) + " (repaired)"
        # Wrong Python or broken interpreter: rebuild, but never
        # destroy unrelated files that happen to live there.
        _refuse_unrelated(venv)
    elif check_only:
        raise ReferenceInstallError(
            f"reference environment {venv} does not exist or is not "
            f"a virtual environment; run `mise run reference` "
            f"(online) to provision it")
    else:
        _refuse_unrelated(venv)
    check_base_python(base_python, versions, runner)
    info = _build_fresh(venv, base_python, versions, runner)
    return _describe(venv, info, versions) + " (created)"


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Create and verify the private pinned OCI CLI "
                    "reference environment (online; recorded replay "
                    "needs no Python)")
    parser.add_argument(
        "--venv", type=Path, default=DEFAULT_VENV,
        help="virtual environment directory (default: target/reference)")
    parser.add_argument(
        "--python", default=sys.executable,
        help="configured Python interpreter used to create the venv "
             "(default: the interpreter running this script, which "
             "mise resolves to the pinned Python)")
    parser.add_argument(
        "--check", action="store_true",
        help="verify the existing environment only; install nothing "
             "and use no network")
    args = parser.parse_args(argv)
    try:
        versions = load_reference_versions()
        print(install(args.venv, args.python, versions,
                      check_only=args.check))
    except (ReferenceVersionError, ReferenceInstallError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
