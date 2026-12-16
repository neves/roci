# 15: Generate a compatibility Markdown report

**What to build:** Turn a structured replay into a readable document identifying the revision, reference, service totals, uncovered paths and accepted differences.

**Blocked by:** [14 — Generate service-level compatibility summaries](14-service-summary.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Render from the saved report without rerunning tests. Put incomplete or failed status near the top and link service rows to detailed gap lists.
2. Escape Markdown-sensitive names, sort rows and use report metadata instead of the current clock. Link reviewed known differences separately from automatically detected gaps.

## Scope boundaries

Keep generated output separate from manually maintained explanations.

## Acceptance criteria and verification

- [ ] Generate twice from identical input and compare bytes. Validate links, table alignment, totals and a service with no outstanding gaps.
- [ ] Exercise an incomplete report and unsupported schema. Confirm missing evidence is never described as verified compatibility.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
