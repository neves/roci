# 54: Detect significant performance regressions

**What to build:** Warn when measured performance deteriorates beyond expected variation and show what evidence supports the warning.

**Blocked by:** [53 — Store historical performance results](53-performance-history.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Select comparable historical samples, require sufficient observations and use configurable absolute and relative tolerances with a documented measure of spread. Account for higher-is-better throughput.
2. Start with startup history and register other available metrics incrementally. Report baseline, candidate, sample sizes, uncertainty and reason for each classification.

## Scope boundaries

Do not create blocking performance gates until the team reviews measured false positives.

## Acceptance criteria and verification

- [ ] Test stable, noisy, improved and consistently worse datasets for latency and throughput. Verify a single outlier cannot masquerade as a sustained regression.
- [ ] Return insufficient evidence for new environments or too few samples. Publish warnings without failing ordinary CI during calibration.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
