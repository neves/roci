# 34: Verify automatic CI cancellation

**What to build:** Prove rapid pushes cancel superseded Rust checks while unrelated branch, pull request and release runs remain independent.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Inspect the active workflow and derive expected concurrency keys for branch refs, pull request refs and tags. Prepare a disposable test branch with changes that satisfy path filters.
2. With authorized test refs, overlap two runs on one branch and observe a separate ref as a control. Record run IDs, event types, revisions and final conclusions.

## Scope boundaries

Avoid cancelling unrelated work or changing cancellation policy without a demonstrated defect.

## Acceptance criteria and verification

- [ ] Verify the older eligible run is cancelled, the newest finishes and the control is unaffected. Distinguish a job that finished before overlap from a cancellation.
- [ ] Check release independence through configuration and existing run evidence without publishing a tag. Clean up temporary refs and document any untested combination.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
