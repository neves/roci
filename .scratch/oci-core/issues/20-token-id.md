# 20: Share signing identities without changing renewal

**What to build:** Valid tokens produce the same signing key ID while expired profile and direct tokens follow their distinct paths.

**Blocked by:** 19

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move the valid-token ST$ prefix construction into core alongside the request expiry decision. Represent expiry separately from decoding failure. Keep original token bytes without extra normalization.
2. Adapt auth::session so expired profile credentials still return the existing empty option to the renewal flow. Keep path expansion, existence checks, permission warnings, file reads and trimming in the CLI.
3. Keep token_id mapping expiry to Expired security token for instance, resource and OKE credentials. Trace all consumers and ensure none accidentally start interactive renewal. Do not move auth-mode selection.

## Acceptance criteria

- [ ] Assert the exact ID for valid synthetic input, expiry at both adapters, missing exp, malformed input and unchanged profile-file errors. No token appears in an error.
- [ ] Run renew, instance, oke and relevant resource-principal tests. Confirm successful renewal stops before the original operation and direct expiry never prompts.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
