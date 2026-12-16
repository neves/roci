# 36: Automate pinned reference installation

**What to build:** Give contributors a mise task that creates and verifies a private Python reference environment for differential testing.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md), [35 — Centralize reference version pins](35-reference-pins.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Resolve the configured Python interpreter and create a dedicated virtual environment in ignored build space. Install both authoritative distribution pins using that interpreter’s package manager.
2. Check the installed versions before declaring success. Reuse a matching environment and handle an incompatible existing environment without destroying unrelated developer files.

## Scope boundaries

Keep online installation separate from offline comparison. Recorded replay must remain usable without Python.

## Acceptance criteria and verification

- [ ] Provision from empty storage and repeat the task. Compare interpreter and distribution versions, run reference help and confirm the global Python environment did not change.
- [ ] Simulate an interrupted installation or wrong SDK. Ensure the task cannot accept the partial environment and a retry can recover.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
