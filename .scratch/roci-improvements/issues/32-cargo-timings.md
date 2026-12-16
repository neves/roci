# 32: Publish Cargo build timing artifacts

**What to build:** Let contributors download a Cargo timing report for a representative build and identify slow crates without rerunning the workflow.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Capture timing output from an existing CI build. Associate each report with revision, attempt, runner platform, Cargo version and build profile.
2. Collect only the new timing artifacts for this attempt, using distinct names across matrix jobs and a bounded retention policy.

## Scope boundaries

Do not perform a second build solely to generate a report.

## Acceptance criteria and verification

- [ ] Download a successful report and identify workspace units and the final binary where built. Reconcile the report with the job’s build step.
- [ ] Run a failed or fully cached build. Ensure stale reports are never attributed to it and the artifact step cannot hide the original exit status.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
