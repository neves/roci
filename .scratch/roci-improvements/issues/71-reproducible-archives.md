# 71: Make release archives reproducible

**What to build:** Produce byte-identical archives from identical staged inputs on the supported packaging environments.

**Blocked by:** [70 — Measure build reproducibility](70-reproducibility.md)

**Status:** ready-for-agent

**Type:** Release engineering

**Workstream:** Release engineering · P2

## Implementation approach

1. Use the findings from 70 to normalize entry order, ownership, timestamps, permissions and compression metadata where necessary. Derive a stable timestamp from reviewed release metadata.
2. Preserve archive naming, executable mode, required notice and platform-specific member names. Ensure the chosen tooling works on supported runners.

## Scope boundaries

Do not claim full build reproducibility when only the packaging layer is deterministic.

## Acceptance criteria and verification

- [ ] Package the same inputs in two directories at different times. Compare archive digests, then extract and run the executable to verify contents and mode.
- [ ] Change one input and verify the digest changes. Report any inherited binary nondeterminism separately from archive reproducibility.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
