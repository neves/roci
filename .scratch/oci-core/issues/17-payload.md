# 17: Decode token payloads with stage-specific failures

**What to build:** Request credentials can decode token JSON through core while retaining distinct malformed-token diagnostics.

**Blocked by:** 02

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Extract the structural portion of auth::claims. Require exactly three dot-separated segments, decode only the middle segment with unpadded URL-safe Base64 and parse it as a JSON value. Do not add signature verification or require an object.
2. Return distinct failures for segment count, payload encoding and JSON. Map them in Roci to the existing DecodeError messages. Keep the subsequent character check in its current position and leave login untouched.
3. Expose the structural decoder for later login use. Preserve borrowed input, caller-owned trimming and error priority. Never include the token in diagnostics.

## Acceptance criteria

- [x] Test too few and too many segments, padded and invalid payloads, invalid JSON, valid scalar JSON and valid claims. Combine invalid outer characters with a bad payload to prove the payload error wins.
- [x] Run oke and instance tests. Verify the CLI still reports Not enough segments, Invalid payload padding and Invalid payload string for the corresponding failures.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Core owns structural token decoding: `roci_oci_core::token::decode_payload`
requires exactly three segments, decodes only the middle with unpadded
URL-safe Base64, parses any JSON value (no signature verification, no
object requirement), and returns distinct `DecodeError::{Segments,
PayloadEncoding, PayloadJson}` failures. `auth::claims` maps them to the
existing DecodeError messages and keeps the character check after decoding
in its original position; login untouched. Core gains serde_json 1
(preserve_order, same as root); lockfile only adds that edge.
Verified before commit, offline in loopback namespace: fmt --check,
clippy --workspace --all-targets -D warnings, core tests 39 passed
(incl. too few/many segments, padded/invalid payload, invalid JSON,
scalar JSON, valid claims, payload error beating outer characters),
roci lib 9 + bin 144, oke and instance integration suites pass.
Full release parity deferred to ticket 30.
