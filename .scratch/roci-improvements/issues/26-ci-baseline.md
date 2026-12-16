# 26: Establish CI timing baselines

**What to build:** Identify what determines developer wait time and runner consumption on the current workflow before changing job boundaries.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Collect recent successful runs from a consistent workflow revision. Store attempt IDs, platform, runner image, start and completion times, step durations and cache state.
2. Separate queue delay from job execution and parallel wall time from summed runner minutes. Label cold, warm and unknown cache states separately and report sample counts and spread.

## Scope boundaries

Limit this ticket to observation and analysis.

## Acceptance criteria and verification

- [x] Reconcile a representative run with its workflow timestamps. Include an overlapping-job example and a delayed runner to test critical-path accounting.
- [x] Show that cancelled attempts, missing steps and retries cannot silently distort medians. Save sanitized inputs and a repeatable calculation.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Observation only; no workflow change. Added scripts/ci_timing.py
(collect via gh api, analyze), scripts/test_ci_timing.py,
sanitized inputs in ci-baseline-data.json (10 runs: identity and
timestamps only), and docs/ci-performance.md with the baseline.

Eligible: 7 successful first attempts (4 pre-rust-cache, 3 with
rust-cache). Wall median 528.5s (443-761) pre-cache vs 336s
(321-372) with cache; queue-to-first-job median 4s both eras;
runner minutes median 14.4 vs 10.5. Linux is the critical job in
every eligible run (median 516.5s -> 332s); dominant step "Verify
and measure coverage" 425s -> 274s, then tool preparation
84.5s -> 24s. Cache restore median 15s linux / 8s macos / 9s
windows. Delayed-runner example reconciled: run 49664913867
macos-15 started 606s after creation, wall 761s vs linux 624s.

Verification: python3 -m unittest test_ci_timing (3 tests:
overlapping jobs wall vs runner-minutes, delayed runner, and
cancelled/retry/missing-step exclusion) plus
test_compatibility_report, all pass; analyze output reconciles
with workflow timestamps for run 49781292253 (queue 4s, wall
336s). Excluded and listed: attempt 2 of 49679442578, failed
49798434616, cancelled 49779588647.
Limitations: small samples; eras differ in code as well as cache
state, so comparisons are indicative; cache hit/miss state per run
is not in job timestamps (ticket 27 uses logs); runner image
versions are not exposed by the jobs API beyond labels.
