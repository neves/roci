# 70: Measure build reproducibility

**What to build:** Determine whether independent builds produce identical binaries and archives and locate the earliest source of differences.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Release engineering · P2

## Implementation approach

1. Build the same clean revision twice in separate absolute paths with fresh target directories. Record toolchain, linker, target, environment, dependency lock and relevant timestamps.
2. Compare executable digests first, then extracted members, tar metadata and compression headers. Separate build differences from packaging differences and retain concise evidence.

## Scope boundaries

Do not change compiler or archive settings during the baseline measurement.

## Acceptance criteria and verification

- [ ] Repeat one target under controlled conditions and record all digests. Verify the comparison detects a deliberately altered member and a timestamp-only change separately.
- [ ] Document which differences remain unexplained and provide repeatable instructions. Confirm the experiment leaves tracked sources and normal release output untouched.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
