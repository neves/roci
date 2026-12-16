# 22: Implement Rover IMAGE workload execution

**What to build:** Complete the valid IMAGE workflow so a user can register an image workload with the same behavior as the pinned CLI.

**Blocked by:** [21 — Implement Rover IMAGE workload validation](21-rover-image-validation.md)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Capture image resolution, export, any polling and the final node update against loopback services. Record intermediate identifiers, defaults and how existing workloads are merged.
2. Reuse the existing node update operation. Carry only reference-observed values between steps and stop at each observed terminal failure without introducing extra mutation retries.

## Scope boundaries

Use simulated export endpoints only. Do not change other Rover operations.

## Acceptance criteria and verification

- [ ] Compare an empty node and a node with multiple existing workloads. Verify signed request sequence, body fields, workload ordering and output.
- [ ] Inject lookup, export and update failures separately. Verify subsequent side effects and errors match the reference, then replay both IMAGE and BUCKET cases.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
