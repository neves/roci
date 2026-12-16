# 61: Generate release software bills of materials

**What to build:** Give consumers a machine-readable inventory tied to the executable shipped for each release target.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Choose a standard SBOM format and a versioned generator. Resolve target-specific packages and enabled features from the locked build, distinguishing runtime, build and test dependencies.
2. Include component identities, versions, sources, licensing metadata and artifact digest. Record how bundled native components and unknown fields are represented.

## Scope boundaries

Leave provenance publication and verification to 62.

## Acceptance criteria and verification

- [ ] Validate the output against the format and reconcile representative components with the target dependency graph. Verify development-only crates are excluded or clearly classified.
- [ ] Generate for two targets and check target-specific differences and digest binding. Fail clearly for an absent artifact or incomplete package inventory.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
