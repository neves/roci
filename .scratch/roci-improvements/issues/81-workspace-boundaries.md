# 81: Enforce workspace dependency boundaries

**What to build:** Give contributors an immediate, actionable failure when a workspace package takes a dependency that violates the agreed architecture.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Architecture

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Read the locked Cargo metadata graph and resolve local package identities even when dependencies are renamed. Check direct production edges against the architecture guide. Treat the executable as the composition root, keep service groups independent, permit their engine and core dependencies and keep the engine independent of groups.
2. Account separately for build, development, optional and target-specific dependencies. Report the offending edge, its kind and permitted alternatives. Give new workspace members a clear classification error and run the check locally and in CI.

## Scope boundaries

Check direct edges only. Avoid treating transitive dependencies as direct imports or banning established test helpers. Command dispatch ownership belongs to 88.

## Acceptance criteria and verification

- [ ] Run on the current workspace and compare the reported package roles with the documented architecture.
- [ ] Feed synthetic metadata for a sibling import, a reverse core dependency and a renamed group dependency. Confirm each fails with both package names and the violated rule.
- [ ] Verify an allowed group-to-core edge, a transitive dependency and a permitted test-only edge pass. An unclassified package must request review.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
