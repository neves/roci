# 31: Eliminate redundant parity execution

**What to build:** Determine which duplicate replays can be removed without losing optimized-binary confidence or instrumented coverage.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** resolved

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Inventory executed cases, binary paths, profiles and instrumentation for the fast and coverage phases. Trace which checks require distinct artifacts before proposing a reduction.
2. Prototype the smallest change. Keep coverage on instrumented code, retain the full corpus and preserve a meaningful optimized execution check.

## Scope boundaries

Never substitute a noninstrumented binary for covered CLI execution.

## Acceptance criteria and verification

- [x] Compare before and after case identities, assertion outcomes, timings and uncovered regions, functions and lines. Verify no unexpected test was skipped.
- [x] Inject a parity mismatch and a coverage omission independently. Both gates must still fail. Retain existing execution and record evidence if equivalence cannot be proven.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Removed duplicate full-corpus parity execution from scripts/ci.sh.
Inventory: fast parity+iam_smoke (optimized, report) then coverage
--workspace (instrumented, all tests incl. same corpus/assertions);
release build compiles only. Now: fmt/clippy/release build, fast
iam_smoke as optimized signed-request check, coverage replay writes
compatibility report, rendering preserves coverage status. Documented
in docs/ci-performance.md.

Verification (offline namespace, SoftHSM, cad9c2b+change):
- Before: fast parity+iam_smoke warm 97.5s, 9575/9575 cases, report
  9247 verified/148 missing/9397 pinned.
- After: full scripts/ci.sh exit 0, 10m07s, coverage 100.00%
  (19156/1663/16221, 0 missed); coverage-generated report entries
  identical to fast-generated; compatibility.md/summary.json rendered.
- Intentional parity mismatch (corrupted case stdout, disposable
  worktree): manifest_status under llvm-cov FAILED exit 101 naming
  compute-instance-list-vnics-all-limit-zero.
- Intentional coverage omission (uncovered fn in roci-compute):
  zero-uncovered report gate exit 1.
Limitations: hosted-runner saving (~95s local replay removed) not yet
observed; optimized full-corpus execution no longer runs in CI —
optimized confidence is iam_smoke + release compile, by design.
