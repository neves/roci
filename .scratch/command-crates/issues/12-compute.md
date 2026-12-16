# 12: Extract Compute commands

**What to build:** Run custom Compute commands from a crate that can be tested without other command groups.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Move volume-attachment list registration and validation together. Preserve the generated operation it derives from and the instance lookup used to resolve a compartment.
- [ ] Replay explicit compartment, instance lookup, missing input and failed lookup cases. Check request count and ordering, output and status.
- [ ] Remove superseded Compute adapters. Run focused crate tests and verify a Compute-only edit leaves Object Storage and the engine fresh.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
