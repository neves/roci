# 63: Prevent sensitive information in diagnostics

**What to build:** Prevent accidental disclosure of credentials through errors, verbose output and generated diagnostics.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Create unique synthetic markers for private key material, passphrases, security tokens and sensitive headers. Route malformed configuration, signing failures and fixture service errors through normal CLI entry points.
2. Inspect stdout, stderr, debug logs and diagnostic artifacts. Redact at the narrowest shared boundary that prevents leakage while retaining actionable field names and error context.

## Scope boundaries

Do not redact intentional command payload output indiscriminately or store real secrets in fixtures.

## Acceptance criteria and verification

- [ ] Check both ordinary and verbose failure modes with nested error causes. Verify no protected marker appears and legitimate nonsecret context remains informative.
- [ ] Prove the detector finds a deliberate marker in a test-only sample. Confirm no real profile is accessed and transmitted fixture requests retain correct signatures.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
