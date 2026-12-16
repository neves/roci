# 26: Establish CI timing baselines

**What to build:** Identify what determines developer wait time and runner consumption on the current workflow before changing job boundaries.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Collect recent successful runs from a consistent workflow revision. Store attempt IDs, platform, runner image, start and completion times, step durations and cache state.
2. Separate queue delay from job execution and parallel wall time from summed runner minutes. Label cold, warm and unknown cache states separately and report sample counts and spread.

## Scope boundaries

Limit this ticket to observation and analysis.

## Acceptance criteria and verification

- [ ] Reconcile a representative run with its workflow timestamps. Include an overlapping-job example and a delayed runner to test critical-path accounting.
- [ ] Show that cancelled attempts, missing steps and retries cannot silently distort medians. Save sanitized inputs and a repeatable calculation.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
