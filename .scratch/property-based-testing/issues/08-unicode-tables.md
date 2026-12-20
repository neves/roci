# 08: Property-test Unicode table rendering

**What to build:** Catch misaligned CLI tables and lost cell content when output mixes scripts, emoji and multiline values.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P2

## Acceptance criteria

- [ ] Generate bounded rows of single-line and multiline cells with empty strings, combining marks, wide characters and emoji. Include sparse records and an empty result.
- [ ] Check border and column positions in display cells using independently known widths for selected graphemes. Keep separators out of generated content when inferring column positions.
- [ ] Verify cell content and row order survive padding and multiline expansion. Compare representative output bytes, including empty results, with pinned reference examples.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
