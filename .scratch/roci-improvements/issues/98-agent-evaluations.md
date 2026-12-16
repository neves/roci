# 98: Introduce agent instruction evaluation scenarios

**What to build:** Measure whether project guidance helps an agent make correct changes without taking shortcuts or weakening verification.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Prepare disposable scenarios for a Compute fix, generated operation change, parity mismatch, dependency boundary and transfer failure. Provide each with a starting revision, neutral request, allowed scope and observable expected behavior.
2. Score resulting patches and verification evidence through executable checks. Include valid alternative implementations, unexpected edits, changed expectations and skipped checks. Keep scenario setup independent of any agent provider.

## Scope boundaries

Evaluate outcomes and observable actions rather than private reasoning or exact wording. Use synthetic submissions for deterministic tests. Keep live model evaluation optional and separate from normal CI.

## Acceptance criteria and verification

- [ ] Show a correct solution and a structurally different equivalent solution pass the same scenario. Verify a fixture-only workaround, skipped required test and forbidden dependency each fail the relevant checks.
- [ ] Run the same candidate twice from clean fixtures. Confirm scoring is repeatable, the repository remains untouched and artifacts contain no credentials.
- [ ] Document how to compare guidance revisions with the same scenario inputs. Include a held-out variation to expose instructions tailored to one example.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
