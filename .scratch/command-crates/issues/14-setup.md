# 14: Extract Setup commands

**What to build:** Run profile configuration, key setup, bootstrap and autocomplete through an independently testable Setup crate.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Exercise interactive and noninteractive configuration with temporary homes. Check prompt order, cancellation, overwrite behavior and permissions.
- [ ] Verify key staging, locking, publication and rollback on failure. Use loopback fixtures for bootstrap and verify completion output without modifying a real shell profile.
- [ ] Remove superseded Setup adapters. Run setup and bootstrap suites and confirm a Setup-only edit leaves Object Storage and the engine fresh.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
