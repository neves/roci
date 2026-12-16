# 74: Introduce roci doctor

**What to build:** Give end users a local command that explains common configuration and authentication setup problems without contacting OCI.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Trace the existing profile diagnosis flow. Reuse its checks for effective profile, configuration discovery, referenced files and authentication inputs, preserving the original command’s output.
2. Register the extension separately from pinned OCI routes. Provide concise findings, remediation and documented status semantics without displaying credentials or attempting authentication.

## Scope boundaries

Keep development dependencies in 11 and structured output in 75.

## Acceptance criteria and verification

- [ ] Run against temporary valid, missing, malformed and inherited profiles. Check explicit profile overrides, inaccessible referenced files and deterministic output.
- [ ] Assert no external requests or configuration writes, scan both streams for synthetic secrets and replay existing profile diagnostics unchanged.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
