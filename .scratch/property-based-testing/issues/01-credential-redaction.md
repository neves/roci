# 01: Property-test credential redaction

**What to build:** Detect credential disclosure in CLI diagnostics while keeping safe context readable.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P0

## Acceptance criteria

- [ ] Generate synthetic key-value, JSON and PEM samples with varied casing, quoting, spacing, separators and Unicode. Include harmless text and multiple fields.
- [ ] Check that unique secret markers disappear, safe context survives, unrelated text stays unchanged and a second pass leaves the result intact. Exercise arbitrary bounded Unicode without panics.
- [ ] Verify a diagnostic through the executable with a synthetic marker and check both output streams. Keep intentional command payloads outside diagnostic redaction.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
