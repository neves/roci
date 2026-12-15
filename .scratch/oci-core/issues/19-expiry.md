# 19: Determine request token expiry at a controlled time

**What to build:** The same request token remains usable at its exact expiry second and expires one second later.

**Blocked by:** 18

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Extract a core decision over decoded claims and a supplied integer UTC timestamp. Retain the JSON signed-integer conversion and distinguish missing or noninteger exp from an expired token.
2. Wire valid_id to decode first, preserve the existing clock read point after successful expiry extraction, and use the strict greater-than comparison. A lazy time supplier is acceptable. Keep ST$ formatting and renewal policy in Roci for now.
3. Map invalid exp to the existing KeyError diagnostic. Leave login untouched because its comparison differs. Do not add clock skew, rounding, sleeps or wall-clock-dependent assertions.

## Acceptance criteria

- [x] With exp fixed at 100 test seconds 99, 100 and 101. Check absent, null, string, fractional and out-of-range exp plus malformed payload precedence.
- [x] Run renew, instance and oke. Verify a declined expired session still sends no service request.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Core adds `token::request_token_expired(claims, now)` returning
`Result<bool, InvalidExpiry>`: signed-integer `exp` extraction first
(missing/noninteger/out-of-range is `InvalidExpiry`, distinct from
expired), lazy time supplier invoked only after successful extraction,
strict `now > exp` comparison. `valid_id` decodes first, supplies the
system clock at the original read point, maps `InvalidExpiry` to the
existing `KeyError: 'exp'`; ST$ formatting and renewal stay in Roci for
ticket 20, login untouched (its comparison differs).
Verified before commit, offline in loopback namespace: fmt --check,
clippy --workspace --all-targets -D warnings, core tests 41 passed
(exp=100 at 99/100/101, absent/null/string/fractional/out-of-range exp,
clock not read on invalid exp, malformed payload precedence), roci
lib 9 + bin 144, renew/instance/oke integration suites pass.
Full release parity deferred to ticket 30.
