# 44: Automate reviewable upgrade proposals

**What to build:** Turn a detected release into one reviewable candidate change set with evidence and an explicit acceptance decision.

**Blocked by:** [38 — Schedule upstream release detection](38-upstream-schedule.md), [43 — Produce differential upgrade reports](43-upgrade-report.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Connect discovery to candidate preparation, inventory comparison, staged generation and differential analysis. Identify proposals by accepted and candidate versions so retries can reuse the same proposal.
2. Package the staged patch, result summary, unresolved gaps, exact versions and reproduction instructions. Use a nonpublishing preview by default and isolate any authorized write step from candidate execution.

## Scope boundaries

Do not auto-merge, publish releases or accept changed goldens.

## Acceptance criteria and verification

- [ ] Exercise a recorded version change through proposal generation. Confirm a repeated run does not duplicate the proposal and a failed comparison blocks readiness.
- [ ] Verify the default branch, pinned reference and release state remain unchanged. Demonstrate how a reviewer can discard the candidate and reproduce one reported mismatch.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
