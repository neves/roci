#!/usr/bin/env python3
"""Compare two build outputs and classify any differences.

Used by the reproducibility measurement (ticket 70) and archive
verification (ticket 71): given two files -- executables or .tar.gz
release archives -- report digests and, for archives, whether member
contents, member metadata (order, mode, owner, timestamp) or only the
gzip container differ.  A timestamp-only change is reported separately
from a content change so packaging nondeterminism is not confused with
compiler nondeterminism.
"""

import argparse
import gzip
import hashlib
import io
import json
import pathlib
import sys
import tarfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def archive_members(data):
    members = []
    with tarfile.open(fileobj=io.BytesIO(gzip.decompress(data))) as tar:
        for member in tar.getmembers():
            content = tar.extractfile(member).read() if member.isfile() else b""
            members.append({
                "name": member.name,
                "size": member.size,
                "mode": oct(member.mode),
                "uid": member.uid,
                "gid": member.gid,
                "uname": member.uname,
                "gname": member.gname,
                "mtime": member.mtime,
                "sha256": digest(content),
            })
    return members


def compare(left_path, right_path):
    left = pathlib.Path(left_path).read_bytes()
    right = pathlib.Path(right_path).read_bytes()
    report = {
        "left": {"path": str(left_path), "sha256": digest(left),
                 "size": len(left)},
        "right": {"path": str(right_path), "sha256": digest(right),
                  "size": len(right)},
        "identical": left == right,
        "classification": "identical" if left == right else "content",
    }
    if left == right:
        return report
    try:
        left_members = archive_members(left)
        right_members = archive_members(right)
    except Exception:
        return report
    report["members"] = {"left": left_members, "right": right_members}
    left_by_name = {m["name"]: m for m in left_members}
    right_by_name = {m["name"]: m for m in right_members}
    if [m["name"] for m in left_members] != [m["name"] for m in right_members]:
        report["classification"] = "member-set-or-order"
    elif any(left_by_name[name]["sha256"] != right_by_name[name]["sha256"]
             for name in left_by_name):
        report["classification"] = "member-content"
    elif any({k: v for k, v in left_by_name[name].items() if k != "mtime"}
             != {k: v for k, v in right_by_name[name].items() if k != "mtime"}
             for name in left_by_name):
        report["classification"] = "member-metadata"
    elif any(left_by_name[name]["mtime"] != right_by_name[name]["mtime"]
             for name in left_by_name):
        report["classification"] = "timestamp-only"
    else:
        # Same members and metadata: only the gzip container differs
        # (header timestamp/name or compression stream).
        report["classification"] = "gzip-container"
    return report


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("left")
    parser.add_argument("right")
    args = parser.parse_args(argv)
    report = compare(args.left, args.right)
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0 if report["identical"] else 1


if __name__ == "__main__":
    sys.exit(main())
