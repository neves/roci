# 15: Extract Session commands

**What to build:** Run session login and credential persistence through a dedicated crate while preserving the CLI and existing library callers.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Exercise session authentication and subsequent use of the stored profile with loopback fixtures, disposable keys and a temporary home.
- [ ] Check token expiry, refresh failures, cancellation, file permissions and failed writes. Preserve existing state on failure where required by the reference.
- [ ] Keep existing library entry points usable and ensure platform smoke checks still execute the moved tests. Remove obsolete routing and verify a Session-only edit leaves Object Storage and the engine fresh.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
