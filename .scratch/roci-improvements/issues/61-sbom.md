# 61: Generate release software bills of materials

**What to build:** Give consumers a machine-readable inventory tied to the executable shipped for each release target.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Choose a standard SBOM format and a versioned generator. Resolve target-specific packages and enabled features from the locked build, distinguishing runtime, build and test dependencies.
2. Include component identities, versions, sources, licensing metadata and artifact digest. Record how bundled native components and unknown fields are represented.

## Scope boundaries

Leave provenance publication and verification to 62.

## Acceptance criteria and verification

- [x] Validate the output against the format and reconcile representative components with the target dependency graph. Verify development-only crates are excluded or clearly classified.
- [x] Generate for two targets and check target-specific differences and digest binding. Fail clearly for an absent artifact or incomplete package inventory.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

CycloneDX 1.5 SBOM per release target via versioned in-repo generator
scripts/generate-sbom.py (GENERATOR_VERSION 1): cargo metadata --locked
--filter-platform <triple>, runtime+build reachable graph from roci,
dev-only excluded, build scope=excluded with roci:dependency-kind
property, purl/version/license/checksum/source/features per component,
data/NOTICE as bundled file component, archive SHA-256 bound in
metadata.component. package-release.sh generates
dist/roci-<platform>.sbom.json for all 7 platforms; release workflow
uploads and publishes it beside the archive. Documented in
docs/dependencies.md.

Verification: 5 unit tests (classification, digest binding, incomplete
inventory failure, validator rejection, missing artifact exit 1).
Real generation: linux-x64 158 components, windows-msvc 156, target
differences as expected (linux-only errno/libc/linux-raw-sys/rustix;
windows-only windows-sys/winx/windows-link); digest matches
sha256sum of the archive. Full package-release.sh run produces archive
+ SBOM. Limitation: validation is the generator's structural validator,
not an external CycloneDX schema validator; hosted release run
unexercised (no publish).
