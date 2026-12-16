#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM for a packaged roci release artifact.

Usage:
  generate-sbom.py --target <rust-triple> --artifact <path> --output <path>

The component inventory comes from `cargo metadata --locked
--filter-platform <triple>`: packages reachable from the roci package
through normal (runtime) and build dependencies for that target.
Development-only crates are excluded. The artifact's SHA-256 digest is
bound into metadata.component so the SBOM identifies the exact archive
it describes. Bundled non-crate content (data/NOTICE) is recorded as a
file component; fields Cargo does not provide are omitted, not invented.
"""
import argparse
import hashlib
import json
import pathlib
import subprocess
import sys

GENERATOR_VERSION = "1"


def load_metadata(target):
    out = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1",
         "--filter-platform", target],
        check=True, capture_output=True, text=True)
    return json.loads(out.stdout)


def reachable(metadata):
    """Map package id -> set of dependency kinds ('runtime'/'build')."""
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    root = metadata["resolve"]["root"]
    if root is None:
        root = next(p["id"] for p in metadata["packages"]
                    if p["name"] == "roci")
    kinds = {root: {"runtime"}}
    queue = [root]
    while queue:
        node = nodes[queue.pop()]
        for dep in node["deps"]:
            dep_kinds = set()
            for kind in dep["dep_kinds"]:
                if kind["kind"] is None:
                    dep_kinds.add("runtime")
                elif kind["kind"] == "build":
                    dep_kinds.add("build")
                # dev dependencies are not shipped; excluded.
            if not dep_kinds:
                continue
            known = kinds.setdefault(dep["pkg"], set())
            if not dep_kinds <= known:
                known |= dep_kinds
                queue.append(dep["pkg"])
    return root, kinds


def component(pkg, kinds, features):
    comp = {
        "type": "library",
        "bom-ref": f"pkg:cargo/{pkg['name']}@{pkg['version']}",
        "name": pkg["name"],
        "version": pkg["version"],
        "purl": f"pkg:cargo/{pkg['name']}@{pkg['version']}",
        "scope": "required" if "runtime" in kinds else "excluded",
        "properties": [
            {"name": "roci:dependency-kind",
             "value": ",".join(sorted(kinds))},
        ],
    }
    if pkg.get("license"):
        comp["licenses"] = [{"expression": pkg["license"]}]
    if pkg.get("checksum"):
        comp["hashes"] = [{"alg": "SHA-256", "content": pkg["checksum"]}]
    if pkg.get("source"):
        comp["properties"].append(
            {"name": "roci:source", "value": pkg["source"]})
    if features:
        comp["properties"].append(
            {"name": "roci:features", "value": ",".join(sorted(features))})
    return comp


def build_sbom(metadata, target, artifact_path, artifact_bytes):
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    root, kinds = reachable(metadata)
    if root not in packages:
        raise ValueError("roci package missing from cargo metadata")
    for pkg_id in kinds:
        if pkg_id not in packages:
            raise ValueError(f"incomplete package inventory: {pkg_id}")
    components = []
    for pkg_id in sorted(kinds, key=lambda i: (packages[i]["name"],
                                               packages[i]["version"])):
        if pkg_id == root:
            continue
        if pkg_id not in packages:
            raise ValueError(f"incomplete package inventory: {pkg_id}")
        components.append(component(packages[pkg_id], kinds[pkg_id],
                                    nodes[pkg_id].get("features", [])))
    components.append({
        "type": "file",
        "bom-ref": "file:data/NOTICE",
        "name": "data/NOTICE",
        "properties": [{"name": "roci:dependency-kind", "value": "bundled"}],
    })
    digest = hashlib.sha256(artifact_bytes).hexdigest()
    root_pkg = packages[root]
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "tools": [{"vendor": "roci", "name": "generate-sbom.py",
                       "version": GENERATOR_VERSION}],
            "component": {
                "type": "application",
                "bom-ref": f"pkg:cargo/roci@{root_pkg['version']}",
                "name": "roci",
                "version": root_pkg["version"],
                "hashes": [{"alg": "SHA-256", "content": digest}],
                "properties": [
                    {"name": "roci:target", "value": target},
                    {"name": "roci:artifact",
                     "value": pathlib.Path(artifact_path).name},
                ],
            },
        },
        "components": components,
    }


def validate(sbom):
    errors = []
    if sbom.get("bomFormat") != "CycloneDX":
        errors.append("bomFormat is not CycloneDX")
    if sbom.get("specVersion") != "1.5":
        errors.append("specVersion is not 1.5")
    comp = sbom.get("metadata", {}).get("component", {})
    hashes = comp.get("hashes", [])
    if not hashes or len(hashes[0].get("content", "")) != 64:
        errors.append("metadata.component lacks SHA-256 artifact digest")
    refs = [c.get("bom-ref") for c in sbom.get("components", [])]
    if len(refs) != len(set(refs)):
        errors.append("duplicate component bom-refs")
    for c in sbom.get("components", []):
        if not c.get("name"):
            errors.append("component without name")
    return errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True)
    parser.add_argument("--artifact", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args(argv)
    artifact = pathlib.Path(args.artifact)
    if not artifact.is_file():
        print(f"artifact not found: {artifact}", file=sys.stderr)
        return 1
    try:
        sbom = build_sbom(load_metadata(args.target), args.target,
                          str(artifact), artifact.read_bytes())
    except (ValueError, subprocess.CalledProcessError) as exc:
        print(f"SBOM generation failed: {exc}", file=sys.stderr)
        return 1
    errors = validate(sbom)
    if errors:
        for error in errors:
            print(f"invalid SBOM: {error}", file=sys.stderr)
        return 1
    pathlib.Path(args.output).write_text(
        json.dumps(sbom, indent=2, sort_keys=True) + "\n")
    print(f"wrote {args.output}: {len(sbom['components'])} components "
          f"for {args.target}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
