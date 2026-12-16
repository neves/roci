# 78: Add offline command search

**What to build:** Help users find OCI commands by path or description without Internet access or an installed Python CLI.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Use embedded command paths and help data. Define deterministic ranking for exact paths, matching terms and description matches, with a stable canonical-path tie break.
2. Bound displayed results, specify empty-query and no-match behavior and avoid initializing a search index on unrelated invocations.

## Scope boundaries

Keep fuzzy ranking and external search services outside this first version.

## Acceptance criteria and verification

- [ ] Check exact, partial, mixed-case, ambiguous, no-match and empty searches. Run repeated queries to verify stable ordering and confirm every listed path exists.
- [ ] Test without credentials or network access and compare ordinary startup and binary size against the original build. Ensure no persistent index is required.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
