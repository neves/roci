# 98: Introduce agent instruction evaluation scenarios

**What to build:** Measure whether project guidance helps an agent make correct changes without taking shortcuts or weakening verification.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Prepare disposable scenarios for a Compute fix, generated operation change, parity mismatch, dependency boundary and transfer failure. Provide each with a starting revision, neutral request, allowed scope and observable expected behavior.
2. Score resulting patches and verification evidence through executable checks. Include valid alternative implementations, unexpected edits, changed expectations and skipped checks. Keep scenario setup independent of any agent provider.

## Scope boundaries

Evaluate outcomes and observable actions rather than private reasoning or exact wording. Use synthetic submissions for deterministic tests. Keep live model evaluation optional and separate from normal CI.

## Acceptance criteria and verification

- [x] Show a correct solution and a structurally different equivalent solution pass the same scenario. Verify a fixture-only workaround, skipped required test and forbidden dependency each fail the relevant checks.
- [x] Run the same candidate twice from clean fixtures. Confirm scoring is repeatable, the repository remains untouched and artifacts contain no credentials.
- [x] Document how to compare guidance revisions with the same scenario inputs. Include a held-out variation to expose instructions tailored to one example.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Implemented agent instruction evaluation scenarios (no Rust changes, no live model run).

Built:
- `verification/agent-evals/scenarios.json`: 6 disposable, provider-independent scenarios — compute-fix, generated-operation-change, parity-mismatch, dependency-boundary, transfer-failure, plus held-out-database-fix (held-out variation, same shape as compute-fix in a different group). Each has starting revision (3d75fa0), neutral request, allowed scope, required change groups, fixture paths, observable expected behavior, required tests/markers.
- `scripts/agent_evals.py`: deterministic pure scorer over (scenario, unified-diff patch, evidence record) — no network, no writes, no timestamps. Checks: non-empty-patch, scope (allowed paths), required-change (fixture-only workaround fails; generated-operation requires generator + generated record), fixture-expectations (expectations only with production change), dependency-boundary (added Cargo.toml edges by name or renamed path dep, plus optional cargo metadata, reusing scripts/check_workspace_boundaries.py), required-tests (skipped/ignored/failed/absent fails; reuses scripts/required_tests.py for raw libtest output), no-test-weakening (added #[ignore]), no-credentials (pattern+file named, value never echoed). CLI: list / validate / show / score (exit 0 pass, 1 scored failure, 2 incomplete input) / compare (per-scenario, per-check pass counts for two guidance revisions).
- `scripts/test_agent_evals.py`: 14 synthetic-submission tests; wired into scripts/ci.sh with `agent_evals.py validate` (deterministic tests in CI; live model evaluation stays optional/outside CI).
- `docs/verification.md`: scenario table, disposable-worktree run protocol, scoring checks, guidance-revision comparison protocol (same scenarios/revision/requests/agent/budget, only guidance overlay differs, equal run counts, per-check comparison, held-out rotation/no-tuning rule), limits.

Verification (offline, loopback namespace via scripts/offline.sh, HEAD 3d75fa0):
- `python3 scripts/agent_evals.py validate` → "6 scenarios, 1 held out, 0 error(s)".
- `python3 -m unittest discover -s scripts -p test_agent_evals.py` → 14 tests OK. Covers: correct solution AND structurally different equivalent pass compute-fix; fixture-only workaround fails required-change + fixture-expectations; skipped/ignored/absent required test fails (both evidence forms); forbidden dependency fails (direct, renamed path dep, and metadata forms) while the allowed engine route passes; hand-edited generated data fails, regenerated passes; out-of-scope edit, #[ignore], and credential leak fail (secret absent from report); empty patch fails; unknown scenario / unreadable evidence exit 2.
- Repeatability: same transfer-failure candidate scored twice via CLI from clean temp fixtures → byte-identical reports, no files written into fixture dirs, scenarios file hash unchanged (repository untouched), no credentials in artifacts.
- Intentional failure demo: fixture-only patch with all-ok evidence → score exit 1, required-change and fixture-expectations failed with named details.
- Regression: test_check_workspace_boundaries.py 10 OK, test_required_tests.py 7 OK, check_doc_references.py OK (13 documents), bash -n scripts/ci.sh OK. No Rust touched, so fmt/clippy/coverage not applicable.

Limitations: scorer judges patch shape + recorded evidence and does not execute the candidate — semantic correctness rests on the evaluator re-running required tests in the disposable checkout (documented) and on those tests' strength; a wrong in-scope fix with passing weak tests scores as pass. Diff-only dependency detection sees added manifest lines; --metadata is the authoritative boundary check. Six scenarios / small run counts make guidance comparisons directional, not a leaderboard. No live model evaluation was run (optional, outside CI by design).
