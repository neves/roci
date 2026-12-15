# 22: Reuse structural token decoding for login

**What to build:** Browser login reads the shared payload decoder and keeps its own three malformed-token messages.

**Blocked by:** 17

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Locate the login claims helper. Substitute the structural decoder from 17 for its segment, Base64 and JSON operations. Do not call the request-token validator or require ticket 18.
2. Map count, encoding and JSON failures in order to Malformed security token, Malformed security token payload and Invalid token claims. Preserve the post-decode clock read and combined character and expiry check.
3. Keep tenant and user extraction, callback handling, nonce checks, listener lifetime and token zeroization unchanged. Check remaining Base64 uses before removing imports.

## Acceptance criteria

- [ ] Test all three malformed cases and mixed faults. Valid JSON with a forbidden outer character reaches Invalid or expired security token. Keep synthetic test tokens local.
- [ ] Run login unit tests, setup_bootstrap and renew. Verify failed login publishes no session files and valid login still returns the expected identifiers.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
