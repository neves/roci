# 59: Pin CI actions to immutable revisions

**What to build:** Make the Rust checks workflow use reviewable action revisions while preserving existing cache, cancellation and platform behavior.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Inventory external action references used by checks. Resolve each intended release against its upstream repository, verify the full commit identity and record readable version comments.
2. Replace mutable action references in this workflow only. Document how to review changes, update the associated version comment and validate the new revision.

## Scope boundaries

Do not silently upgrade action versions or alter release workflows.

## Acceptance criteria and verification

- [ ] Lint the workflow and check every external action reference resolves to the reviewed full commit. Run Linux, macOS and Windows checks.
- [ ] Confirm checkout permissions, cache key behavior and concurrency groups are unchanged. Exercise a second run to verify cache restoration.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
