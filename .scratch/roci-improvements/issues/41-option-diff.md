# 41: Compare option and parameter behavior

**What to build:** Show which existing commands would change their invocation contract after an upgrade.

**Blocked by:** [39 — Build isolated candidate reference environments](39-candidate-environment.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Extract comparable parameter records from both isolated references. Normalize stable identities, aliases, required flags, types, defaults, allowed values and repeatability.
2. Separate help-text differences from semantic changes. Distinguish absent defaults from explicit false, zero or empty strings and flag values that cannot be compared reliably.

## Scope boundaries

Do not accept an upgrade or regenerate fixtures in this step.

## Acceptance criteria and verification

- [ ] Exercise added aliases, removed options, changed defaults, requiredness, types and enum values. Verify one affected command is reported once with complete field differences.
- [ ] Confirm option reordering or help-only edits do not produce semantic changes. Surface extraction failures as incomplete analysis.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
