# 32: Publish Cargo build timing artifacts

**What to build:** Let contributors download a Cargo timing report for a representative build and identify slow crates without rerunning the workflow.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Capture timing output from an existing CI build. Associate each report with revision, attempt, runner platform, Cargo version and build profile.
2. Collect only the new timing artifacts for this attempt, using distinct names across matrix jobs and a bounded retention policy.

## Scope boundaries

Do not perform a second build solely to generate a report.

## Acceptance criteria and verification

- [x] Download a successful report and identify workspace units and the final binary where built. Reconcile the report with the job’s build step.
- [x] Run a failed or fully cached build. Ensure stale reports are never attributed to it and the artifact step cannot hide the original exit status.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Cargo timing artifacts from existing builds: ci.sh release build and
first platform-smoke test use --timings (no second build). Jobs clear
target/cargo-timings first, write metadata.txt (revision, attempt,
runner, cargo version, profile), upload distinct
cargo-timings-<job>-<runner>-<sha>-<attempt> artifacts, 14-day
retention, always(), if-no-files-found: ignore. Documented in
docs/ci-performance.md. YAML parses.

Verification (offline namespace, 22d4be1+change):
- Warm release build: timing report saved, final roci unit present.
- Fresh disposable target, roci-compute release: report lists
  roci-compute/roci-cli-engine/roci-oci-core units (1m45s build).
- Intentional failure (compile_error in disposable worktree, stale
  report planted then cleared by the job step): build exit 101, only
  that attempt's report exists; upload ignore-mode cannot mask status.
Limitations: hosted artifact download not yet observed (no push in
this batch); warm/cached builds report only recompiled units.
