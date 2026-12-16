# 10: Add full local CI task

**What to build:** Give contributors one mise run ci entry point that executes the repository’s Linux verification pipeline with its existing isolation guarantees.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Create a fresh user and network namespace, bring up loopback, then invoke the existing CI entry point directly. It performs its own isolation self-test and wraps the remaining phases.
2. Keep Cargo tool paths and the supported SoftHSM override usable. Let the existing scripts own profile selection, coverage flags and failure propagation.

## Scope boundaries

Do not duplicate the CI pipeline in mise or silently install dependencies.

## Acceptance criteria and verification

- [x] Compare the actual stages and outcomes with direct CI at the same revision. Record formatting, lint, release, fast replay and coverage evidence including token-test execution.
- [x] Confirm a failing phase returns nonzero and missing namespace support prevents execution. Verify the original OCI configuration is never read.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.ci]`: fresh user+network namespace, loopback up, then
scripts/ci.sh directly (its own isolation self-test and offline wrapper
own the phases). Cargo paths and ROCI_TEST_SOFTHSM pass through; no
pipeline duplication, no silent installs.

Verified at 812ffe6 + this change:
- `mise run ci`: exit 0 in 9m39s — fmt, clippy, release build, fast
  parity+iam_smoke (9397 pinned leaves), coverage TOTAL 100.00%
  (16831 regions / 1503 functions / 14291 lines, 0 missed), token tests
  executed with SoftHSM override.
- Formatting defect in disposable worktree: exit 1 at fmt phase.
- Simulated missing namespace: exit 1, nothing compiled.
- Original OCI config protection is inherited from scripts/offline.sh,
  which fails the run if $HOME/.oci is touched; full run passed.
