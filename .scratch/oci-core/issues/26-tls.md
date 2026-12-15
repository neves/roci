# 26: Build TLS trust from selected certificates in core

**What to build:** Service and OKE clients keep their existing certificate trust and rejection behavior.

**Blocked by:** 02, 24

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Move the TLS configuration construction to core with matching ureq TLS features and rustls-pki-types. Accept an already selected path or parsed certificate input. Retain CLI environment lookup, path expansion and missing-file diagnostics in Roci.
2. Preserve PEM iteration errors, an initially empty root store, counting accepted roots and invalid CA certificate bundle when none are usable. Keep the locked ring provider, safe protocol versions and no client authentication.
3. Wire both the normal builder and direct OKE TLS caller without adding environment fallback to OKE. Keep the original default trust behavior when no bundle is selected. Do not disable certificate checks.

## Acceptance criteria

- [x] Exercise temporary trusted and untrusted loopback servers, empty roots, invalid PEM and a bundle with a usable root. Distinguish missing file, parse error and zero accepted roots.
- [x] Run transport and oke. Verify a custom CA succeeds only for the matching server and failures occur before credential exchange where applicable.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Moved TLS trust construction to `roci_oci_core::http::tls_config(path)`
with matching ureq 2.12 tls features and rustls-pki-types; core gained
ureq (same version/features) and an rcgen dev-dependency for tests, and
the now-unused direct rustls-pki-types dependency was removed from roci.
Lockfile delta is dependency edges only. PEM iteration errors, empty
root store, accepted-root counting, "invalid CA certificate bundle" on
zero usable roots, ring provider, safe protocol versions and no client
auth are preserved verbatim. CLI retains bundle selection (24), path
expansion and missing-file diagnostics; `transport::tls` is a thin
adapter so the OKE caller keeps its own path with no environment
fallback, and no-bundle default trust is unchanged. New core tests:
usable root builds, empty bundle is zero-roots, invalid PEM is a parse
error, missing file is a wrapped I/O error. Verified offline in the
loopback namespace before committing: fmt --check, clippy --workspace
--all-targets -D warnings, core (49), --bin roci --lib (10+152),
transport (6, custom CA trusted/untrusted loopback), oke (4). Full
parity deferred to ticket 30.
