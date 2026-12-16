# 23: Implement Object Storage bucket-empty behavior

**What to build:** Support os bucket delete --empty with reference-compatible confirmation, object removal and final bucket deletion.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Capture the pinned callback against disposable loopback fixtures for empty, populated and paginated buckets. Determine how it treats versions, prompts, force options and partial failures before choosing helpers.
2. Implement the option inside Object Storage using existing listing and bulk operations where their order and error semantics match. Keep ordinary deletion on its established path.

## Scope boundaries

Never test on a real bucket. Do not introduce new sync or bulk-delete policies.

## Acceptance criteria and verification

- [ ] Replay cancellation, empty results and multiple pages. Compare prompts, signed requests and the exact point when bucket deletion is attempted.
- [ ] Inject a listing failure and partial object deletion failure. Compare every subsequent call with the reference and rerun ordinary bucket deletion and transfer tests.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
