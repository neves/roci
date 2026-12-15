# 11: Share the signing key interface and RSA implementation

**What to build:** Software keys and the CLI’s PKCS#11 token still sign through the same interface.

**Blocked by:** 02, 10

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move SigningKey, its Send bound, the ring RSA implementation and private signature encoder together. Define the trait in core so Rust permits the implementation for the external RSA type. Preserve the boxed error type exactly.
2. Keep Token and its trait implementation in Roci, where Token is local. Re-export the core trait at the existing signer import and compile all dynamic key users. Keep cryptoki, PIN prompts and module loading outside core.
3. Preserve modulus-sized buffers, system randomness, RSA PKCS#1 SHA-256, standard Base64 and failure text. Move encoder tests with the implementation. Leave Request and sign_request in Roci.

## Acceptance criteria

- [x] Test known bytes and failing encoder. Verify a real temporary RSA signature with its public key. The recording key from 10 still works through the shared trait.
- [x] Run signer, instance and pkcs11 tests. Exercise the temporary SoftHSM case using the repository fixture when available and record any missing prerequisite.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Moved `SigningKey` (with Send bound and boxed error type), the ring
`RsaKeyPair` implementation, and `encode_signature` to
`roci_oci_core::signing`; `crate::signer::SigningKey` re-exports the core
trait so all dynamic users (attempt loop, transfers, PKCS#11 Token which
stays in Roci) compile unchanged. Modulus-sized buffer, SystemRandom,
RSA PKCS#1 SHA-256, standard Base64 and "RSA signing failed" preserved.
Encoder tests moved to core, plus a new core test verifying a temporary
2048-bit RSA signature against its public key (dev-deps rand/rsa at the
existing versions; lockfile delta is only those two edges). Recording-key
tests from 10 still pass through the shared trait. Request/sign_request
remain in Roci for ticket 12.
Verified before commit (offline, loopback namespace): fmt --check,
clippy --workspace --all-targets -D warnings, core 16 passed, roci lib 9
+ bin 145 passed, instance 7 passed, pkcs11 2 passed — but SoftHSM is not
installed on this machine, so signs_with_a_temporary_software_token
returned early ("SoftHSM unavailable"); that case is NOT verified here.
Full release parity deferred to ticket 30.
