# 27: Apply HTTP client defaults in core

**What to build:** Requests still use separate connect and read timeouts, no automatic redirects and the chosen TLS configuration.

**Blocked by:** 26

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Extract a core builder taking resolved duration values and optional TLS configuration. Preserve the locked ureq dependency and features. Keep a builder result so setup can still customize it before building.
2. Set redirects to zero, apply connect and read durations in their original positions and attach custom TLS only when present. Preserve any observable order of bundle selection and errors at each CLI call site.
3. Trace shared client, bootstrap and release check callers. Keep their supplied values, additional settings, agent lifetimes, retry policies and proxy attachment unchanged. Leave unrelated metadata clients alone.

## Acceptance criteria

- [ ] Test a loopback redirect with a counted destination that must receive no automatic follow-up. Check unequal timeout values with the existing timeout fixtures. Avoid fragile exact elapsed-time assertions.
- [ ] Run transport, setup_bootstrap and update and replay --connection-timeout. Verify custom CA success and default trust failure still match.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
