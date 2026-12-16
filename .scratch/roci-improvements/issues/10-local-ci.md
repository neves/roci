# 10: Add full local CI task

**What to build:** Give contributors one mise run ci entry point that executes the repository’s Linux verification pipeline with its existing isolation guarantees.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Create a fresh user and network namespace, bring up loopback, then invoke the existing CI entry point directly. It performs its own isolation self-test and wraps the remaining phases.
2. Keep Cargo tool paths and the supported SoftHSM override usable. Let the existing scripts own profile selection, coverage flags and failure propagation.

## Scope boundaries

Do not duplicate the CI pipeline in mise or silently install dependencies.

## Acceptance criteria and verification

- [ ] Compare the actual stages and outcomes with direct CI at the same revision. Record formatting, lint, release, fast replay and coverage evidence including token-test execution.
- [ ] Confirm a failing phase returns nonzero and missing namespace support prevents execution. Verify the original OCI configuration is never read.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
