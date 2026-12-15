# 28: Construct proxied clients through core

**What to build:** Proxied calls reach the same service hosts and retain the exact competing-error behavior recorded in 25.

**Blocked by:** 25, 27

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Start by replaying the order tests from 25. Separate parsing of a proxy address from attachment to the configured builder. Keep parsing at the original point before the helper resolves its bundle.
2. Have core parse and attach using the existing ureq proxy semantics. Map parse failure to the sanitized Invalid proxy URL without exposing the original address. Keep configuration lookup and sequencing in the CLI.
3. Trace both setup and service execution. Preserve any earlier direct agent creation and the split between proxied and unproxied traffic. Do not add ambient proxy discovery, retries or redirects.

## Acceptance criteria

- [ ] All 25 expectations pass unchanged. Check invalid proxy alone, invalid proxy plus bad bundle, valid proxy plus bad bundle and successful loopback proxy. Assert no credentials in output.
- [ ] Run transport and setup_bootstrap. Confirm proxy-observed service hosts and destination-region polls without external DNS.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
