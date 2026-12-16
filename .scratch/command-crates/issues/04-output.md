# 04: Extract output and error handling

**What to build:** Render successful responses and failures through a shared engine API usable by both existing and extracted commands.

**Blocked by:** [02 — Document crate boundaries](02-boundaries.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Use the shared renderer for a real list response and a failing invocation, keeping process termination at the executable boundary.
- [ ] Compare JSON, table, raw output, query handling and empty results against fixtures. Check whitespace, stdout, stderr and exit status separately.
- [ ] Test a failing writer and a service error independently of the CLI. Retain original error precedence and prevent duplicate diagnostics.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
