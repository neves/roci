# 31: Eliminate redundant parity execution

**What to build:** Determine which duplicate replays can be removed without losing optimized-binary confidence or instrumented coverage.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Inventory executed cases, binary paths, profiles and instrumentation for the fast and coverage phases. Trace which checks require distinct artifacts before proposing a reduction.
2. Prototype the smallest change. Keep coverage on instrumented code, retain the full corpus and preserve a meaningful optimized execution check.

## Scope boundaries

Never substitute a noninstrumented binary for covered CLI execution.

## Acceptance criteria and verification

- [ ] Compare before and after case identities, assertion outcomes, timings and uncovered regions, functions and lines. Verify no unexpected test was skipped.
- [ ] Inject a parity mismatch and a coverage omission independently. Both gates must still fail. Retain existing execution and record evidence if equivalence cannot be proven.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
