# 17: Decode token payloads with stage-specific failures

**What to build:** Request credentials can decode token JSON through core while retaining distinct malformed-token diagnostics.

**Blocked by:** 02

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Extract the structural portion of auth::claims. Require exactly three dot-separated segments, decode only the middle segment with unpadded URL-safe Base64 and parse it as a JSON value. Do not add signature verification or require an object.
2. Return distinct failures for segment count, payload encoding and JSON. Map them in Roci to the existing DecodeError messages. Keep the subsequent character check in its current position and leave login untouched.
3. Expose the structural decoder for later login use. Preserve borrowed input, caller-owned trimming and error priority. Never include the token in diagnostics.

## Acceptance criteria

- [ ] Test too few and too many segments, padded and invalid payloads, invalid JSON, valid scalar JSON and valid claims. Combine invalid outer characters with a bad payload to prove the payload error wins.
- [ ] Run oke and instance tests. Verify the CLI still reports Not enough segments, Invalid payload padding and Invalid payload string for the corresponding failures.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
