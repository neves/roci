# 07: Introduce command group dispatch

**What to build:** Let the standalone CLI run migrated and existing commands side by side with one owner per invocation.

**Blocked by:** [06 — Extract request execution](06-execution.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Route a generated list, a custom handler and an unsupported command through the new dispatch boundary. Verify alias resolution, help and fallback behavior.
- [ ] Make the executable compose handlers and translate outcomes to process status. Keep the shared engine independent of concrete service crates.
- [ ] Use a test handler to verify selection, preflight, execution and failure occur at most once. Keep unmigrated routes working and document the adapter removal condition.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
