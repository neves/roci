# 08: Extract Object Storage operations

**What to build:** Run Object Storage metadata, restore and copy behavior from an independently testable Object Storage crate.

**Blocked by:** [07 — Introduce command group dispatch](07-dispatch.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Register the migrated operations with the CLI. Keep existing transfer commands reachable while extracting shared Object Storage routing.
- [ ] Check HEAD metadata and restore states with fixed times. Replay copy with explicit and inferred namespaces, destination defaults and encryption headers.
- [ ] Verify failures preserve lookup order and avoid unintended writes. Run crate tests in isolation and confirm the executable still handles a generated non-storage command.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
