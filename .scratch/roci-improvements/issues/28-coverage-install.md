# 28: Optimize coverage tooling installation

**What to build:** Reduce time spent provisioning cargo-llvm-cov without changing coverage results or tool provenance.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Measure the existing pinned install on cold and warm runners. Compare a versioned binary cache or verified prebuilt package with the current locked source installation.
2. Key reuse by platform, architecture and tool version. Verify the installed version and integrity before execution and retain a documented trusted recovery path.

## Scope boundaries

Do not lower thresholds or change the selected coverage version.

## Acceptance criteria and verification

- [ ] Exercise a cold install, warm reuse and wrong-version cache. Compare elapsed setup time with the baseline and show invalid artifacts are rejected.
- [ ] Run the same instrumented tests and compare discovered tests and line, function and region totals. Keep the current method if no reliable gain is demonstrated.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
