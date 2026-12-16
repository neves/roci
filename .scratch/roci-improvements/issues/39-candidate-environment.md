# 39: Build isolated candidate reference environments

**What to build:** Let maintainers compare an explicitly selected candidate CLI and SDK with the accepted reference in the same checkout.

**Blocked by:** [36 — Automate pinned reference installation](36-reference-install.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Parameterize the reference installer with validated candidate versions and use separate storage keyed by interpreter and package versions. Keep accepted defaults immutable.
2. Resolve each interpreter and CLI explicitly. Record actual installed versions, dependencies and setup outcome in candidate metadata before allowing comparisons.

## Scope boundaries

Only environment preparation may use external package downloads. Keep candidate test traffic isolated.

## Acceptance criteria and verification

- [ ] Create two isolated environments and alternate version and help invocations. Confirm each uses its own packages regardless of shell activation.
- [ ] Request an incompatible pair and simulate a failed installation. Verify the supported environment, pins and tracked files remain unchanged.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
