# 08: Property-test Unicode table rendering

**What to build:** Catch misaligned CLI tables and lost cell content when output mixes scripts, emoji and multiline values.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P2

## Acceptance criteria

- [x] Generate bounded rows of single-line and multiline cells with empty strings, combining marks, wide characters and emoji. Include sparse records and an empty result.
- [x] Check border and column positions in display cells using independently known widths for selected graphemes. Keep separators out of generated content when inferring column positions.
- [x] Verify cell content and row order survive padding and multiline expansion. Compare representative output bytes, including empty results, with pinned reference examples.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 108 checks independent display widths and reconstructs padded cell content in row order, including sparse and multiline rows. Empty and scalar multiline output match the recorded IAM and Object Storage cases. Workspace formatting and Clippy with warnings denied passed.

Both focused offline runs passed. The warm workspace run passed 729 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
