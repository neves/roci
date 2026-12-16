# 27: Measure dependency-cache effectiveness

**What to build:** Quantify whether Rust cache restoration saves time on Linux, macOS and Windows after transfer and cleanup costs.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Pair comparable cold and warm attempts at the same revision. Confirm actual hits from action logs and record platform, key, archive size and toolchain.
2. Measure restoration, compilation, test execution and post-job saving separately. Compare net job duration after excluding queue delay.

## Scope boundaries

Do not change cache keys or share compiled objects across platforms.

## Acceptance criteria and verification

- [ ] Provide one comparable pair per available platform. Identify partial restores and runner-image changes rather than pooling them with exact hits.
- [ ] Reconcile measured savings with total job time and record variability or insufficient evidence. Verify no production caches were evicted for the experiment.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
