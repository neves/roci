# 06: Extract request execution

**What to build:** Run a signed, paginated list command through the engine from resolved operation to rendered result.

**Blocked by:** [04 — Extract output and error handling](04-output.md), [05 — Extract operation resolution](05-operations.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Move the shared request path behind the engine interface and reuse existing OCI core signing and transport behavior. Keep service preflight and response decisions with callers.
- [ ] Replay success, pagination with limits, retry, credential refresh and terminal failure. Check signed targets, headers, bodies, request order and final output.
- [ ] Prove invalid input and signing failures stop before network activity. Run engine tests independently and compare a custom route using the same request path.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
