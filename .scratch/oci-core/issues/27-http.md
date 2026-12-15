# 27: Apply HTTP client defaults in core

**What to build:** Requests still use separate connect and read timeouts, no automatic redirects and the chosen TLS configuration.

**Blocked by:** 26

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Extract a core builder taking resolved duration values and optional TLS configuration. Preserve the locked ureq dependency and features. Keep a builder result so setup can still customize it before building.
2. Set redirects to zero, apply connect and read durations in their original positions and attach custom TLS only when present. Preserve any observable order of bundle selection and errors at each CLI call site.
3. Trace shared client, bootstrap and release check callers. Keep their supplied values, additional settings, agent lifetimes, retry policies and proxy attachment unchanged. Leave unrelated metadata clients alone.

## Acceptance criteria

- [x] Test a loopback redirect with a counted destination that must receive no automatic follow-up. Check unequal timeout values with the existing timeout fixtures. Avoid fragile exact elapsed-time assertions.
- [x] Run transport, setup_bootstrap and update and replay --connection-timeout. Verify custom CA success and default trust failure still match.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Extracted `roci_oci_core::http::builder(timeouts, Option<tls>)`:
redirects(0), timeout_connect then timeout_read in original positions,
TLS attached only when present, builder returned for caller
customization (bootstrap try_proxy_from_env unchanged). CLI
`builder_with` keeps bundle selection, expansion, missing-file and TLS
error order, then delegates; shared client, bootstrap and release-check
callers keep their timeout values, agent lifetimes and proxy handling.
OKE cluster agent (overall 30s timeout) and other metadata clients
untouched. Core gained a tiny_http dev-dependency; lockfile delta is
that edge only. New core loopback test: a 302 response is returned and
the redirect target receives no request. Verified offline in the
loopback namespace before committing: fmt --check, clippy --workspace
--all-targets -D warnings, core (50), --bin roci --lib (10+152),
transport (6, custom CA success/default trust failure),
setup_bootstrap (10), update (4), and release replay of
--connection-timeout (timeout-slow-headers, timeout-zero,
timeout-negative, timeout-bad, timeout-read all PASS). Full parity
deferred to ticket 30.
