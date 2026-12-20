# 04: Property-test CLI configuration precedence

**What to build:** Detect when a command silently picks the wrong default from overlapping CLI configuration entries.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [ ] Generate global, group and command defaults with distinct values, aliases and missing levels. Use isolated profiles and a representative command with an explicit override.
- [ ] Use an independent specificity ranking to predict the selected value and alias tie-break. Remove the winner and verify fallback to the next match or absence.
- [ ] Permute distinct entries and add unrelated defaults without changing the result. Confirm effective values with a recorded CLI example.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
