# 79: Improve self-update diagnostics

**What to build:** Explain how direct-install and package-managed users can recover from common updater failures without weakening integrity checks.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Review existing updater diagnostics and group them by missing tools, package ownership, unsupported platform, invalid metadata, checksum or attestation failure and installation error.
2. Add concise next steps appropriate to the installation method. Preserve exit codes, verification order and check-only behavior. Avoid exposing environment secrets or suggesting a verification bypass.

## Scope boundaries

Do not add automatic package-manager invocation or change the update trust model.

## Acceptance criteria and verification

- [ ] Extend existing fake-tool fixtures to check actionable stderr and exit status for each failure family. Confirm successful direct updates and managed check-only calls still work.
- [ ] Verify a failed verification never reaches extraction or replacement and the installed binary remains unchanged. Check synthetic credentials stay absent from diagnostics.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
