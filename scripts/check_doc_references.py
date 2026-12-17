#!/usr/bin/env python3
"""Validate references in the active agent/developer documentation.

Active guidance is AGENTS.md, README.md, docs/*.md and
docs/agents/*.md; historical tickets and archived benchmark notes
under .scratch/ are deliberately out of scope. The checker resolves
local Markdown links and anchors, repository paths in inline code,
documented `mise run <task>` names against mise.toml, and explicit
OCI CLI / Python version pins against reference-versions.json.

It never executes examples and makes no network calls: external
URLs, placeholder arguments (`<...>`, `$VAR`, `{...}`), generated
outputs (`target/...`, staging artifacts) and documented globs are
distinguished from literal paths. Fenced code blocks are scanned
only for mise task names, so shell pipelines are not misparsed.
Diagnostics are `file:line: kind: message` with distinct kinds:
broken-link, broken-anchor, missing-path, empty-glob, unknown-task,
version-pin.
"""
import argparse
import glob as glob_module
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

LINK = re.compile(r"\[[^\]]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
INLINE_CODE = re.compile(r"`([^`\n]+)`")
MISE_TASK = re.compile(r"\bmise run ([a-z][a-z0-9-]*)\b")
OCI_PIN = re.compile(r"\bOCI CLI (\d+\.\d+\.\d+)\b")
PYTHON_PIN = re.compile(r"\bPython (\d+\.\d+)\b")
HEADING = re.compile(r"^#{1,6}\s+(.*?)\s*#*\s*$")

PATH_PREFIXES = (
    "crates/", "src/", "scripts/", "tests/", "data/", "docs/",
    ".github/", ".scratch/",
)
ROOT_FILES = {
    "AGENTS.md", "README.md", "CHANGELOG.md", "PLAN.md", "GLOSSARY.md",
    "Cargo.toml", "Cargo.lock", "mise.toml", "deny.toml",
    "reference-versions.json",
}
GENERATED_PREFIXES = ("target/", "staging/", "dist/")
HISTORICAL = re.compile(
    r"\b(deleted|removed|no longer|retired|planted|disposable)\b", re.I
)


def slug(heading):
    text = re.sub(r"`([^`]*)`", r"\1", heading).lower()
    text = re.sub(r"[^a-z0-9 _-]", "", text)
    return re.sub(r"\s+", "-", text.strip())


def anchors(path):
    found = set()
    try:
        lines = path.read_text(errors="replace").splitlines()
    except OSError:
        return found
    for line in lines:
        match = HEADING.match(line)
        if match:
            found.add(slug(match.group(1)))
    return found


def mise_tasks(root):
    text = (root / "mise.toml").read_text(errors="replace")
    return set(re.findall(r"^\[tasks\.([a-z0-9-]+)\]", text, re.M))


def is_placeholder(token):
    return any(marker in token for marker in ("<", ">", "$", "{", "}", " "))


def check_file(path, root, tasks, pins, anchor_cache):
    errors = []
    relative = path.relative_to(root) if path.is_relative_to(root) else path
    in_fence = False
    lines = path.read_text(errors="replace").splitlines()
    for number, line in enumerate(lines, start=1):
        context = " ".join(lines[max(0, number - 2):number + 1]) 
        if line.lstrip().startswith("```"):
            in_fence = not in_fence
            continue
        for task in MISE_TASK.findall(line):
            if task not in tasks:
                errors.append(
                    f"{relative}:{number}: unknown-task: `mise run {task}` "
                    "is not defined in mise.toml"
                )
        if in_fence:
            continue
        for target in LINK.findall(line):
            if re.match(r"^[a-z][a-z0-9+.-]*:", target) or target.startswith("//"):
                continue  # external URL: never fetched
            destination, _, fragment = target.partition("#")
            resolved = (path.parent / destination).resolve() if destination else path
            if destination and not resolved.exists():
                errors.append(
                    f"{relative}:{number}: broken-link: {target} does not "
                    f"resolve relative to {relative.parent}"
                )
            elif fragment and resolved.suffix == ".md":
                known = anchor_cache.setdefault(resolved, anchors(resolved))
                if fragment not in known:
                    errors.append(
                        f"{relative}:{number}: broken-anchor: {target} has "
                        f"no heading anchor #{fragment}"
                    )
        for token in INLINE_CODE.findall(line):
            token = token.strip().rstrip(".,;:")
            if is_placeholder(token) or "://" in token:
                continue
            if token.startswith(GENERATED_PREFIXES):
                continue  # generated output, not a checked-in path
            if "*" in token:
                if token.startswith(PATH_PREFIXES) and not glob_module.glob(
                    str(root / token)
                ):
                    errors.append(
                        f"{relative}:{number}: empty-glob: `{token}` "
                        "matches nothing in the repository"
                    )
                continue
            candidate = token.split("#")[0].rstrip("/")
            if candidate in ROOT_FILES:
                if not (root / candidate).exists():
                    errors.append(
                        f"{relative}:{number}: missing-path: `{token}` "
                        "does not exist at the repository root"
                    )
            elif candidate.startswith(PATH_PREFIXES) and not HISTORICAL.search(
                    context
                ):
                if not (root / candidate).exists():
                    errors.append(
                        f"{relative}:{number}: missing-path: `{token}` "
                        "does not exist relative to the repository root"
                    )
        for found, key, label in (
            (OCI_PIN.findall(line), "oci_cli", "OCI CLI"),
            (PYTHON_PIN.findall(line), "python", "Python"),
        ):
            for version in found:
                if pins.get(key) and version != pins[key]:
                    errors.append(
                        f"{relative}:{number}: version-pin: {label} {version} "
                        f"disagrees with reference-versions.json "
                        f"({label} {pins[key]})"
                    )
    return errors


def active_docs(root):
    docs = [root / "AGENTS.md", root / "README.md"]
    docs += sorted((root / "docs").glob("*.md"))
    docs += sorted((root / "docs" / "agents").glob("*.md"))
    return [doc for doc in docs if doc.exists()]


def check(root, files=None):
    tasks = mise_tasks(root)
    pins = {}
    pin_file = root / "reference-versions.json"
    if pin_file.exists():
        pins = json.loads(pin_file.read_text())
    errors = []
    anchor_cache = {}
    for path in files or active_docs(root):
        errors += check_file(path, root, tasks, pins, anchor_cache)
    return errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--root", default=str(ROOT), help="repository root (default: this repo)"
    )
    parser.add_argument(
        "files",
        nargs="*",
        help="documents to check instead of the active guidance set",
    )
    args = parser.parse_args(argv)
    root = Path(args.root).resolve()
    files = [Path(name).resolve() for name in args.files] or None
    errors = check(root, files)
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        print(
            f"documentation reference check failed with {len(errors)} "
            "diagnostic(s)",
            file=sys.stderr,
        )
        return 1
    count = len(files) if files else len(active_docs(root))
    print(f"documentation references OK ({count} documents)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
