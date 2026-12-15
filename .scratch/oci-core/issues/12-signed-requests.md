# 12: Construct signed requests in core

**What to build:** Ordinary, delegated and federation requests emit identical authorization headers and optional body digests.

**Blocked by:** 11

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move Request, its borrowed fields and sign_request as a unit alongside SigningKey. Move the recording-key cases from 10 without changing their expected bytes. Keep date production, target choice and retries in Roci.
2. Reject forbidden key identifiers before signing. Keep ASCII method lowering, date and target first, optional host then delegation, then length, content type and SHA-256 only for a present body. Preserve header spelling, order and quoting.
3. Route every existing signer caller through core including federation and transfers. Preserve the tuple result and exact error propagation. Do not compute a second digest or read a stream early.

## Acceptance criteria

- [x] Run the full recording-key matrix, including failures, and verify existing federation tests remain active. Compare absent, empty and multibyte bodies by byte length.
- [x] Run instance, oke, pkcs11, object_transfer and iam_smoke. Verify signed requests on loopback, including exclusion of the delegation token from federation.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Moved `Request` and `sign_request` into `roci_oci_core::signing` alongside
SigningKey, unchanged: forbidden key identifiers rejected before signing,
ASCII method lowering, date/target first, optional host then delegation,
then content-length/content-type/x-content-sha256 only for a present body.
`crate::signer::{Request, sign_request, SigningKey}` re-export core, so
federation, attempt loop, transfers, resource, bootstrap callers route
through core with no call-site changes; date production, target choice and
retries stay in Roci. Recording-key matrix and federation tests moved to
core with identical expected bytes, plus a multibyte-body case asserting
byte length (6) and digest.
Verified before commit (offline, loopback namespace): fmt --check,
clippy --workspace --all-targets -D warnings, core 24 passed, roci lib 9
+ bin 138 passed, instance 7, oke 4, pkcs11 2 (SoftHSM case still returns
early, unavailable here), object_transfer 40, iam_smoke 3 passed/1
ignored. Full release parity deferred to ticket 30.
