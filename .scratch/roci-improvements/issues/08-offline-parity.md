# 08: Add full offline parity task

**What to build:** Run the complete recorded compatibility manifest with mise run parity and see the same summary as the CI replay.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Bring up only loopback in a fresh Linux namespace and invoke the existing offline wrapper. Select the exact manifest_status test in the locked fast-profile parity target with output visible.
2. Keep temporary credentials, configuration tracing and offline Cargo settings intact. Document dependency preparation and ensure task resolution works from nested directories.

## Scope boundaries

Do not require Python or install the reference CLI for recorded replay.

## Acceptance criteria and verification

- [x] Compare case counts, leaf classifications and exit status with direct isolated replay at the same revision. Confirm the intended test actually executed.
- [x] Verify a mismatched fixture fails in a disposable copy. Simulate missing namespace support and confirm the task refuses to run outside isolation.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.parity]`: loopback-only namespace + scripts/offline.sh +
`cargo test --locked --profile fast --test parity manifest_status --
--exact --nocapture`. No Python/reference needed for recorded replay;
task resolves from nested directories.

Verified at 4f4ea6d + this change:
- `mise run parity`: exit 0, manifest_status executed (85.45s),
  9397 pinned leaves, 149 without a manifest entry, 210 PASS lines.
- Direct isolated replay at same revision: identical counts and exit 0.
- Corrupted manifest entry in disposable worktree: exit 101,
  manifest_status FAILED.
- Simulated missing namespace: exit 1, test never started.
