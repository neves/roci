# 15: Generate a compatibility Markdown report

**What to build:** Turn a structured replay into a readable document identifying the revision, reference, service totals, uncovered paths and accepted differences.

**Blocked by:** [14 — Generate service-level compatibility summaries](14-service-summary.md)

**Status:** resolved

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Render from the saved report without rerunning tests. Put incomplete or failed status near the top and link service rows to detailed gap lists.
2. Escape Markdown-sensitive names, sort rows and use report metadata instead of the current clock. Link reviewed known differences separately from automatically detected gaps.

## Scope boundaries

Keep generated output separate from manually maintained explanations.

## Acceptance criteria and verification

- [x] Generate twice from identical input and compare bytes. Validate links, table alignment, totals and a service with no outstanding gaps.
- [x] Exercise an incomplete report and unsupported schema. Confirm missing evidence is never described as verified compatibility.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `markdown` subcommand to scripts/compatibility_report.py rendering
from a saved report without rerunning tests. Status banner near the top
(passed, or failed/incomplete with "not evidence of verified
compatibility"), tested revision and reference from report metadata (no
clock), totals table, per-service table linking services with gaps to
their gap-list sections, uncovered paths grouped by service, and a
separate link to reviewed known differences
(--known-differences, default docs/compatibility.md#known-differences).
Markdown-sensitive characters in names are escaped; rows and gaps are
sorted, so identical input renders byte-identical output. Generated
output is separate from manually maintained explanations.

Verification:
- python3 -m unittest discover -s scripts -p 'test_*.py': 8 passed,
  including deterministic bytes, every in-document link resolving to a
  heading anchor, totals, a no-gap service listed without a gap link,
  incomplete banner, unsupported schema rejection, and escaping.
- Rendered the full-run report from ticket 13 twice: identical md5
  (8d9865548249bebbabd7d675e0932e38), 149 missing paths listed, service
  rows link to gap sections.
Limitation: the known-differences link is relative to wherever the
generated file is placed; CI (ticket 16) passes an explicit target.
