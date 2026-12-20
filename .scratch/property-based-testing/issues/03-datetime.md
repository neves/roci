# 03: Property-test datetime normalization

**What to build:** Ensure supported spellings of an instant produce the same UTC request value and invalid dates yield a predictable diagnostic.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P0

## Acceptance criteria

- [x] Generate equivalent offsets from known instants, including midnight crossings, leap days, fractional seconds and supported Unix timestamps.
- [x] Check UTC output with six fractional digits against independently constructed instants. Normalize again within the accepted calendar range and require identical output.
- [x] Exercise impossible dates and malformed input separately. Check the first diagnostic against recorded examples and cover bounded arbitrary strings without panics.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seeds 103 and 203 compare offset spellings, epoch seconds and UTC microseconds over known instants, reject impossible dates with the recorded conversions-4 diagnostic and exercise arbitrary Unicode.

Both focused offline runs passed. The warm workspace run passed 720 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
