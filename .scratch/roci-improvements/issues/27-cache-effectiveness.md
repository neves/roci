# 27: Measure dependency-cache effectiveness

**What to build:** Quantify whether Rust cache restoration saves time on Linux, macOS and Windows after transfer and cleanup costs.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** resolved

**Type:** Benchmark

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Pair comparable cold and warm attempts at the same revision. Confirm actual hits from action logs and record platform, key, archive size and toolchain.
2. Measure restoration, compilation, test execution and post-job saving separately. Compare net job duration after excluding queue delay.

## Scope boundaries

Do not change cache keys or share compiled objects across platforms.

## Acceptance criteria and verification

- [x] Provide one comparable pair per available platform. Identify partial restores and runner-image changes rather than pooling them with exact hits.
- [x] Reconcile measured savings with total job time and record variability or insufficient evidence. Verify no production caches were evicted for the experiment.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Evidence in docs/ci-performance.md; no cache keys changed.
Controlled pair run 49679442578 at 980fcf7: attempt 1 cold
("No cache found" all jobs, log-confirmed) vs attempt 2 exact
cache hits on keys attempt 1 saved. Net job savings excluding
queue: linux 486s->305s (-181s, archive 383MB, restore 4s, save
11s), macos-15 146s->102s (-44s, 160MB), windows-2022
250s->153s (-97s, 181MB). Linux saving splits tool preparation
67s->12s and verify/coverage 400s->284s; smoke savings are the
first release build. Later exact hits (49781292253) confirm, no
partial restores observed; keys are per job/OS/arch/lockfile so
nothing is shared across platforms. Caches API: ~1.45GB total,
no eviction pressure; no production caches touched (read-only
history). Limitations: one controlled pair, runner variance
included; magnitude corroborated by ticket 26 era medians.
