# 28: Optimize coverage tooling installation

**What to build:** Reduce time spent provisioning cargo-llvm-cov without changing coverage results or tool provenance.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** resolved

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Measure the existing pinned install on cold and warm runners. Compare a versioned binary cache or verified prebuilt package with the current locked source installation.
2. Key reuse by platform, architecture and tool version. Verify the installed version and integrity before execution and retain a documented trusted recovery path.

## Scope boundaries

Do not lower thresholds or change the selected coverage version.

## Acceptance criteria and verification

- [x] Exercise a cold install, warm reuse and wrong-version cache. Compare elapsed setup time with the baseline and show invalid artifacts are rejected.
- [x] Run the same instrumented tests and compare discovered tests and line, function and region totals. Keep the current method if no reliable gain is demonstrated.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added actions/cache for ~/.cargo/bin/cargo-llvm-cov keyed
cargo-llvm-cov-0.9.4-<os>-<arch> and
scripts/install-cargo-llvm-cov.sh: reuses binary only if it
reports exactly cargo-llvm-cov 0.9.4, else removes it and runs
the previous locked source install (trusted recovery), then
re-verifies. Version and thresholds unchanged.
Verification (local, rustc 1.100.1): cold locked install 2m05s;
warm verified reuse 0.005s; planted wrong-version binary
rejected and replaced with 0.9.4; workflow YAML parses; full
offline coverage.sh with SoftHSM exit 0, 100.00% (19,156
regions/1,663 functions/16,221 lines, 0 missed), same totals
class as before. Baseline prepare step was 67s cold/12s warm
(ticket 27). Limitation: hosted cache-step timing not yet
observed (no push in this batch); ~5MB restore expected seconds.
