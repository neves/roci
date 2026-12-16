# 73: Verify interrupted updates and rollback

**What to build:** Ensure a direct installation stays usable when an update is interrupted, including failures close to replacement.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Extend existing temporary-install tests beyond checksum, attestation and extraction failures. Map staging, verification, replacement and cleanup boundaries and inject controlled failures at each applicable boundary.
2. Record executable identity before and after interruption. Preserve the previous verified executable until replacement is safe and exercise the supported recovery or retry path.

## Scope boundaries

Never replace the developer’s actual executable or introduce a public downgrade command.

## Acceptance criteria and verification

- [ ] Test failed replacement, interruption before publication and recovery on a subsequent invocation. Run the surviving binary and compare version and digest to an expected verified artifact.
- [ ] Confirm temporary files are cleaned or safely recovered and managed installs remain protected. Document platform-specific atomic replacement limitations.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
