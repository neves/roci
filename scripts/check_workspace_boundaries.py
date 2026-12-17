#!/usr/bin/env python3
"""Enforce the workspace dependency boundaries in docs/architecture.md.

Reads locked Cargo metadata (or a saved metadata document with
--metadata) and checks *direct* workspace edges only. Transitive
dependencies are never treated as direct imports. Development
dependencies are accounted separately and may cross boundaries for
test helpers; normal and build dependencies must follow the graph:

    roci (executable) -> command groups -> CLI engine -> command data
                                                       -> OCI core
    command groups -> OCI core (direct use allowed)
    executable -> CLI engine / command data / OCI core (composition)

Command data and OCI core import nothing from the workspace, groups
never import each other, and the engine never imports a group. A new
workspace member without a classification below is an error asking
for an architecture review, so boundaries cannot silently widen.
"""
import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

ROLES = {
    "roci": "executable",
    "roci-compute": "command group",
    "roci-database": "command group",
    "roci-object-storage": "command group",
    "roci-session": "command group",
    "roci-setup": "command group",
    "roci-cli-engine": "CLI engine",
    "roci-command-data": "command data",
    "roci-oci-core": "OCI core",
}

# Permitted direct production targets, by source role. The executable
# is the composition root and may depend on every workspace package.
ALLOWED = {
    "executable": None,  # any workspace package
    "command group": {"roci-cli-engine", "roci-oci-core"},
    "CLI engine": {"roci-command-data", "roci-oci-core"},
    "command data": set(),
    "OCI core": set(),
}

RULES = {
    "command group": (
        "command groups may depend only on the CLI engine and OCI core; "
        "groups never import each other and shared needs move down into "
        "the engine or OCI core"
    ),
    "CLI engine": (
        "the CLI engine may depend only on command data and OCI core; "
        "it never imports a command group (group behavior reaches it "
        "through the handler trait)"
    ),
    "command data": "command data imports nothing from the workspace",
    "OCI core": "OCI core imports nothing from the workspace",
}


def workspace_packages(metadata):
    """Return {package id: package} for workspace members only."""
    members = set(metadata.get("workspace_members", []))
    return {
        package["id"]: package
        for package in metadata.get("packages", [])
        if package["id"] in members
    }


def resolve_dependency(dependency, by_name, by_dir):
    """Resolve a dependency entry to a workspace package, if any.

    Path identity wins so renamed dependencies still resolve to the
    real package; the declared name is the fallback for synthetic or
    registry-shaped metadata.
    """
    path = dependency.get("path")
    if path:
        package = by_dir.get(str(Path(path)))
        if package is not None:
            return package
    return by_name.get(dependency.get("name"))


def check(metadata):
    """Return (roles, errors): package roles and boundary violations."""
    packages = workspace_packages(metadata)
    by_name = {package["name"]: package for package in packages.values()}
    by_dir = {
        str(Path(package["manifest_path"]).parent): package
        for package in packages.values()
    }
    roles = {}
    errors = []
    for package in sorted(packages.values(), key=lambda item: item["name"]):
        role = ROLES.get(package["name"])
        if role is None:
            errors.append(
                f"{package['name']}: unclassified workspace package; "
                "request an architecture review and classify it in "
                "scripts/check_workspace_boundaries.py and "
                "docs/architecture.md before adding dependencies"
            )
            continue
        roles[package["name"]] = role
    for package in sorted(packages.values(), key=lambda item: item["name"]):
        role = ROLES.get(package["name"])
        if role is None:
            continue
        allowed = ALLOWED[role]
        for dependency in package.get("dependencies", []):
            target = resolve_dependency(dependency, by_name, by_dir)
            if target is None or target["id"] == package["id"]:
                continue  # external crate or self-reference
            kind = dependency.get("kind") or "normal"
            if kind == "dev":
                continue  # test-only edges are accounted separately
            if allowed is not None and target["name"] not in allowed:
                details = [f"kind={kind}"]
                if dependency.get("rename"):
                    details.append(f"renamed as {dependency['rename']}")
                if dependency.get("optional"):
                    details.append("optional")
                if dependency.get("target"):
                    details.append(f"target={dependency['target']}")
                alternatives = (
                    ", ".join(sorted(allowed)) if allowed else "no workspace packages"
                )
                errors.append(
                    f"{package['name']} ({role}) -> {target['name']} "
                    f"({ROLES.get(target['name'], 'unclassified')}) "
                    f"[{', '.join(details)}]: violates the architecture "
                    f"boundary; {RULES[role]}. Permitted direct workspace "
                    f"dependencies for {package['name']}: {alternatives}."
                )
    return roles, errors


def load_metadata(path):
    if path:
        return json.loads(Path(path).read_text())
    completed = subprocess.run(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if completed.returncode != 0:
        sys.stderr.write(completed.stderr)
        raise SystemExit(
            "error: cargo metadata --locked failed; fix the workspace "
            "manifests/lockfile before checking boundaries"
        )
    return json.loads(completed.stdout)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--metadata",
        help="read a saved `cargo metadata` JSON document instead of "
        "invoking Cargo (used by tests and rehearsals)",
    )
    args = parser.parse_args(argv)
    roles, errors = check(load_metadata(args.metadata))
    for name in sorted(roles):
        print(f"{name}: {roles[name]}")
    if errors:
        for error in errors:
            print(f"error: {error}", file=sys.stderr)
        print(
            f"workspace boundary check failed with {len(errors)} violation(s); "
            "see docs/architecture.md",
            file=sys.stderr,
        )
        return 1
    print("workspace dependency boundaries OK")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
