# 09: Validate service origins in core

**What to build:** An explicit endpoint is accepted or rejected at the same point before a request leaves Roci.

**Blocked by:** 08

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move endpoint::endpoint to core using the existing URL parser and target setter. Keep parser failures distinct from the custom invalid-origin diagnostic.
2. Retain HTTPS and the exact HTTP host allowlist for localhost, IPv4 loopback and bracketed IPv6 loopback. Preserve port handling and checks for root path, query, fragment, username and password after parsing.
3. Wire initial, polling and namespace paths through the same validator. Preserve current fallback behavior. Do not apply new validation to unrelated metadata or callback URLs.

## Acceptance criteria

- [ ] Test valid HTTPS and each loopback form with ports. Reject external HTTP, non-root paths, credentials, query, fragment, unsupported schemes and malformed URLs with baseline errors.
- [ ] Run endpoint tests and transport. Verify explicit polling stays on the loopback server and invalid origins produce no outbound service request.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
