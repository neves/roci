# 67: Verify ARM64 and musl compatibility

**What to build:** Extend existing architecture smoke tests beyond version output to verify embedded command data and representative offline behavior.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Map shipped ARM64 and musl artifacts to appropriate runtime environments. Extend the existing Alpine checks and use native ARM64 evidence where available.
2. Run nested help, a validation failure and a deterministic offline command from the extracted package. Record architecture, libc and runner identity.

## Scope boundaries

Do not expand the supported release target list.

## Acceptance criteria and verification

- [ ] Verify help text includes expected service options, validation has the expected exit status and no unexpected runtime dependencies are needed.
- [ ] Test mismatched target selection in a controlled fixture. Distinguish emulation from native results and report missing environments explicitly.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
