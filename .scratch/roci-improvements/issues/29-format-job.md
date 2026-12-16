# 29: Separate formatting checks

**What to build:** Give contributors a quick formatting result without waiting for release compilation or coverage.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Move workspace formatting into an independently scheduled check with only the required checkout and rustfmt setup. Preserve local full CI formatting behavior.
2. Retain existing workflow triggers, cancellation groups and read permissions. Keep formatting failures visible in the overall workflow result.

## Scope boundaries

Do not split Clippy or coverage as part of the formatting change.

## Acceptance criteria and verification

- [ ] Run a clean revision and an isolated formatting defect in a member crate. Verify the failing output identifies the source without compiling dependencies.
- [ ] Compare time to first formatting result with the baseline and verify unrelated jobs and local CI retain their checks.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
