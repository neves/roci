# 13: Extract Database commands

**What to build:** Run Database listing and patch preflight through an independent Database crate.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Preserve DB Home resolution, pagination, filters and result limits for database listing. Compare explicit and inferred inputs.
- [ ] Replay successful and failing patch preflight. Verify failed resolution prevents mutation and successful calls retain their signed request sequence.
- [ ] Remove superseded Database adapters. Run focused crate tests and verify a Database-only edit leaves Object Storage and the engine fresh.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
