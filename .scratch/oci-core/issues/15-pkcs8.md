# 15: Decode encrypted PKCS#8 keys in core

**What to build:** Configured and interactively supplied passwords unlock the same PKCS#8 keys as before.

**Blocked by:** 14

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move decrypt_pkcs8 alone. Accept normalized PEM and an already selected borrowed password. Keep the classifier and password acquisition from 13 in Roci. Use the existing pkcs8 encryption and PEM features.
2. Retain SecretDocument parsing, encrypted-document conversion, decryption and ring key conversion in order. Map each failure to the existing common bad-password diagnostic at the CLI seam. Preserve secret lifetimes.
3. Connect only the encrypted PKCS#8 branch. Leave legacy decoding, plain parsing, key generation and password derivation parameters unchanged. Avoid adding password or PEM content to errors.

## Acceptance criteria

- [x] Use a temporary encrypted key to compare public keys on success. Test incorrect password, malformed envelope and invalid decrypted key. Assert the same diagnostic and no fallback or repeated prompt.
- [x] Run signer, interactive and setup tests. Verify configured passwords bypass the terminal and EOF happens before decryption.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Moved decrypt_pkcs8 to `roci_oci_core::keys::encrypted_pkcs8(pem,
password)`, returning a detail-free `DecryptError`; the CLI seam maps
every failure stage to the existing BAD_PASSWORD diagnostic, so no
password or PEM content reaches errors. SecretDocument parsing,
encrypted-document conversion, decryption and ring conversion order and
secret lifetimes preserved. Classifier/password acquisition stay in Roci;
only the encrypted PKCS#8 branch rewired. Core gains pkcs8 0.10 with
encryption+pem features (lockfile delta: only the new edge); root keeps
pkcs8 for existing test downcasts.
Core tests: temporary encrypted key decodes to the same public key,
wrong password, malformed envelope, and encrypted non-RSA (EC) key all
fail with DecryptError. CLI prompt tests confirm configured passwords
bypass the terminal and EOF precedes decryption.
Verified before commit (offline, loopback namespace): fmt --check,
clippy --workspace --all-targets -D warnings, core 31 passed, roci lib 9
+ bin 144 passed, interactive 1, setup 58 passed. Full release parity
deferred to ticket 30.
