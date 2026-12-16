# 90: Introduce property-based testing infrastructure

**What to build:** Give Rust contributors a repeatable way to generate inputs, shrink failures and replay a single counterexample, demonstrated on a real engine property.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Introduce a development-only property testing dependency with bounded CI settings. Start with a pure engine behavior such as retry-budget boundaries using injected elapsed durations and an independently expressed expected decision.
2. Document how to reproduce the seed, replay a minimized example and promote a meaningful regression into a stable unit test. Keep generated failure state in disposable storage and ensure isolated CI can run after dependency preparation.

## Scope boundaries

Avoid a new production dependency or a generic framework shared by every crate. Keep the pilot independent of the proposed retry policy refactor.

## Acceptance criteria and verification

- [ ] Run the pilot with a fixed seed and demonstrate the same cases and results on a second run. Cover the last permitted attempt and elapsed-time cutoff.
- [ ] Introduce a temporary off-by-one defect, shrink the counterexample and reproduce it in a fresh process. Remove the defect and rerun the minimized case.
- [ ] Verify normal release dependency selection is unchanged and the new tests run under offline workspace coverage. Record case limits and execution cost.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
