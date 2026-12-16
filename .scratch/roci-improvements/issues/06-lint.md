# 06: Add formatting and lint tasks

**What to build:** Give contributors separate commands to format Rust, check formatting without edits and run the same Clippy policy as CI.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Expose workspace-wide formatter write and check modes separately. Run locked workspace Clippy across all targets with warnings denied.
2. Name each task clearly in the mise listing. Propagate the first failure and leave diagnostics visible with the affected package and source location.

## Scope boundaries

Do not weaken existing lint rules or reformat unrelated sources.

## Acceptance criteria and verification

- [x] In a disposable checkout introduce a formatting defect. Check mode must fail without writing, format mode must repair it and the second check must pass.
- [x] Introduce a warning in a non-root test target. Require the lint task to fail, then show it passes after removing the warning.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.fmt]` (cargo fmt --all), `[tasks.fmt-check]`
(cargo fmt --all -- --check) and `[tasks.lint]`
(cargo clippy --locked --workspace --all-targets -- -D warnings, the CI
policy). No lint rules changed, no sources reformatted.

Verified at 9382711 + this change in a disposable worktree:
- Formatting defect: fmt-check exit 1 with diff, file unwritten; fmt
  exit 0 repaired it; second fmt-check exit 0.
- Warning in a non-root test target (crates/database/tests): lint exit
  101 with package/location diagnostics; after removal lint exit 0.
- `mise tasks ls` names/describes all three tasks.
