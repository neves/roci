# 18: Generate the unsupported-command backlog

**What to build:** Give maintainers a complete prioritized inventory of unverified commands and known unsupported options, with evidence for each entry.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Join missing and partial paths to inventory causes, custom routes and known differences. Retain distinct records for unsupported options on otherwise verified commands.
2. Classify read-only calls, mutations, prompts, local effects and opportunities to share implementation. Mark uncertain classifications for review and sort by impact and canonical path.

## Scope boundaries

Do not assume every absent manifest entry is an unimplemented command.

## Acceptance criteria and verification

- [ ] Reconcile every missing leaf to the report exactly once. Confirm verified leaves appear only for separately evidenced option gaps.
- [ ] Check a read-only lookup, an interactive route, a multi-client operation and a documented unsupported flag. Repeated generation must preserve ordering and IDs.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
