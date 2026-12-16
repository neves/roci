# 55: Introduce dependency advisory checks

**What to build:** Show reviewers which locked Rust dependencies have relevant published advisories and how they enter the workspace.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Security

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Introduce a reproducible cargo-deny advisory check over the locked workspace. Record the tool and database revision and separate database retrieval from offline testing.
2. Report affected versions and dependency paths. Document narrow exceptions with an owner, rationale, review date and removal condition.

## Scope boundaries

Do not silently suppress findings or combine license decisions with advisory checks.

## Acceptance criteria and verification

- [ ] Run against the current lockfile and a controlled advisory fixture. Verify an applicable finding is visible and an unrelated version is not flagged.
- [ ] Exercise missing or unusable advisory data. Ensure the result cannot be reported as clean and no dependency versions are changed automatically.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
