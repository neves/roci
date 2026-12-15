# 14: Decode unencrypted RSA keys in core

**What to build:** Plain PKCS#1 and PKCS#8 keys still authenticate without touching the terminal.

**Blocked by:** 02, 13

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move only the plain PEM-to-ring-key conversion behind a narrow core function. Pass normalized text from the classifier in 13. Keep file access, warnings, trailing marker removal and encrypted dispatch unchanged.
2. Retain PrivateKeyDer parsing, the correct DER constructor per variant, original PEM errors, expected-an-RSA-key rejection for unsupported variants and invalid-RSA rejection for bad DER. Preserve the existing return type.
3. Wire the plain branch for file and in-memory callers. Avoid a second key type, copies of the PEM, or a dependency on the CLI signer trait. Keep both encrypted branches working independently.

## Acceptance criteria

- [x] Generate temporary keys in both encodings and compare public keys. Test whitespace and the OCI marker through the CLI adapter, malformed PEM, unsupported key kind and bad DER. Prompt count stays zero.
- [x] Run signer, iam_smoke and instance. Verify a signed request with a temporary key and no prompt or new stderr.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Moved plain PEM-to-ring-key conversion to `roci_oci_core::keys::plain`,
taking normalized text from the ticket-13 classifier; file access,
permission warnings, OCI_API_KEY marker removal, prompting and encrypted
dispatch stay in Roci. PrivateKeyDer parsing, per-variant DER
constructors, original PEM errors, "expected an RSA private key" for
unsupported variants and "invalid RSA private key" for bad DER preserved;
return type unchanged (ring RsaKeyPair). Core gains rustls-pki-types 1
with the std feature (previously unified via ureq in roci; lockfile delta
is only the new edge). Root keeps rustls-pki-types for transport.
Core tests generate a temporary key in both encodings and compare public
keys, plus malformed PEM, unsupported EC kind and bad DER; CLI prompt
tests confirm whitespace/marker handling with zero prompts.
Verified before commit (offline, loopback namespace): fmt --check,
clippy --workspace --all-targets -D warnings, core 28 passed, roci lib 9
+ bin 144 passed, iam_smoke 3 passed/1 ignored, instance 7 passed. Full
release parity deferred to ticket 30.
