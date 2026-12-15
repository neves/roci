# 26: Build TLS trust from selected certificates in core

**What to build:** Service and OKE clients keep their existing certificate trust and rejection behavior.

**Blocked by:** 02, 24

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Move the TLS configuration construction to core with matching ureq TLS features and rustls-pki-types. Accept an already selected path or parsed certificate input. Retain CLI environment lookup, path expansion and missing-file diagnostics in Roci.
2. Preserve PEM iteration errors, an initially empty root store, counting accepted roots and invalid CA certificate bundle when none are usable. Keep the locked ring provider, safe protocol versions and no client authentication.
3. Wire both the normal builder and direct OKE TLS caller without adding environment fallback to OKE. Keep the original default trust behavior when no bundle is selected. Do not disable certificate checks.

## Acceptance criteria

- [ ] Exercise temporary trusted and untrusted loopback servers, empty roots, invalid PEM and a bundle with a usable root. Distinguish missing file, parse error and zero accepted roots.
- [ ] Run transport and oke. Verify a custom CA succeeds only for the matching server and failures occur before credential exchange where applicable.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
