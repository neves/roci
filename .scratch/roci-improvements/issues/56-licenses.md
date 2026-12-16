# 56: Introduce dependency license checks

**What to build:** Give maintainers an inventory of dependency licensing and a review path for newly introduced terms.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Collect declared licenses for locked packages, distinguish shipped dependencies from development tooling and compare with existing distribution notices and reviewed policy.
2. Configure cargo-deny for reviewed expressions. Report unknown metadata and alternatives for human review, preserving supporting evidence and narrowly scoped exceptions.

## Scope boundaries

Do not infer legal approval from a package’s presence in the current lockfile.

## Acceptance criteria and verification

- [ ] Test an accepted package, a dual-license expression, missing metadata and an unreviewed expression. Confirm actionable package and version details.
- [ ] Compare the inventory with a representative release dependency graph. Record unresolved decisions explicitly and preserve existing notices.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
