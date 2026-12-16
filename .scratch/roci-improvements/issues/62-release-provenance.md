# 62: Publish and verify release provenance

**What to build:** Let consumers verify that an archive, checksum and SBOM belong to the same release using the repository’s existing attestations.

**Blocked by:** [61 — Generate release software bills of materials](61-sbom.md)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Trace current release attestation creation and updater verification. Extend subject coverage for metadata as needed and associate each platform’s archive digest with its SBOM.
2. Verify repository identity, expected workflow and artifact identity before consuming release metadata. Document a consumer verification procedure and retain existing checksum checks.

## Scope boundaries

Do not bypass attestation checks when verification services or tools are unavailable.

## Acceptance criteria and verification

- [x] Use a nonpublishing rehearsal or recorded attestations to verify a matching set. Confirm the existing updater still accepts properly verified releases.
- [x] Swap an SBOM across versions, alter a checksum and supply an incorrect provenance identity. Require rejection before replacement and demonstrate the original executable remains usable.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Release workflow now attests archives, SBOMs and SHA256SUMS (which lists
archives+SBOMs). roci update downloads archive+SBOM+SHA256SUMS, verifies
checksum, verifies SBOM describes exact archive/version/digest
(verify_sbom), then verifies attestations of all three subjects with
repo neves/roci, signer workflow release.yml, tag source-ref and
--deny-self-hosted-runners, all before replacement; no bypass when gh
or attestation service unavailable. Consumer procedure documented in
docs/dependencies.md. Fixture gh in tests/update.rs updated; new
sbom-swapped mode.

Verification: unit tests sbom_must_describe_the_exact_archive_and_version
(matching set passes; swapped version, other platform, altered digest,
missing/malformed/digest-less SBOM, missing archive all rejected) and
altered_checksum_is_rejected; tests/update.rs 4 passed incl. swapped
SBOM leaving installed binary untouched and ok mode updating; fmt/clippy
clean. Recorded-release rehearsal: v0.0.1 archive checksum OK, but that
release predates attestations (gh attestation verify 404 for both
correct and wrong workflow identity), so matching-set attestation
verification is unexercised until next release. Coverage: full
SoftHSM run had exactly 1 uncovered region (update.rs SBOM digest error
path); added test, targeted rerun shows src/update.rs 100.00%
regions/functions/lines; full gate rerun after ticket 63.
