# 70: Measure build reproducibility

**What to build:** Determine whether independent builds produce identical binaries and archives and locate the earliest source of differences.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Release engineering · P2

## Implementation approach

1. Build the same clean revision twice in separate absolute paths with fresh target directories. Record toolchain, linker, target, environment, dependency lock and relevant timestamps.
2. Compare executable digests first, then extracted members, tar metadata and compression headers. Separate build differences from packaging differences and retain concise evidence.

## Scope boundaries

Do not change compiler or archive settings during the baseline measurement.

## Acceptance criteria and verification

- [x] Repeat one target under controlled conditions and record all digests. Verify the comparison detects a deliberately altered member and a timestamp-only change separately.
- [x] Document which differences remain unexplained and provide repeatable instructions. Confirm the experiment leaves tracked sources and normal release output untouched.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Measured, no settings changed. Two clean release builds of d562401 in
separate absolute paths (detached worktrees target/repro-a/-b, fresh
target dirs), rustc/cargo 1.100.1 LLVM 23.1.5, x86_64-unknown-linux-gnu,
cc 13.3.0, Cargo.lock sha256 3dcd36a1..., builds 3m13s/3m17s.
Executable: byte-identical, 19,663,232 bytes, sha256
7aecb6f797c774cedc1262ef65dd8fb546f05f039590623aafabcca92fc8ea1c both.
Archive via then-current `tar -czf`: digests differ
(737ff323... vs e30479c7...), classified timestamp-only by new
scripts/reproducibility.py (member contents/order/mode/owner equal,
mtimes + gzip header differ; owner/mode are environment-inherited and
would differ across runners). Evidence, repeat instructions and
unexplained-difference notes in docs/reproducibility.md.

Verification:
- scripts/reproducibility.py on both binaries: identical, exit 0;
  on both archives: timestamp-only, exit 1.
- `python3 -m unittest discover -s scripts -p test_reproducibility.py`:
  5 tests OK (identical, deliberately altered member = member-content,
  timestamp-only separate, metadata/order/gzip-container, plain files);
  wired into scripts/ci.sh.
- Worktrees/archives removed; git status shows only ticket files,
  tracked sources and normal release output untouched.

Limitations: one target/host/toolchain; musl/macOS/Windows and other
toolchains unmeasured. Packaging normalization is ticket 71.
