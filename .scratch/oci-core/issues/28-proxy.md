# 28: Construct proxied clients through core

**What to build:** Proxied calls reach the same service hosts and retain the exact competing-error behavior recorded in 25.

**Blocked by:** 25, 27

**Status:** resolved

**Type:** Refactoring

## Implementation order

1. Start by replaying the order tests from 25. Separate parsing of a proxy address from attachment to the configured builder. Keep parsing at the original point before the helper resolves its bundle.
2. Have core parse and attach using the existing ureq proxy semantics. Map parse failure to the sanitized Invalid proxy URL without exposing the original address. Keep configuration lookup and sequencing in the CLI.
3. Trace both setup and service execution. Preserve any earlier direct agent creation and the split between proxied and unproxied traffic. Do not add ambient proxy discovery, retries or redirects.

## Acceptance criteria

- [x] All 25 expectations pass unchanged. Check invalid proxy alone, invalid proxy plus bad bundle, valid proxy plus bad bundle and successful loopback proxy. Assert no credentials in output.
- [x] Run transport and setup_bootstrap. Confirm proxy-observed service hosts and destination-region polls without external DNS.
- [x] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments

## Answer

Core now owns proxy parsing and attachment:
`roci_oci_core::http::proxy(address)` parses with ureq semantics and
sanitizes failure to exactly "Invalid proxy URL";
`roci_oci_core::http::proxied(builder, proxy)` attaches and builds.
CLI `transport::proxied` keeps sequencing: parse first, then bundle
resolution via builder, preserving every ticket-25 expectation
(helper proxy-first, service bundle-first, bootstrap proxy-first, no
password in either stream). Earlier direct-agent creation and the
proxied/unproxied split in client execution and bootstrap are
unchanged; no ambient proxy discovery, retries or redirects added.
New core tests: sanitized parse failure, valid parse + attach.
Verified offline in the loopback namespace before committing:
fmt --check, clippy --workspace --all-targets -D warnings, core (52),
--bin roci --lib (10+152), transport (6, including successful
loopback proxy observing service hosts and destination-region
polling), setup_bootstrap (10). Full parity deferred to ticket 30.
