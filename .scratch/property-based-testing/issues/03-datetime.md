# 03: Property-test datetime normalization

**What to build:** Ensure supported spellings of an instant produce the same UTC request value and invalid dates yield a predictable diagnostic.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P0

## Acceptance criteria

- [ ] Generate equivalent offsets from known instants, including midnight crossings, leap days, fractional seconds and supported Unix timestamps.
- [ ] Check UTC output with six fractional digits against independently constructed instants. Normalize again within the accepted calendar range and require identical output.
- [ ] Exercise impossible dates and malformed input separately. Check the first diagnostic against recorded examples and cover bounded arbitrary strings without panics.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
