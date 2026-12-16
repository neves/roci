# 100: Introduce a unified agent verification command

**What to build:** Give contributors one mise run verify command that reports the actual outcome of required architecture, dependency, fixture, documentation, test, parity and coverage checks.

**Blocked by:** [10 — Add full local CI task](10-local-ci.md), [58 — Integrate dependency governance into CI](58-dependency-ci.md), [81 — Enforce workspace dependency boundaries](81-workspace-boundaries.md), [82 — Validate agent documentation references](82-agent-doc-references.md), [83 — Enforce mandatory test execution in CI](83-required-tests.md), [84 — Protect golden fixture integrity](84-golden-integrity.md), [85 — Validate generated operation and fixture consistency](85-generated-pairs.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Compose existing entry points and the new checks using a shared execution plan. Reuse the local CI task for formatting, linting, builds, replay and coverage. Keep network preparation separate, pass only approved settings into isolation and avoid running the same full suite twice.
2. Print each check’s outcome and a focused way to reproduce a failure. Distinguish passed, failed, missing prerequisites, skipped and explicitly inapplicable checks. Preserve failure status and provide a direct alternative for contributors without mise.

## Scope boundaries

Keep optional research tools, advisory comment checks and live agent evaluations outside required gates. Defer change-based test selection to a separate improvement. A missing required check must never count as success.

## Acceptance criteria and verification

- [ ] Run on a prepared checkout and reconcile every required result with direct execution, including the actual manifest count, token exercise and coverage totals. Verify the normal replay stays Python-free when independent recapture is inapplicable.
- [ ] Inject a forbidden dependency, a mismatched golden and a missing required test separately. Require an actionable stage failure and nonzero final status in each run.
- [ ] Simulate unavailable prerequisites and failed namespace creation. Confirm checks cannot silently fall back to unrestricted execution. Verify no redundant full replay is added and CI remains usable directly.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
