# 42: Stage candidate operation and fixture regeneration

**What to build:** Generate reviewable candidate command data and fixtures without overwriting the accepted corpus.

**Blocked by:** [40 — Compare command inventories](40-inventory-diff.md), [41 — Compare option and parameter behavior](41-option-diff.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Combine affected command identities from both diffs. Run existing generators and operation-plus-fixture publication in a disposable destination with explicit candidate environment and version metadata.
2. Include removals and dependent shared records in the staged change manifest. Keep manual routes separate and report unsupported generation paths for review.

## Scope boundaries

No in-place publication, automatic baseline replacement or live service access.

## Acceptance criteria and verification

- [ ] Repeat generation twice and compare normalized file digests and operation-to-case correspondence. Check an added command, changed option and removed route.
- [ ] Force a generator failure and discard the staging directory. Verify the tracked tree and supported reference remain unchanged and partial output cannot be accepted.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
