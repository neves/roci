# 05: Extract operation resolution

**What to build:** Resolve a canonical command to its operation through the engine while retaining custom command overrides.

**Blocked by:** [03 — Extract command resolution and argument parsing](03-resolution.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Exercise a generated list operation and the custom Compute volume-attachment list through the same lookup used by the CLI.
- [ ] Preserve custom registration precedence, transfer aliases, error-only routes and unknown-command behavior. Verify that unrelated operations are not eagerly registered.
- [ ] Check method, path, parameter mapping and request body against recorded cases. Reuse the existing command data crate without introducing service dependencies.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
