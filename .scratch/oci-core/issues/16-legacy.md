# 16: Decode legacy encrypted RSA keys in core

**What to build:** Existing traditional encrypted RSA PEM files continue to sign with the same password handling.

**Blocked by:** 14

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move decrypt_legacy alone behind a core function taking normalized text and the selected password. Retain detection and prompting in Roci. Use the locked crypto dependencies without broadening accepted formats.
2. Preserve the exact DEK-Info prefix, 32 hex digits, big-endian IV conversion, payload collection, standard Base64, the existing two MD5 rounds with the first eight IV bytes, AES-256-CBC and PKCS#7 unpadding.
3. Keep zeroizing key and ciphertext buffers, PKCS#1 conversion and one bad-password diagnostic. Avoid logging secrets or adding a legacy writer. Wire only this branch and check dependencies still needed by the sibling PKCS#8 branch.

## Acceptance criteria

- [x] Test a valid disposable legacy fixture, wrong password, unsupported header, invalid IV length and hex, corrupt Base64, padding and bad DER. Match the original public key or failure text.
- [x] Run signer and interactive tests. Confirm a configured password suppresses prompting and malformed encrypted input retains the prompt order from 13.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Moved decrypt_legacy to `roci_oci_core::keys::legacy_encrypted(pem,
password)` returning detail-free DecryptError; CLI seam maps to the one
BAD_PASSWORD diagnostic. Exact DEK-Info prefix, 32 hex digits, big-endian
IV, payload collection, standard Base64, two MD5 EVP_BytesToKey rounds
with first eight IV bytes, AES-256-CBC, PKCS#7 unpadding, zeroizing key
and ciphertext buffers, and PKCS#1 conversion preserved. Detection and
prompting stay in Roci; only the legacy branch rewired, no legacy writer
added. Core gains aes/cbc/md-5/zeroize at existing versions (lockfile
delta: only new edges); root aes/cbc move to dev-dependencies (only
iam_smoke test uses them now), md-5/zeroize remain root deps.
Core tests: disposable OpenSSL legacy fixture decodes to the original
public key; wrong password, unsupported DEK-Info cipher, short IV,
non-hex IV, missing DEK-Info, corrupt Base64, bad padding payload, and
validly-encrypted non-DER plaintext all fail. CLI prompt tests confirm
configured password suppresses prompting and malformed legacy input
prompts first.
Verified before commit (offline, loopback namespace): fmt --check,
clippy --workspace --all-targets -D warnings, core 35 passed, roci lib 9
+ bin 144 passed, interactive 1, iam_smoke 3 passed/1 ignored. Full
release parity deferred to ticket 30.
