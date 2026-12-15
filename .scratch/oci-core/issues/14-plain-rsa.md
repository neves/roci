# 14: Decode unencrypted RSA keys in core

**What to build:** Plain PKCS#1 and PKCS#8 keys still authenticate without touching the terminal.

**Blocked by:** 02, 13

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move only the plain PEM-to-ring-key conversion behind a narrow core function. Pass normalized text from the classifier in 13. Keep file access, warnings, trailing marker removal and encrypted dispatch unchanged.
2. Retain PrivateKeyDer parsing, the correct DER constructor per variant, original PEM errors, expected-an-RSA-key rejection for unsupported variants and invalid-RSA rejection for bad DER. Preserve the existing return type.
3. Wire the plain branch for file and in-memory callers. Avoid a second key type, copies of the PEM, or a dependency on the CLI signer trait. Keep both encrypted branches working independently.

## Acceptance criteria

- [ ] Generate temporary keys in both encodings and compare public keys. Test whitespace and the OCI marker through the CLI adapter, malformed PEM, unsupported key kind and bad DER. Prompt count stays zero.
- [ ] Run signer, iam_smoke and instance. Verify a signed request with a temporary key and no prompt or new stderr.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
