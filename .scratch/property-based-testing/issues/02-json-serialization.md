# 02: Property-test JSON request serialization

**What to build:** Detect changes to the JSON bytes sent by the CLI engine, including changes that preserve the decoded value.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P0

## Acceptance criteria

- [x] Generate bounded nested objects and arrays with nulls, booleans, integers, empty values, controls, quotes, backslashes and Unicode keys and values including non-BMP characters.
- [x] Parse each ASCII payload independently and compare it with the input. Check member order, separators and escaping against byte-exact examples recorded from the pinned Python reference.
- [x] Replay a representative signed loopback request and compare its body bytes and headers. Keep Python out of the per-case loop.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 102 exercises nested values and insertion order. The byte fixture comes from Python 3.12 json.dumps and covers supplementary characters and control escapes. The workspace fuzz regression replays the signed VCN creation exchange.

Both focused offline runs passed. The warm workspace run passed 718 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
