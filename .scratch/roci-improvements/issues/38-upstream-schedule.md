# 38: Schedule upstream release detection

**What to build:** Run the version detector periodically and on demand so maintainers can see new candidates without repetitive notifications.

**Blocked by:** [37 — Detect available upstream versions](37-upstream-detection.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Create a read-only workflow with scheduled and manual triggers, bounded execution and a summary. Persist the last successfully reported candidate identity separately from accepted pins.
2. Use that identity to suppress duplicate notices, keep detector errors visible and allow a manual retry. Document how a maintainer can inspect the latest output.

## Scope boundaries

Do not open proposals or modify the active reference from the detector.

## Acceptance criteria and verification

- [ ] Run with recorded unchanged, newer and repeated candidate metadata. Observe a single new-candidate indication across identical successful attempts.
- [ ] Simulate failed discovery and missing history. Confirm failure never advances the last successful candidate and no repository write is required.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
