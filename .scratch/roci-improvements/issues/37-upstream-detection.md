# 37: Detect available upstream versions

**What to build:** Tell maintainers whether a stable upstream release newer than the accepted reference is available without altering the project.

**Blocked by:** [35 — Centralize reference version pins](35-reference-pins.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Read release metadata from the authoritative package source with bounded timeouts. Parse versions with package-version ordering and record available Python constraints and candidate identity.
2. Distinguish unchanged, newer, prerelease, withdrawn, incompatible and unknown results. Provide a stable machine-readable result for scheduling and a short human explanation.

## Scope boundaries

Do not install an upstream release or execute candidate code.

## Acceptance criteria and verification

- [ ] Use recorded metadata with out-of-order versions, a newer prerelease, a withdrawn stable release and a supported stable release. Check deterministic selection.
- [ ] Test malformed data, timeouts and unavailable metadata. Report uncertainty distinctly from no update and verify no pins or fixtures were modified.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
