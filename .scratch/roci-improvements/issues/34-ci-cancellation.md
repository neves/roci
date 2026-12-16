# 34: Verify automatic CI cancellation

**What to build:** Prove rapid pushes cancel superseded Rust checks while unrelated branch, pull request and release runs remain independent.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Verification

**Workstream:** CI performance and reliability · P1

## Implementation approach

1. Inspect the active workflow and derive expected concurrency keys for branch refs, pull request refs and tags. Prepare a disposable test branch with changes that satisfy path filters.
2. With authorized test refs, overlap two runs on one branch and observe a separate ref as a control. Record run IDs, event types, revisions and final conclusions.

## Scope boundaries

Avoid cancelling unrelated work or changing cancellation policy without a demonstrated defect.

## Acceptance criteria and verification

- [x] Verify the older eligible run is cancelled, the newest finishes and the control is unaffected. Distinguish a job that finished before overlap from a cancellation.
- [x] Check release independence through configuration and existing run evidence without publishing a tag. Clean up temporary refs and document any untested combination.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Verified automatic CI cancellation; no policy change (af48644
already added ref-keyed concurrency with cancel-in-progress).
Keys derived: branch refs/heads/<branch>, PR refs/pull/<n>/merge;
tags don't trigger Rust checks; release.yml group release-<ref>
without cancel-in-progress. Documented in docs/ci-performance.md.

Evidence:
- Disposable branch ci-cancel-test-34, two rapid pushes: run
  49892603078 (b828ba9, push) cancelled; newest run 49892680580
  (8158876) completed success (gh run watch --exit-status).
- Control branch ci-cancel-control-34 pushed during newest run:
  run 49892767982 in_progress unaffected, then manually cancelled
  for cleanup. Both disposable branches deleted from origin and
  locally (ls-remote confirms none remain).
- Historical: cancelled main runs 49779222226-49779588647, newest
  49780396811 success. Release independence: config + existing tag
  run 49375296451 (v0.0.1) success; no tag published.
Limitations: PR-ref cancellation not exercised live (same ref-keyed
group by construction); control run did not run to completion.
