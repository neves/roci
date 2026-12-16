# 30: Evaluate independent Clippy execution

**What to build:** Determine whether an independent Clippy result improves feedback enough to justify extra compilation and runner use.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** resolved

**Type:** Benchmark

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Compare sequential and parallel layouts on the same revision with matching cache states. Keep locked workspace selection, all targets, warnings-as-errors and isolation identical.
2. Record time to lint result, full workflow duration, extra dependency builds and total runner minutes. Preserve the direct local CI entry point in either layout.

## Scope boundaries

Do not trade reduced lint scope for a faster result.

## Acceptance criteria and verification

- [x] Use a warning in a member test target and confirm both layouts fail with the same diagnostic. Verify successful runs cover the same packages.
- [x] Document a decision using repeated measurements. Land the split only if beneficial and leave the original layout intact otherwise.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Decision: retain sequential Clippy in linux job; no workflow
change. Evidence in docs/ci-performance.md. Local measurements
(rustc 1.100.1, locked, workspace, all targets, -D warnings):
warm clippy 8.8s, fresh-target 69.4s. Hosted time-to-lint from
ticket 26 medians ~60-80s (Clippy is second in ci.sh); split
saves at most ~24s preparation step, costs extra runner job
~2-3 runner-minutes with duplicate dependency checking.
Verification: planted warning in crates/database/tests in
disposable worktree fails identical command exit 101 with
unused-variable/always-true diagnostics; successful runs cover
same workspace packages; local ci.sh unchanged. Limitation:
hosted split layout not run (would need a push); estimate from
step medians + local compile timings, repeated warm/fresh once
each on a shared-CPU VM.
