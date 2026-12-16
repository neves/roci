# 88: Validate command ownership and module boundaries

**What to build:** Help contributors detect missing or conflicting owners for custom command paths before the CLI reaches production.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Architecture

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Trace executable registration, canonical alias resolution and the existing duplicate-handler guard. Expose a test-only view of actual registered routes and owners, reusing registration data rather than duplicating the inventory.
2. Cross-check migrated custom paths against their owning group and distinguish intentional generated fallback, aliases, error-only paths and legacy executable behavior. Show both owners on conflicts and the expected group for missing registrations.

## Scope boundaries

Limit enforcement to established ownership rules. Keep 81 responsible for the Cargo dependency graph and avoid requiring one module per generated command.

## Acceptance criteria and verification

- [ ] Verify a Compute volume-attachment route, Object Storage transfer, generated IAM route and a supported alias select the intended behavior exactly once.
- [ ] Use a test registry with duplicate, missing and wrong-group registrations. Require precise diagnostics without performing a network request.
- [ ] Confirm an intentional generated fallback remains valid, startup behavior is unchanged and the full manifest replay still passes.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
