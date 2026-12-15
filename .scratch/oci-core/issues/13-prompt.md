# 13: Isolate passphrase prompting from key parsing

**What to build:** Encrypted key loading asks exactly once when needed and unattended plain-key loading remains silent.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Trace load, parse and password. Keep permission warning before file read, zeroizing storage, normalization and existing parse callers. Add a narrow internal way to supply a recording password callback for tests.
2. Separate key classification from password retrieval. Preserve trimming and trailing OCI_API_KEY removal, encrypted PKCS#8 prefix and exact second-line legacy marker. Classify before requesting any password.
3. Use configured values even when empty. Otherwise invoke the existing terminal prompt lazily only on encrypted branches. Keep text, EOF conversion and the current behavior for malformed encrypted input. No new crate dependency.

## Acceptance criteria

- [ ] Count calls for plain, malformed plain, configured, empty configured, encrypted PKCS#8, legacy, wrong password and EOF. Assert the prompt and exact EOF diagnostic.
- [ ] Run signer unit tests and interactive. Verify failures do not send requests, add retries or expose passphrases.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
