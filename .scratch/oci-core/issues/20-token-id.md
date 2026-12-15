# 20: Share signing identities without changing renewal

**What to build:** Valid tokens produce the same signing key ID while expired profile and direct tokens follow their distinct paths.

**Blocked by:** 19

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move the valid-token ST$ prefix construction into core alongside the request expiry decision. Represent expiry separately from decoding failure. Keep original token bytes without extra normalization.
2. Adapt auth::session so expired profile credentials still return the existing empty option to the renewal flow. Keep path expansion, existence checks, permission warnings, file reads and trimming in the CLI.
3. Keep token_id mapping expiry to Expired security token for instance, resource and OKE credentials. Trace all consumers and ensure none accidentally start interactive renewal. Do not move auth-mode selection.

## Acceptance criteria

- [x] Assert the exact ID for valid synthetic input, expiry at both adapters, missing exp, malformed input and unchanged profile-file errors. No token appears in an error.
- [x] Run renew, instance, oke and relevant resource-principal tests. Confirm successful renewal stops before the original operation and direct expiry never prompts.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Core adds `token::signing_identity(token, now)` returning
`SigningIdentity::{Valid(ST$<original token>), Expired}` or
`IdentityError::{Decode, InvalidExpiry}`, so expiry is represented
separately from decoding failure. Roci adapters keep their distinct
paths: `auth::session` still returns the empty option on expiry for the
renewal flow (path expansion, existence, permission warnings, reads and
trimming unchanged), while `auth::token_id` still maps expiry to
`Expired security token` for instance/resource/OKE with no interactive
renewal. Decode/KeyError diagnostics unchanged via one shared message
mapping; auth-mode selection not moved.
Verified before commit, offline in loopback namespace: fmt --check,
clippy --workspace --all-targets -D warnings, core tests 42 passed
(exact ST$ ID, expiry, missing exp, malformed input, token absent from
error), roci lib 9 + bin 146 (incl. new adapter tests: direct expiry vs
renewal option, unchanged profile-file errors), renew/instance
(incl. resource-principal)/oke integration suites pass.
Full release parity deferred to ticket 30.
