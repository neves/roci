# 07: Introduce command group dispatch

**What to build:** Let the standalone CLI run migrated and existing commands side by side with one owner per invocation.

**Blocked by:** [06 — Extract request execution](06-execution.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Route a generated list, a custom handler and an unsupported command through the new dispatch boundary. Verify alias resolution, help and fallback behavior.
- [x] Make the executable compose handlers and translate outcomes to process status. Keep the shared engine independent of concrete service crates.
- [x] Use a test handler to verify selection, preflight, execution and failure occur at most once. Keep unmigrated routes working and document the adapter removal condition.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Engine `dispatch` module: Handler trait + Registry keyed by canonical
path, duplicate registration is an error, dispatch invokes the owner
at most once, unregistered paths are unsupported. Executable registers
GeneratedHandler (generated commands from command data) or
CustomHandler (Compute volume-attachment list) for the resolved leaf
and routes execution through dispatch; unmigrated routes keep working
through the generated handler. Adapter removal documented in
docs/architecture.md (shims, ExecutionHooks adapter, legacy handlers
retire per group in tickets 08-16).
Verified offline before commit: fmt, workspace clippy --all-targets
-D warnings, engine 52 passed (test handler proves selection,
execution, failure at most once; duplicate error; unsupported None),
roci bin 105 + lib, version 9, inventory 1, release parity replays
`iam region list` (25 cases) and `compute volume-attachment list`
(5 cases) PASS.
