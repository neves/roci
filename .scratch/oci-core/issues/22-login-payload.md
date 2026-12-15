# 22: Reuse structural token decoding for login

**What to build:** Browser login reads the shared payload decoder and keeps its own three malformed-token messages.

**Blocked by:** 17

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Locate the login claims helper. Substitute the structural decoder from 17 for its segment, Base64 and JSON operations. Do not call the request-token validator or require ticket 18.
2. Map count, encoding and JSON failures in order to Malformed security token, Malformed security token payload and Invalid token claims. Preserve the post-decode clock read and combined character and expiry check.
3. Keep tenant and user extraction, callback handling, nonce checks, listener lifetime and token zeroization unchanged. Check remaining Base64 uses before removing imports.

## Acceptance criteria

- [x] Test all three malformed cases and mixed faults. Valid JSON with a forbidden outer character reaches Invalid or expired security token. Keep synthetic test tokens local.
- [x] Run login unit tests, setup_bootstrap and renew. Verify failed login publishes no session files and valid login still returns the expected identifiers.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Browser login's claims helper now uses core `token::decode_payload`
(structural only, not the request-token validator), mapping segment,
encoding and JSON failures in order to `Malformed security token`,
`Malformed security token payload` and `Invalid token claims`. Post-decode
clock read, combined character/expiry check, tenant/user extraction,
callback handling, nonce checks, listener lifetime and token zeroization
unchanged; Base64 imports remain for JWK encoding.
Verified before commit, offline in loopback namespace: fmt --check,
clippy --workspace --all-targets -D warnings, core tests 44 passed, roci
lib 10 + bin 146 (incl. new login unit test: all three malformed
messages, mixed faults, valid JSON with forbidden outer character
reaching `Invalid or expired security token`), setup_bootstrap (9) and
renew integration suites pass. Full release parity deferred to ticket 30.
