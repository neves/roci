# 23: Validate login expiry and identity in core

**What to build:** A browser session accepts only the same fresh tokens and safe tenant and user identifiers.

**Blocked by:** 22

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move post-decode login validation to core, taking the original token, decoded claims and supplied UTC second. Leave message presentation and callback orchestration in Roci. Keep this callable without the request-token tickets.
2. Preserve the character allowlist and signed exp default of zero. Reject exp less than or equal to now. Map either failure to Invalid or expired security token before checking identifiers. Reuse a character predicate if present without coupling expiry policies.
3. Validate tenant first and sub second as nonempty ASCII alphanumeric strings with dot, hyphen and underscore also allowed. Return tenant then user. Keep Invalid tenant and Invalid user distinct and preserve the zeroizing token owner.

## Acceptance criteria

- [x] Test fixed times before, at and after expiry, missing or malformed exp, invalid token characters, both identifiers missing, empty, non-string or forbidden identifiers and a valid pair.
- [x] Run setup_bootstrap and renew. Confirm rejected claims never publish credentials and success preserves profile contents and callback sequencing.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Core adds `token::validate_login(token, claims, now)` returning
`(tenant, user)` or `LoginError::{InvalidOrExpired, InvalidTenant,
InvalidUser}`: shared character predicate, signed `exp` default zero,
login-specific `exp <= now` rejection (not unified with request-token
strict-greater), character/expiry failure before identifiers, tenant
validated before `sub`, both nonempty ASCII alphanumeric plus `.-_`.
Login adapter keeps message presentation, post-decode clock read,
callback orchestration and the zeroizing token owner.
Verified before commit, offline in loopback namespace: fmt --check,
clippy --workspace --all-targets -D warnings, core tests 45 passed
(fixed times before/at/after expiry, missing/malformed exp, invalid
token characters, missing/empty/non-string/forbidden identifiers,
tenant-first order, valid pair), roci lib 10 + bin 146,
setup_bootstrap (9) and renew integration suites pass.
Full release parity deferred to ticket 30.
