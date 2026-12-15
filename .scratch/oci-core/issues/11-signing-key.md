# 11: Share the signing key interface and RSA implementation

**What to build:** Software keys and the CLI’s PKCS#11 token still sign through the same interface.

**Blocked by:** 02, 10

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move SigningKey, its Send bound, the ring RSA implementation and private signature encoder together. Define the trait in core so Rust permits the implementation for the external RSA type. Preserve the boxed error type exactly.
2. Keep Token and its trait implementation in Roci, where Token is local. Re-export the core trait at the existing signer import and compile all dynamic key users. Keep cryptoki, PIN prompts and module loading outside core.
3. Preserve modulus-sized buffers, system randomness, RSA PKCS#1 SHA-256, standard Base64 and failure text. Move encoder tests with the implementation. Leave Request and sign_request in Roci.

## Acceptance criteria

- [ ] Test known bytes and failing encoder. Verify a real temporary RSA signature with its public key. The recording key from 10 still works through the shared trait.
- [ ] Run signer, instance and pkcs11 tests. Exercise the temporary SoftHSM case using the repository fixture when available and record any missing prerequisite.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
