# 19: Generate individual compatibility tickets

**What to build:** Turn reviewed gap records into actionable local tickets without losing prior decisions or duplicating existing work.

**Blocked by:** [18 — Generate the unsupported-command backlog](18-gap-inventory.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Use stable command and option identities to match existing work, including tickets 20–23. Default to one behavior per ticket and require a reviewed reason to combine related routes.
2. Provide a preview listing additions, matches and conflicts. Generate separate numbered files and map entries in a follow-up tracker with reference capture, failure cases, blockers and verification criteria.

## Scope boundaries

Keep generated follow-ups outside this approved set of 80. Do not publish to an external tracker.

## Acceptance criteria and verification

- [x] Run twice over a fixture backlog. Confirm the second pass creates nothing and preserves comments, claims, answers and numbering.
- [x] Change a classification and remove a gap. Surface changes for review without deleting tickets or silently closing existing work.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `gap-tickets` subcommand to scripts/compatibility_report.py:
`gap-tickets <gaps.json> [--selection selection.json]
[--tracker .scratch/compatibility-gaps]
[--existing-tracker .scratch/roci-improvements]
[--format text|json] [--apply]` (documented in docs/compatibility.md).

Selection/review model: preview is the default and writes nothing;
--apply requires a reviewed-selection file
({"selection_schema_version":1,"tickets":[{"gap_ids":[...],
"reviewed":true}],"acknowledged_changes":[]}), so no ticket is created
per unverified leaf and unselected records are only counted/listed.
One behavior per ticket; combining gap_ids requires a reviewed
`reason`. Entries may carry title, blocked_by_gap_ids (validated,
cycle-checked, rendered as links), classification_reviewed (required
when a record is needs_review) and overlap_reason. Unreviewed, unknown,
duplicate or unacknowledged needs_review selections are conflicts.

Matching: stable command/option identities from the backlog record
match (a) generated tickets by their embedded gap-ticket marker
(gap_ids, identities, classification snapshot), (b) existing approved
work via a curated identity map for tickets 20-23 (compute instance
list-vnics; Rover IMAGE on rover standalone-cluster/station-cluster
add-workload for both 21 and 22; os bucket delete --empty) plus exact
command/option mentions in an unresolved ticket's title/What-to-build
(a leaf mentioned only with a flag is partial overlap, not exact).
Exact existing coverage is a match and creates no duplicate; partial
overlap, partially-covered combinations, grouping changes and
resolved-but-still-gapped tickets are conflicts unless an
overlap_reason is recorded. Preview lists additions, matches,
acknowledged changes and conflicts (text or JSON); conflicts exit 1
and --apply writes nothing, malformed backlog/selection exits 2.

Generation: --apply creates only new numbered files under the separate
follow-up tracker (refused if it is/inside the existing tracker, so the
approved 80 are never renumbered or added to; no external tracker),
plus spec.md/map.md on first creation and appended map rows thereafter
(existing map rows preserved). Numbering is max(existing issue and map
numbers)+1, never reused. Generated tickets follow the existing format
(What to build, Blocked by, Status ready-for-agent, Type, Workstream)
with gap evidence table (id/command/option/classification/tags/cause/
implementation evidence/needs_review, known differences, case IDs,
combining/overlap reasons), reference-capture steps against the pinned
reference, tag-specific failure cases (prompt/local-effect/mutation/
read-only/shared/multi-client), scope boundaries and verification
criteria. Existing tickets are never rewritten, renumbered, deleted or
closed: claims, comments and answers survive regeneration byte-for-byte.
A changed classification (report_classification, classifications,
needs_review, cause, implementation_evidence) or a removed gap for a
generated ticket surfaces as a conflict; recording it in
acknowledged_changes with a reviewed reason lets apply proceed while
keeping the ticket as-is. No real backlog was generated into the repo;
the first reviewed --apply creates .scratch/compatibility-gaps/.

Verification (base revision ee93fb4; no Rust touched):
- `python3 -m unittest discover -s scripts -p 'test_*.py'`: 31 passed
  (10 new GapTicketsTest cases): preview without selection selects and
  writes nothing; apply twice over the fixture backlog — second pass
  creates nothing and preserves claim/comment/answer/map edit and
  numbering byte-for-byte; tickets 20/21/22/23 match without duplicates
  (Rover IMAGE matches both 21 and 22); combining without reason is a
  conflict, with reason creates one ticket recording it; unreviewed/
  unknown/duplicate/needs_review conflicts; classification change +
  removed gap surface as conflicts with tickets untouched, then
  acknowledged_changes allows a new ticket while keeping the stale one;
  partial overlap and resolved-existing need overlap_reason; numbering
  never reuses manual/map numbers; blocker validation and cycle;
  intentional failures (tracker inside existing, missing existing
  tracker, --apply without selection exits 2, malformed backlog/
  selection exits 2, conflict apply exits 1 writing nothing).
- Real backlog regenerated from target/parity-report-18.json via
  `gaps` (152 records): preview with a 4-record selection matched
  list-vnics->20, bucket --empty->23, rover add-workload->21+22 and
  added only iam group list-users, writing nothing in preview; --apply
  into a /tmp tracker created spec/map/01 ticket, second --apply
  created nothing (4 matches); mutating that record's classifications
  made --apply exit 1 with the change surfaced and nothing written, and
  removing the record made preview exit 1 reporting the kept ticket.
- `git diff --check` clean.

Limitations: existing-work matching beyond 20-23 relies on exact
command/option mentions in title/What-to-build, so paraphrased tickets
can be missed (overlap_reason is the reviewed escape hatch, and a false
mention match blocks creation until reviewed); Rover IMAGE identity is
curated because the backlog leaf cannot express the workload type;
acknowledged changes must stay in the selection file to keep apply
unblocked (tickets are deliberately never auto-updated); apply is not
crash-atomic across spec/ticket/map writes, but a rerun reconciles via
markers and map rows; selection file itself is maintainer-kept, not
written by the tool.
