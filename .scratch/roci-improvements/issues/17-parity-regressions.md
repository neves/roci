# 17: Detect compatibility regressions

**What to build:** Prevent loss of previously verified behavior even when gains elsewhere keep aggregate coverage unchanged.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Compare a candidate with an accepted baseline by canonical command, case identity and capability. Define allowed transitions explicitly, separating missing coverage, failing cases and error-only behavior.
2. Validate schema, inventory and reference compatibility before comparison. Emit a concise list of affected paths and document a reviewed baseline replacement procedure.

## Scope boundaries

Never rewrite the accepted baseline as part of a normal CI comparison.

## Acceptance criteria and verification

- [ ] Remove a verified case, downgrade a response to request-only and offset a loss with a gain elsewhere. Each loss must remain visible and fail the check.
- [ ] Show unchanged and improved results pass. Reject incomplete baselines and require explicit review for deliberate inventory changes.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
