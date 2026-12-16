# 21: Implement Rover IMAGE workload validation

**What to build:** Give Rover IMAGE users reference-compatible validation failures before attempting unnecessary export or workload changes.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Record the pinned IMAGE callback with missing, blank, conflicting and malformed inputs. Compare with BUCKET handling to find the exact point at which validation diverges.
2. Implement only the observed IMAGE checks at that point. Preserve existing valid-input behavior until 22 and retain the current BUCKET path.

## Scope boundaries

Leave successful IMAGE export and node updates to 22.

## Acceptance criteria and verification

- [ ] Replay each invalid invocation and compare exit status, both output streams, prompt order and any permitted lookups.
- [ ] Combine two invalid inputs to prove error precedence. Check that rejected inputs do not start export or node mutation and rerun the BUCKET fixtures.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
