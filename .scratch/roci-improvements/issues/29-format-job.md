# 29: Separate formatting checks

**What to build:** Give contributors a quick formatting result without waiting for release compilation or coverage.

**Blocked by:** [26 — Establish CI timing baselines](26-ci-baseline.md)

**Status:** resolved

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Move workspace formatting into an independently scheduled check with only the required checkout and rustfmt setup. Preserve local full CI formatting behavior.
2. Retain existing workflow triggers, cancellation groups and read permissions. Keep formatting failures visible in the overall workflow result.

## Scope boundaries

Do not split Clippy or coverage as part of the formatting change.

## Acceptance criteria and verification

- [x] Run a clean revision and an isolated formatting defect in a member crate. Verify the failing output identifies the source without compiling dependencies.
- [x] Compare time to first formatting result with the baseline and verify unrelated jobs and local CI retain their checks.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added independent format job to check.yml: checkout, rustfmt
component, cargo fmt --all --check. Triggers, concurrency
cancellation, and contents:read permissions retained (verified by
parsing YAML: jobs format/linux/platform-smoke). Linux job and
local ci.sh keep formatting; Clippy/coverage not split.
Verification: clean tree cargo fmt --all --check exit 0 in 1.7s;
disposable worktree with formatting defect in
crates/compute/src/lib.rs: exit 1 in 0.8s, diff identifies the
file/line, no target/ created (no dependency compilation).
Time-to-first-result: previously after linux queue+cache+prepare
(medians ~43s before ci.sh starts, ticket 26); now checkout+
rustfmt+~2s. Limitation: hosted format-job timing not observed
yet; estimate from step medians, not a hosted measurement.
