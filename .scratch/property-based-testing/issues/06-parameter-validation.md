# 06: Property-test parameter validation and conversion

**What to build:** Detect changes to typed option values and to the first error a caller sees when several options are invalid.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [x] Select real command metadata for integer ranges, finite floats, boolean spellings and choices. Generate bounds, adjacent values, overflow, whitespace, casing and malformed inputs.
- [x] Check canonical values against independently specified numeric bounds and reference examples. Distinguish an omitted value from an explicitly empty one.
- [x] Combine two failures and compare the first diagnostic and exit status with recorded cases. Verify rejection before a request is sent. Focus on typed conversion beyond existing parser coverage.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 106 exercises real metadata for bounded download counts, boolean aliases, finite decimal values and case-insensitive sort choices. Stable cases check overflow, omission and malformed inputs. The two-extra-and-invalid-int executable replay checks exit code 2 and zero requests.

Both focused offline runs passed. The warm workspace run passed 725 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
