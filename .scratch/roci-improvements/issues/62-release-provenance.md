# 62: Publish and verify release provenance

**What to build:** Let consumers verify that an archive, checksum and SBOM belong to the same release using the repository’s existing attestations.

**Blocked by:** [61 — Generate release software bills of materials](61-sbom.md)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Trace current release attestation creation and updater verification. Extend subject coverage for metadata as needed and associate each platform’s archive digest with its SBOM.
2. Verify repository identity, expected workflow and artifact identity before consuming release metadata. Document a consumer verification procedure and retain existing checksum checks.

## Scope boundaries

Do not bypass attestation checks when verification services or tools are unavailable.

## Acceptance criteria and verification

- [ ] Use a nonpublishing rehearsal or recorded attestations to verify a matching set. Confirm the existing updater still accepts properly verified releases.
- [ ] Swap an SBOM across versions, alter a checksum and supply an incorrect provenance identity. Require rejection before replacement and demonstrate the original executable remains usable.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
