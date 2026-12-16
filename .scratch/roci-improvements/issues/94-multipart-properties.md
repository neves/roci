# 94: Property-test multipart upload invariants

**What to build:** Verify multipart planning, resumption and completion across boundary sizes without allocating huge test files.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Generate payload lengths, explicit MiB sizes, part numbers and prior completed parts around zero, exact multiples, a short last part, the 10,000-part limit and arithmetic overflow. Use independent range arithmetic for the oracle.
2. Test planning with numeric lengths and use small synthetic payloads for loopback upload traces. Generate missing, failed and reordered part results. Validate commit order and completion eligibility using observed successful parts.

## Scope boundaries

Keep explicit threshold quirks compatible with the pinned CLI. Avoid real uploads, large allocations and assumptions about worker completion order.

## Acceptance criteria and verification

- [ ] For each valid plan, show contiguous nonoverlapping ranges cover exactly the payload and remain within the part limit. Check invalid sizes and overflow return controlled outcomes.
- [ ] Verify a missing or failed required part prevents a successful completion request. Compare resumed part reuse and ordered commit metadata with a recorded example.
- [ ] Replay fixed boundary seeds and a minimized failure. Run existing upload and resume cases to compare signed targets, checksums and final status.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
