# 63: Prevent sensitive information in diagnostics

**What to build:** Prevent accidental disclosure of credentials through errors, verbose output and generated diagnostics.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Create unique synthetic markers for private key material, passphrases, security tokens and sensitive headers. Route malformed configuration, signing failures and fixture service errors through normal CLI entry points.
2. Inspect stdout, stderr, debug logs and diagnostic artifacts. Redact at the narrowest shared boundary that prevents leakage while retaining actionable field names and error context.

## Scope boundaries

Do not redact intentional command payload output indiscriminately or store real secrets in fixtures.

## Acceptance criteria and verification

- [x] Check both ordinary and verbose failure modes with nested error causes. Verify no protected marker appears and legitimate nonsecret context remains informative.
- [x] Prove the detector finds a deliberate marker in a test-only sample. Confirm no real profile is accessed and transmitted fixture requests retain correct signatures.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added crates/cli-engine/src/redact.rs: PEM private-key bodies and
key=value / key: value / JSON values for pass_phrase, passphrase,
security_token, private_key, authorization, signature, customer-secret,
secret_key, access/refresh/id tokens are replaced with [REDACTED],
retaining field names and context. Applied at the diagnostic boundary:
service-error message rendering and the executable's final error report
(stdout and stderr forms). Intentional command payload output is not
redacted. Synthetic markers only; no real secrets in fixtures.

Verification: 5 redact unit tests (detector finds deliberate markers,
context retained, PEM terminated/unterminated, nonsecret text unchanged
incl. secret_key_id and certificate PEM); service_error redaction test;
tests/secret_diagnostics.rs 2 passed — malformed key + passphrase marker
config fails signing in ordinary and --debug modes with neither marker
in output; loopback service error containing security_token marker is
redacted in both modes while the transmitted request retains its
Authorization signature and error code/context remain. Temp homes only,
no real profile accessed. Clippy workspace clean, parity replay
iam region list PASS, full coverage with SoftHSM 100.00%
(19,479 regions / 1,690 functions / 16,447 lines, 0 missed) — this also
closes ticket 62's full-gate rerun. Limitation: redaction is
pattern-based for known credential fields/PEM; arbitrary secret formats
in free text are not detectable.
