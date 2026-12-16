# 33: Optimize platform smoke checks

**What to build:** Reduce repeated build and linking work on Windows and macOS while retaining every platform-specific assertion.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Inventory the exact startup, download, session storage and permission tests currently executed. Capture target names, profile and elapsed compilation time.
2. Prototype reusing built test executables or consolidating compatible invocations. Preserve platform filters, offline operation and release-profile semantics.

## Scope boundaries

Leave Linux coverage and release packaging unchanged.

## Acceptance criteria and verification

- [ ] Compare executed test identities and counts on both platforms, including the separate session package. Confirm a missing exact match cannot pass as zero tests.
- [ ] Measure cold and warm elapsed times and runner costs. Adopt the change only if it preserves diagnostics and provides measurable benefit.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
