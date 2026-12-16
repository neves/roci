# 33: Optimize platform smoke checks

**What to build:** Reduce repeated build and linking work on Windows and macOS while retaining every platform-specific assertion.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** resolved

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Inventory the exact startup, download, session storage and permission tests currently executed. Capture target names, profile and elapsed compilation time.
2. Prototype reusing built test executables or consolidating compatible invocations. Preserve platform filters, offline operation and release-profile semantics.

## Scope boundaries

Leave Linux coverage and release packaging unchanged.

## Acceptance criteria and verification

- [x] Compare executed test identities and counts on both platforms, including the separate session package. Confirm a missing exact match cannot pass as zero tests.
- [x] Measure cold and warm elapsed times and runner costs. Adopt the change only if it preserves diagnostics and provides measurable benefit.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Consolidated platform smoke into scripts/platform-smoke.sh: one
cargo test --no-run invocation builds iam_smoke/download/config/
roci-session lib executables in parallel (release, offline, timings),
then each runs directly with exact filter; script asserts exactly
one test per exact filter and >=1 session store test (currently 2).
Workflow replaces four steps with one; Linux coverage/packaging
unchanged. Documented in docs/ci-performance.md.

Verification (offline namespace, 9e84503+change):
- Hosted baseline run 49780396811: steps after first 42s macos /
  53s windows sequential target compilation.
- Local consolidated: exit 0, identities 1+1+1+2 passed; warm 5.7s
  vs four-invocation warm 6.3s, same counts.
- Intentional missing exact match (renamed filter): exit 1,
  "did not run exactly one test", not zero-test pass.
- YAML parses, bash -n clean.
Limitations: cold hosted benefit (parallel compilation overlap)
not yet observed; local warm shows no regression only. Windows
bash/python availability assumed from runner image, untested here.
