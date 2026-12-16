# 57: Enforce dependency source policies

**What to build:** Flag unexpected registries, unreviewed Git sources and duplicate dependency versions requiring investigation.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Inspect locked Cargo metadata and distinguish workspace paths, registry packages and Git revisions. Configure cargo-deny source rules from the reviewed project inventory.
2. Present duplicate versions with the dependency chains that require them. Default harmless duplicates to reviewable diagnostics and document the criteria for exceptions.

## Scope boundaries

Avoid unrelated dependency upgrades or broad source exemptions.

## Acceptance criteria and verification

- [ ] Exercise approved registry and workspace packages plus synthetic unapproved registry and Git records without fetching those sources.
- [ ] Check a legitimate duplicate pair remains visible without blocking the build. Verify an unapproved source produces a clear failure and leaves the lockfile intact.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
