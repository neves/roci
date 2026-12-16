# 05: Extract operation resolution

**What to build:** Resolve a canonical command to its operation through the engine while retaining custom command overrides.

**Blocked by:** [03 — Extract command resolution and argument parsing](03-resolution.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Exercise a generated list operation and the custom Compute volume-attachment list through the same lookup used by the CLI.
- [x] Preserve custom registration precedence, transfer aliases, error-only routes and unknown-command behavior. Verify that unrelated operations are not eagerly registered.
- [x] Check method, path, parameter mapping and request body against recorded cases. Reuse the existing command data crate without introducing service dependencies.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Moved operation registry/generated decoding, regions/namespace decode,
and data-integration projection into roci-cli-engine. New
`operation::resolve(leaf, alias, register_custom)` loads custom registry,
inserts only the leaf's generated record (no eager unrelated decoding),
lets caller custom registration win, then looks up the transfer alias;
`operation::error_only` owns error-only routes. Main routes through it;
Compute volume-attachment registration remains caller-supplied.
Verified offline before commit: fmt, workspace clippy --all-targets
-D warnings, engine tests (generated list, custom precedence, transfer
alias, unknown, error-only), roci bin 127 + lib, inventory 1, version 9,
release parity replay `compute volume-attachment list` 4 cases PASS.
