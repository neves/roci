# 18: Validate request token characters in core

**What to build:** All request-token consumers reject unsupported bytes after decoding with the same observable errors.

**Blocked by:** 17

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Add a core character predicate using the exact ASCII alphanumeric plus hyphen, underscore and dot allowlist. Apply it after structural decoding in a request-claims function. Keep the raw decoder independently available for login.
2. Map the extra failure to DecodeError: Invalid token encoding in the CLI adapter. Route auth::claims callers, including OKE service tokens, through the new path. Retain trimming only where callers already trim.
3. Keep expiry, tenant checks and renewal outside this function. Do not change delegation-file validation or assume a successful decode verifies a signature.

## Acceptance criteria

- [ ] Cover forbidden characters in header and signature, non-ASCII, valid punctuation, empty outer segments and competing decode failures. A structurally valid token without exp still decodes at this stage.
- [ ] Run oke, instance and renew tests. Confirm malformed service tokens fail at the same point before exchange.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
