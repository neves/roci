# 49: Track release executable size

**What to build:** Report shipped executable size separately from compressed archive size for every supported release target.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Read each staged archive in isolated storage. Identify the expected platform executable, record its byte count and digest and measure the original archive separately.
2. Associate measurements with target triple, version, revision, stripping policy and release profile. Preserve per-target rows when aggregating matrix results.

## Scope boundaries

Do not rebuild or alter distributed artifacts during measurement.

## Acceptance criteria and verification

- [x] Compare reported bytes against the extracted executable on a representative target and validate Windows naming and Linux architecture distinctions.
- [x] Reject missing or ambiguous executables and incomplete archives. Report absent platform artifacts explicitly without manufacturing a zero value.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `performance.py binary-size`: reads staged roci-<platform>.tar.gz
archives in isolated storage without rebuilding/altering, reports
executable bytes+sha256 separately from archive bytes+sha256 per release
matrix target (7 rows preserved), with triple, version, revision,
strip=true, release profile. Exactly-one-executable validation, Windows
roci.exe naming, Linux arch/musl distinctions; missing/ambiguous/
incomplete rejected; absent platforms reported absent, never zero.
Docs/performance.md table added.

Verification:
- python3 -m unittest test_performance: 25 tests OK incl. windows/linux
  naming, wrong name, ambiguous, missing, truncated archive, absent.
- Real v0.0.1 release downloaded via gh to target/release-archives;
  sha256sum -c SHA256SUMS all OK. Measured: linux-x64 exe 18,108,664 /
  archive 9,144,246; linux-arm64 17,479,160/9,018,669; darwin-x64
  17,640,176/9,034,217; darwin-arm64 17,228,080/8,951,257; windows-x64
  17,447,936/8,933,200; both musl absent (not in v0.0.1).
- Extracted linux-x64 executable on disk: 18,108,664 bytes, sha256
  matches reported executable digest.
Limitations: v0.0.1 predates current matrix (musl absent); local
release exe at d191b0f is 19,645,624 bytes for comparison; no Rust changed.
