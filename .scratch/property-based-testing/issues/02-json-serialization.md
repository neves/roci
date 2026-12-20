# 02: Property-test JSON request serialization

**What to build:** Detect changes to the JSON bytes sent by the CLI engine, including changes that preserve the decoded value.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P0

## Acceptance criteria

- [ ] Generate bounded nested objects and arrays with nulls, booleans, integers, empty values, controls, quotes, backslashes and Unicode keys and values including non-BMP characters.
- [ ] Parse each ASCII payload independently and compare it with the input. Check member order, separators and escaping against byte-exact examples recorded from the pinned Python reference.
- [ ] Replay a representative signed loopback request and compare its body bytes and headers. Keep Python out of the per-case loop.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
