# 23: Validate login expiry and identity in core

**What to build:** A browser session accepts only the same fresh tokens and safe tenant and user identifiers.

**Blocked by:** 22

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move post-decode login validation to core, taking the original token, decoded claims and supplied UTC second. Leave message presentation and callback orchestration in Roci. Keep this callable without the request-token tickets.
2. Preserve the character allowlist and signed exp default of zero. Reject exp less than or equal to now. Map either failure to Invalid or expired security token before checking identifiers. Reuse a character predicate if present without coupling expiry policies.
3. Validate tenant first and sub second as nonempty ASCII alphanumeric strings with dot, hyphen and underscore also allowed. Return tenant then user. Keep Invalid tenant and Invalid user distinct and preserve the zeroizing token owner.

## Acceptance criteria

- [ ] Test fixed times before, at and after expiry, missing or malformed exp, invalid token characters, both identifiers missing, empty, non-string or forbidden identifiers and a valid pair.
- [ ] Run setup_bootstrap and renew. Confirm rejected claims never publish credentials and success preserves profile contents and callback sequencing.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
