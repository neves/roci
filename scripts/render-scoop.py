"""Render a Scoop manifest for a tagged release."""
import argparse
import json
from pathlib import Path

from release_metadata import Release


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo")
    parser.add_argument("tag")
    parser.add_argument("checksums", type=Path)
    args = parser.parse_args()
    release = Release(args.repo, args.tag, args.checksums)
    archive = "roci-windows-x64.tar.gz"
    print(json.dumps({
        "version": release.version,
        "description": "Standalone Rust CLI for Oracle Cloud Infrastructure",
        "homepage": release.homepage,
        "architecture": {
            "64bit": {"url": release.url(archive), "hash": release.checksum(archive)},
        },
        "bin": "roci.exe",
    }, indent=2))


if __name__ == "__main__":
    main()
