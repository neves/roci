# 09: Validate service origins in core

**What to build:** An explicit endpoint is accepted or rejected at the same point before a request leaves Roci.

**Blocked by:** 08

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move endpoint::endpoint to core using the existing URL parser and target setter. Keep parser failures distinct from the custom invalid-origin diagnostic.
2. Retain HTTPS and the exact HTTP host allowlist for localhost, IPv4 loopback and bracketed IPv6 loopback. Preserve port handling and checks for root path, query, fragment, username and password after parsing.
3. Wire initial, polling and namespace paths through the same validator. Preserve current fallback behavior. Do not apply new validation to unrelated metadata or callback URLs.

## Acceptance criteria

- [x] Test valid HTTPS and each loopback form with ports. Reject external HTTP, non-root paths, credentials, query, fragment, unsupported schemes and malformed URLs with baseline errors.
- [x] Run endpoint tests and transport. Verify explicit polling stays on the loopback server and invalid origins produce no outbound service request.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Origin validation moved to `roci_oci_core::url::endpoint`, returning a
distinct `OriginError::Parse` for parser failures vs
`OriginError::Invalid` with the unchanged diagnostic
"expected an HTTPS origin or loopback HTTP origin". HTTPS plus the exact
HTTP loopback allowlist (localhost, 127.0.0.1, [::1]), port handling,
root-path/query/fragment/username/password checks all preserved.
`crate::endpoint::endpoint` remains as the Roci adapter used by initial,
polling and namespace paths with existing fallback behavior; no new
validation on metadata/callback URLs. Verified offline before commit:
fmt clean; clippy both packages `--all-targets -D warnings` clean;
`cargo test -p roci-oci-core` 13 passed (valid HTTPS and each loopback
form with ports; external HTTP, non-root path, credentials, query,
fragment, unsupported scheme and malformed URL rejected with baseline
errors); `--bin roci --lib` 9+141 passed; `--test transport` 5 passed
(explicit polling stays on loopback). Full release parity deferred to
ticket 30.
