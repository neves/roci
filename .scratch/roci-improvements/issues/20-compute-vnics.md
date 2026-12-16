# 20: Implement Compute list-vnics

**What to build:** Let users run compute instance list-vnics with the same request sequence and output as the pinned CLI.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Record the reference against temporary loopback data for multiple attachments, empty results and failed lookups. Determine how it resolves identifiers, orders results and handles supported pagination flags.
2. Register the custom path in Compute and reuse the shared engine for each observed request. Reproduce filtering, serialization and short-circuit rules from the traces.

## Scope boundaries

Avoid generalizing lookup behavior to unrelated Compute commands.

## Acceptance criteria and verification

- [ ] Replay empty and populated responses, including multiple pages when supported. Compare signed targets, counts, order and rendered output.
- [ ] Check missing parameters and an intermediate lookup failure. Assert the reference’s first error and that no later request occurs after a terminal failure.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
