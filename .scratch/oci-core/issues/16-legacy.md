# 16: Decode legacy encrypted RSA keys in core

**What to build:** Existing traditional encrypted RSA PEM files continue to sign with the same password handling.

**Blocked by:** 14

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move decrypt_legacy alone behind a core function taking normalized text and the selected password. Retain detection and prompting in Roci. Use the locked crypto dependencies without broadening accepted formats.
2. Preserve the exact DEK-Info prefix, 32 hex digits, big-endian IV conversion, payload collection, standard Base64, the existing two MD5 rounds with the first eight IV bytes, AES-256-CBC and PKCS#7 unpadding.
3. Keep zeroizing key and ciphertext buffers, PKCS#1 conversion and one bad-password diagnostic. Avoid logging secrets or adding a legacy writer. Wire only this branch and check dependencies still needed by the sibling PKCS#8 branch.

## Acceptance criteria

- [ ] Test a valid disposable legacy fixture, wrong password, unsupported header, invalid IV length and hex, corrupt Base64, padding and bad DER. Match the original public key or failure text.
- [ ] Run signer and interactive tests. Confirm a configured password suppresses prompting and malformed encrypted input retains the prompt order from 13.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
