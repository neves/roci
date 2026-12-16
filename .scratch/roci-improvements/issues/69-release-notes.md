# 69: Generate release changelog drafts

**What to build:** Give maintainers a reviewable release-note draft derived from an explicit revision range.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Tooling

**Workstream:** Release engineering · P2

## Implementation approach

1. Resolve the previous release and candidate revision, collect commits and available change descriptions and remove duplicate merge references. Keep source identifiers for review.
2. Group user-visible behavior, compatibility fixes, performance, packaging and known limitations. Place ambiguous entries in a review section and support manual edits without data loss.

## Scope boundaries

Do not publish notes, create tags or claim unverified performance improvements.

## Acceptance criteria and verification

- [x] Regenerate notes for a historical release and trace each item to an included change. Run twice over the same range and compare the draft.
- [x] Test an empty range, missing previous tag and merge-heavy history. Ensure no existing changelog section is overwritten automatically.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/release_notes.py`: resolves previous tag (or explicit
`--from`) and candidate, collects non-merge commits in range, drops
merge references, deduplicates repeated subjects with count noted,
groups into Compatibility fixes / Performance / Packaging and
distribution / Known limitations / User-visible changes by subject
heuristics, ambiguous entries to Needs review. Each item keeps its
short commit hash. Manual notes between markers survive regeneration;
writing over a file without markers (curated section) is refused
(exit 2). Publishes nothing, creates no tags, performance items are
work descriptions not improvement claims. Documented in
docs/distribution.md; tests wired into scripts/ci.sh.

Verification at 46e1419 + this change:
- `python3 -m unittest discover -s scripts -p test_release_notes.py`:
  6 tests OK (grouping/dedupe/traceability, determinism + manual-note
  preservation, empty range, missing tag/revision exit 2, merge-heavy
  history, curated-section overwrite refusal).
- Real repo: `release_notes.py --from v0.0.1 --to HEAD` twice over
  257 commits, byte-identical drafts (cmp clean); historical range
  e83d43e..v0.0.1 traces its single item to 06706869a.
- `git diff --check` clean. No Rust changed; full CI/coverage not
  rerun for this Python/docs change.

Limitations: grouping is subject-keyword heuristics (review section is
the safety valve); commit bodies are collected but not rendered.
