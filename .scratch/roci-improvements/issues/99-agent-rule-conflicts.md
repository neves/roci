# 99: Detect duplicated and conflicting agent rules

**What to build:** Give maintainers a review report when active instructions disagree about reference versions, required checks or where a command belongs.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Agent engineering and code quality · P2

## Implementation approach

1. Index active repository guidance by source, heading and scope. Normalize structured facts such as commands, version declarations and crate ownership. Distinguish exact duplicates, factual contradictions and potentially overlapping free-form guidance.
2. Compare explicit claims to available project metadata and report both locations with the evidence. Treat scoped exceptions and historical documents separately. Keep fuzzy findings advisory and integrate reference diagnostics from 82 when available.

## Scope boundaries

Inspect repository-controlled guidance only. Do not read private global instructions, rewrite documents automatically or treat textual similarity as proof of contradiction.

## Acceptance criteria and verification

- [ ] Check fixtures with conflicting version pins, stale ownership and a repeated verification rule. Verify diagnostics cite both sources and give a clear reason.
- [ ] Confirm a Linux-only exception, a historical benchmark and matching facts in two genuinely different contexts are handled without hard failures.
- [ ] Repeat the report with reordered inputs and compare output. Document false positives, review policy and how a maintainer can resolve a finding.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
