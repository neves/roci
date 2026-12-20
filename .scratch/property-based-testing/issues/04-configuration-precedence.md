# 04: Property-test CLI configuration precedence

**What to build:** Detect when a command silently picks the wrong default from overlapping CLI configuration entries.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [x] Generate global, group and command defaults with distinct values, aliases and missing levels. Use isolated profiles and a representative command with an explicit override.
- [x] Use an independent specificity ranking to predict the selected value and alias tie-break. Remove the winner and verify fallback to the next match or absence.
- [x] Permute distinct entries and add unrelated defaults without changing the result. Confirm effective values with a recorded CLI example.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 104 ranks eight defaults independently, shuffles distinct keys and checks fallback and explicit overrides through os bucket list. The first workspace attempt stopped at backup_copy_polls_the_destination_region. That transport test passed in isolation and the full rerun passed without changes. Only the successful run is timed.

Both focused offline runs passed. The warm workspace run passed 721 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
