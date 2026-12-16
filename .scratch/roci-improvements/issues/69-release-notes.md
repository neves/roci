# 69: Generate release changelog drafts

**What to build:** Give maintainers a reviewable release-note draft derived from an explicit revision range.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Release engineering · P2

## Implementation approach

1. Resolve the previous release and candidate revision, collect commits and available change descriptions and remove duplicate merge references. Keep source identifiers for review.
2. Group user-visible behavior, compatibility fixes, performance, packaging and known limitations. Place ambiguous entries in a review section and support manual edits without data loss.

## Scope boundaries

Do not publish notes, create tags or claim unverified performance improvements.

## Acceptance criteria and verification

- [ ] Regenerate notes for a historical release and trace each item to an included change. Run twice over the same range and compare the draft.
- [ ] Test an empty range, missing previous tag and merge-heavy history. Ensure no existing changelog section is overwritten automatically.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
