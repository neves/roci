# 14: Generate service-level compatibility summaries

**What to build:** Show maintainers how many commands each service has verified and where coverage is missing, including services with no gaps.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Use the pinned inventory’s top-level service and canonical leaf identity. Aggregate the report once per leaf, retaining the distinction between missing, failed, partial and verified results.
2. Define the denominator and rounding explicitly. Keep engine keys and individual case totals outside command percentages. Sort service names deterministically.

## Scope boundaries

Do not infer support for every option from a single verified response.

## Acceptance criteria and verification

- [ ] Check a fixture with two cases for one command, a fully verified service and a service with no cases. Confirm the latter still appears.
- [ ] Reconcile all service totals to the inventory. Reject duplicate or unknown identities and never report a partial run as complete.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
