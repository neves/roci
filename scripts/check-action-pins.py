#!/usr/bin/env python3
"""Verify external GitHub Action references are pinned to full commit SHAs.

Usage: check-action-pins.py <workflow.yml> [...]
Local reusable-workflow references (./...) are allowed. Every external
`uses:` must be owner/repo[/path]@<40-hex-sha> with a trailing version
comment, e.g. `uses: actions/checkout@11d5960... # v4`.
"""
import re, sys, pathlib
USES = re.compile(r'^\s*-?\s*uses:\s*(\S+)\s*(?:#\s*(\S+))?\s*$')
SHA = re.compile(r'^[0-9a-f]{40}$')
def check(path):
    errors = []
    for n, line in enumerate(pathlib.Path(path).read_text().splitlines(), 1):
        m = USES.match(line)
        if not m:
            continue
        ref, comment = m.groups()
        if ref.startswith('./'):
            continue
        if '@' not in ref:
            errors.append(f"{path}:{n}: unpinned action reference {ref!r}")
            continue
        _, _, rev = ref.rpartition('@')
        if not SHA.match(rev):
            errors.append(f"{path}:{n}: {ref} is not a full 40-char commit SHA")
        if not comment:
            errors.append(f"{path}:{n}: {ref} lacks a version comment")
    return errors
def main(argv):
    if not argv:
        print(__doc__); return 2
    errors = [e for p in argv for e in check(p)]
    for e in errors:
        print(e, file=sys.stderr)
    if errors:
        return 1
    print(f"action pins OK: {', '.join(argv)}")
    return 0
if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
