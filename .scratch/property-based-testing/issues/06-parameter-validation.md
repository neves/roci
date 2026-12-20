# 06: Property-test parameter validation and conversion

**What to build:** Detect changes to typed option values and to the first error a caller sees when several options are invalid.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [ ] Select real command metadata for integer ranges, finite floats, boolean spellings and choices. Generate bounds, adjacent values, overflow, whitespace, casing and malformed inputs.
- [ ] Check canonical values against independently specified numeric bounds and reference examples. Distinguish an omitted value from an explicitly empty one.
- [ ] Combine two failures and compare the first diagnostic and exit status with recorded cases. Verify rejection before a request is sent. Focus on typed conversion beyond existing parser coverage.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
