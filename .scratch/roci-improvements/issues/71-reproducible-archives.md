# 71: Make release archives reproducible

**What to build:** Produce byte-identical archives from identical staged inputs on the supported packaging environments.

**Blocked by:** [70 — Measure build reproducibility](70-reproducibility.md)

**Status:** resolved

**Type:** Release engineering

**Workstream:** Release engineering · P2

## Implementation approach

1. Use the findings from 70 to normalize entry order, ownership, timestamps, permissions and compression metadata where necessary. Derive a stable timestamp from reviewed release metadata.
2. Preserve archive naming, executable mode, required notice and platform-specific member names. Ensure the chosen tooling works on supported runners.

## Scope boundaries

Do not claim full build reproducibility when only the packaging layer is deterministic.

## Acceptance criteria and verification

- [x] Package the same inputs in two directories at different times. Compare archive digests, then extract and run the executable to verify contents and mode.
- [x] Change one input and verify the digest changes. Report any inherited binary nondeterminism separately from archive reproducibility.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented deterministic packaging: scripts/package_archive.py
(normalized entry order executable+data/NOTICE, uid/gid 0, empty
owner names, modes 0o755/0o644, USTAR, gzip level 9 with stable
mtime from SOURCE_DATE_EPOCH or release-tag commit time), wired into
scripts/package-release.sh for all platforms. Archive naming, member
names, notice and executable mode preserved; Python already required
on release runners. Documented in docs/reproducibility.md as
packaging determinism only, not full build reproducibility.

Verification at 025083d + this change:
- `python3 -m unittest discover -s scripts -p test_package_archive.py`:
  4 tests OK (identical across directories/times/umasks, normalized
  members, extracted executable runs with mode 0o755, changed input
  changes digest, timestamp derivation + invalid epoch rejected);
  wired into scripts/ci.sh.
- Real binary rehearsal: same release executable staged with mtimes
  2020 vs 2030 and modes 700 vs 755 packaged twice (tag v0.0.1
  timestamp) -> identical sha256 02a54f730a9b... both, reproducibility
  classifier "identical"; extracted roci mode 0o755, --version 0.0.1.
- scripts/verify_clean_install.py on the new archive: exit 0,
  signed loopback request verified, mode 0o755.
- bash -n scripts/package-release.sh clean; git diff --check clean.
  No Rust changed; inherited binary nondeterminism on unmeasured
  targets remains separate (ticket 70 measured linux-x64 identical).

Limitations: zlib version differences could change the gzip stream;
hosted runner packaging not exercised (nonpublishing rehearsal only).
