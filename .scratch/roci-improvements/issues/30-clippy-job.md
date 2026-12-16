# 30: Evaluate independent Clippy execution

**What to build:** Determine whether an independent Clippy result improves feedback enough to justify extra compilation and runner use.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Compare sequential and parallel layouts on the same revision with matching cache states. Keep locked workspace selection, all targets, warnings-as-errors and isolation identical.
2. Record time to lint result, full workflow duration, extra dependency builds and total runner minutes. Preserve the direct local CI entry point in either layout.

## Scope boundaries

Do not trade reduced lint scope for a faster result.

## Acceptance criteria and verification

- [ ] Use a warning in a member test target and confirm both layouts fail with the same diagnostic. Verify successful runs cover the same packages.
- [ ] Document a decision using repeated measurements. Land the split only if beneficial and leave the original layout intact otherwise.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
