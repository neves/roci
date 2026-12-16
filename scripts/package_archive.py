#!/usr/bin/env python3
"""Create a byte-identical release archive from identical staged inputs.

Normalizes everything ticket 70 found environment-dependent: entry
order (executable, then data/NOTICE), ownership (uid/gid 0, empty
names), permissions (0o755 executable, 0o644 notice), member
timestamps and the gzip header.  The stable timestamp comes from
reviewed release metadata: ``SOURCE_DATE_EPOCH`` when set, otherwise
the commit time of the release tag (or HEAD for rehearsals).

This makes the packaging layer deterministic.  It does not claim the
binary inside is reproducible on every target; see
docs/reproducibility.md for what was measured.
"""

import argparse
import gzip
import io
import os
import pathlib
import subprocess
import sys
import tarfile


def stable_timestamp(tag=None, repo="."):
    epoch = os.environ.get("SOURCE_DATE_EPOCH")
    if epoch:
        try:
            value = int(epoch)
        except ValueError:
            raise SystemExit(f"invalid SOURCE_DATE_EPOCH: {epoch!r}")
        if value < 0:
            raise SystemExit(f"invalid SOURCE_DATE_EPOCH: {epoch!r}")
        return value
    for revision in (tag, "HEAD"):
        if not revision:
            continue
        result = subprocess.run(
            ["git", "-C", str(repo), "log", "-1", "--format=%ct", revision],
            capture_output=True, text=True)
        if result.returncode == 0 and result.stdout.strip().isdigit():
            return int(result.stdout.strip())
    raise SystemExit(
        "cannot derive a stable timestamp: set SOURCE_DATE_EPOCH or "
        "run inside the git checkout")


def build_archive(members, timestamp):
    """members: list of (arcname, bytes, mode). Returns archive bytes."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w",
                      format=tarfile.USTAR_FORMAT) as tar:
        for arcname, content, mode in members:
            info = tarfile.TarInfo(arcname)
            info.size = len(content)
            info.mtime = timestamp
            info.mode = mode
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            info.type = tarfile.REGTYPE
            tar.addfile(info, io.BytesIO(content))
    out = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=out,
                       mtime=timestamp, compresslevel=9) as gz:
        gz.write(raw.getvalue())
    return out.getvalue()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True)
    parser.add_argument("--binary", required=True,
                        help="path to the staged executable")
    parser.add_argument("--member", required=True,
                        help="archive member name (roci or roci.exe)")
    parser.add_argument("--notice", default="data/NOTICE")
    parser.add_argument("--tag", help="release tag for timestamp derivation")
    args = parser.parse_args(argv)
    timestamp = stable_timestamp(args.tag)
    members = [
        (args.member, pathlib.Path(args.binary).read_bytes(), 0o755),
        ("data/NOTICE", pathlib.Path(args.notice).read_bytes(), 0o644),
    ]
    output = pathlib.Path(args.output)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(build_archive(members, timestamp))
    return 0


if __name__ == "__main__":
    sys.exit(main())
