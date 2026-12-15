# 06: Select dual-stack service hosts in core

**What to build:** Dual-stack requests use the pinned SDK client template and unsupported clients retain the original hostname.

**Blocked by:** 04

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Characterize Routing::service using existing endpoint tables. Extract the dual-stack selection into a core function taking the client identifier, template and region. Keep the CLI realm branches ahead of this call.
2. Copy the exact client allowlists for the ds.oci and ds forms and the dedicated java_download template. Expand through core origin. Keep unsupported clients on the base origin even when a supported client shares the hostname.
3. Keep the disabled case and invalid-region ordering unchanged. Do not infer capability from host prefixes or change explicit endpoints. Keep this helper usable by the later realm move.

## Acceptance criteria

- [ ] Test one client from each template family, java_download, an unsupported shared-host client and disabled dual stack. Retain the existing full table of client cases.
- [ ] Run endpoint tests and transport, including proxy-observed hosts and destination-region polling. Compare host and port exactly.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
