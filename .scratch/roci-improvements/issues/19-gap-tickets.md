# 19: Generate individual compatibility tickets

**What to build:** Turn reviewed gap records into actionable local tickets without losing prior decisions or duplicating existing work.

**Blocked by:** [18 — Generate the unsupported-command backlog](18-gap-inventory.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Use stable command and option identities to match existing work, including tickets 20–23. Default to one behavior per ticket and require a reviewed reason to combine related routes.
2. Provide a preview listing additions, matches and conflicts. Generate separate numbered files and map entries in a follow-up tracker with reference capture, failure cases, blockers and verification criteria.

## Scope boundaries

Keep generated follow-ups outside this approved set of 80. Do not publish to an external tracker.

## Acceptance criteria and verification

- [ ] Run twice over a fixture backlog. Confirm the second pass creates nothing and preserves comments, claims, answers and numbering.
- [ ] Change a classification and remove a gap. Surface changes for review without deleting tickets or silently closing existing work.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
