# 13: Isolate passphrase prompting from key parsing

**What to build:** Encrypted key loading asks exactly once when needed and unattended plain-key loading remains silent.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Trace load, parse and password. Keep permission warning before file read, zeroizing storage, normalization and existing parse callers. Add a narrow internal way to supply a recording password callback for tests.
2. Separate key classification from password retrieval. Preserve trimming and trailing OCI_API_KEY removal, encrypted PKCS#8 prefix and exact second-line legacy marker. Classify before requesting any password.
3. Use configured values even when empty. Otherwise invoke the existing terminal prompt lazily only on encrypted branches. Keep text, EOF conversion and the current behavior for malformed encrypted input. No new crate dependency.

## Acceptance criteria

- [x] Count calls for plain, malformed plain, configured, empty configured, encrypted PKCS#8, legacy, wrong password and EOF. Assert the prompt and exact EOF diagnostic.
- [x] Run signer unit tests and interactive. Verify failures do not send requests, add retries or expose passphrases.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Separated classification from password retrieval in src/signer.rs:
`classify` (encrypted PKCS#8 prefix, exact second-line legacy marker,
plain) runs on the trimmed/OCI_API_KEY-stripped text before any password
request; `parse_with` takes a narrow `&mut dyn FnMut` prompt callback so
tests can record prompts, and `parse` supplies rpassword::prompt_password
unchanged. Configured values (including empty) are used as-is; the
terminal prompt fires lazily exactly once on encrypted branches, with the
same text and EOF diagnostic; malformed encrypted input still prompts
first. Permission warning, zeroizing file storage and parse callers
unchanged; no new dependency.
New prompt_tests with a disposable OpenSSL key count prompts for plain
PKCS#8/PKCS#1, malformed plain, whitespace+marker, configured, empty
configured, encrypted PKCS#8, legacy, wrong password (passphrase absent
from error) and EOF (exact diagnostic).
Verified before commit (offline, loopback namespace): fmt --check,
clippy --workspace --all-targets -D warnings, core 24 passed, roci lib 9
+ bin 144 passed (signer:: 7), interactive 1 passed. Full release parity
deferred to ticket 30.
