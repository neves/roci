# 12: Construct signed requests in core

**What to build:** Ordinary, delegated and federation requests emit identical authorization headers and optional body digests.

**Blocked by:** 11

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move Request, its borrowed fields and sign_request as a unit alongside SigningKey. Move the recording-key cases from 10 without changing their expected bytes. Keep date production, target choice and retries in Roci.
2. Reject forbidden key identifiers before signing. Keep ASCII method lowering, date and target first, optional host then delegation, then length, content type and SHA-256 only for a present body. Preserve header spelling, order and quoting.
3. Route every existing signer caller through core including federation and transfers. Preserve the tuple result and exact error propagation. Do not compute a second digest or read a stream early.

## Acceptance criteria

- [ ] Run the full recording-key matrix, including failures, and verify existing federation tests remain active. Compare absent, empty and multibyte bodies by byte length.
- [ ] Run instance, oke, pkcs11, object_transfer and iam_smoke. Verify signed requests on loopback, including exclusion of the delegation token from federation.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
