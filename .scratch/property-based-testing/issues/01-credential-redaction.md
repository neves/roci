# 01: Property-test credential redaction

**What to build:** Detect credential disclosure in CLI diagnostics while keeping safe context readable.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P0

## Acceptance criteria

- [x] Generate synthetic key-value, JSON and PEM samples with varied casing, quoting, spacing, separators and Unicode. Include harmless text and multiple fields.
- [x] Check that unique secret markers disappear, safe context survives, unrelated text stays unchanged and a second pass leaves the result intact. Exercise arbitrary bounded Unicode without panics.
- [x] Verify a diagnostic through the executable with a synthetic marker and check both output streams. Keep intentional command payloads outside diagnostic redaction.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 101 exposed a duplicate closing bracket when redacting an unquoted placeholder twice. The scanner now treats the placeholder as a unit while consuming attached suffixes. A stable regression covers both cases. The existing executable diagnostics tests check both streams with synthetic credentials and signed loopback traffic.

Both focused offline runs passed. The warm workspace run passed 716 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
