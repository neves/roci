# 13: Export machine-readable parity results

**What to build:** Let maintainers save the result of a manifest replay as JSON without parsing console text. A failed or incomplete run must remain distinguishable from a successful one.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Add an opt-in output destination to the existing reporter. Serialize its authoritative outcomes with a schema version, reference version, tested revision, case IDs, canonical paths, engine keys and failure classifications.
2. Join the pinned inventory to distinguish absent entries from present but untested leaves. Emit a complete or explicitly incomplete report before returning failures and keep normal console behavior unchanged.

## Scope boundaries

Leave service aggregation and CI publication to 14–16.

## Acceptance criteria and verification

- [ ] Compare totals against a full isolated run. Check multiple cases for one leaf, request-only, error-only, failed, missing and engine-only examples with small fixtures.
- [ ] Test malformed input and an unwritable destination. Ensure stale success cannot be mistaken for the current run and no credentials or full signed headers enter the artifact.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
