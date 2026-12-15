# 25: Pin proxy validation order and redaction

**What to build:** A future transport move cannot expose proxy passwords or change which competing error users see.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Characterization tests

## Implementation order

1. Trace transport::proxied, client execution and setup bootstrap separately. Record the current order per caller. The helper parses the proxy before its own builder runs, while a caller may have built a separate agent earlier.
2. Add tests for invalid proxy plus missing bundle at the helper and CLI levels using temporary paths and synthetic credentials. Derive expected CLI precedence from the unmodified implementation. Do not force every path to match the helper.
3. Add valid proxy with invalid bundle and malformed proxy alone. Use loopback fixtures and assert no unexpected connections. Make this a test-only ticket with no production rearrangement.

## Acceptance criteria

- [ ] At the helper a malformed proxy yields Invalid proxy URL before bundle resolution. At each CLI entry assert exact status and diagnostics and absence of the synthetic password from both streams.
- [ ] Run transport and setup_bootstrap, including bad_proxy_does_not_leak_its_password. Confirm the successful proxy fixture still observes the intended host.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
