# 15: Decode encrypted PKCS#8 keys in core

**What to build:** Configured and interactively supplied passwords unlock the same PKCS#8 keys as before.

**Blocked by:** 14

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move decrypt_pkcs8 alone. Accept normalized PEM and an already selected borrowed password. Keep the classifier and password acquisition from 13 in Roci. Use the existing pkcs8 encryption and PEM features.
2. Retain SecretDocument parsing, encrypted-document conversion, decryption and ring key conversion in order. Map each failure to the existing common bad-password diagnostic at the CLI seam. Preserve secret lifetimes.
3. Connect only the encrypted PKCS#8 branch. Leave legacy decoding, plain parsing, key generation and password derivation parameters unchanged. Avoid adding password or PEM content to errors.

## Acceptance criteria

- [ ] Use a temporary encrypted key to compare public keys on success. Test incorrect password, malformed envelope and invalid decrypted key. Assert the same diagnostic and no fallback or repeated prompt.
- [ ] Run signer, interactive and setup tests. Verify configured passwords bypass the terminal and EOF happens before decryption.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
