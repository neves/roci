# 25: Pin proxy validation order and redaction

**What to build:** A future transport move cannot expose proxy passwords or change which competing error users see.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Characterization tests

## Implementation order

1. Trace transport::proxied, client execution and setup bootstrap separately. Record the current order per caller. The helper parses the proxy before its own builder runs, while a caller may have built a separate agent earlier.
2. Add tests for invalid proxy plus missing bundle at the helper and CLI levels using temporary paths and synthetic credentials. Derive expected CLI precedence from the unmodified implementation. Do not force every path to match the helper.
3. Add valid proxy with invalid bundle and malformed proxy alone. Use loopback fixtures and assert no unexpected connections. Make this a test-only ticket with no production rearrangement.

## Acceptance criteria

- [x] At the helper a malformed proxy yields Invalid proxy URL before bundle resolution. At each CLI entry assert exact status and diagnostics and absence of the synthetic password from both streams.
- [x] Run transport and setup_bootstrap, including bad_proxy_does_not_leak_its_password. Confirm the successful proxy fixture still observes the intended host.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Test-only; no production rearrangement. Recorded order per caller:
the `transport::proxied` helper parses the proxy before resolving its
bundle (malformed proxy + missing bundle yields exactly
"Invalid proxy URL", no address/password); service execution builds the
direct agent first, so bundle errors win over proxy errors there;
setup bootstrap goes straight to the helper, so proxy errors win there.
Added helper unit tests (malformed proxy + missing bundle, valid proxy
+ missing bundle), a service-CLI test (invalid proxy + missing bundle,
valid proxy + invalid bundle, valid proxy + missing bundle; status 1,
exact bundle diagnostics, password absent from both streams), and a
bootstrap-CLI test (invalid proxy + missing bundle, valid proxy +
missing bundle; status 1, no password, no config published). Existing
bad_proxy_does_not_leak_its_password and the successful proxy fixture
(ca_bundle_priority_and_untrusted_server) still pass. Verified offline
in the loopback namespace before committing: fmt --check, clippy
--workspace --all-targets -D warnings, core (45), --bin roci --lib
(10+152), transport (6), setup_bootstrap (10). Full parity deferred
to ticket 30.
