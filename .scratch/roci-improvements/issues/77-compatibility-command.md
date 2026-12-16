# 77: Introduce command compatibility inspection

**What to build:** Let users query the recorded support level of one command offline and see which reference version the result describes.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** ready-for-agent

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Generate compact command classifications from a reviewed complete report and the pinned inventory. Keep report generation separate from compiling the CLI so builds do not depend on running the resulting binary.
2. Resolve exact canonical paths and supported aliases. Distinguish verified cases, partial coverage, error-only behavior, missing entries and unknown paths. Identify the snapshot version.

## Scope boundaries

Do not claim full option or live-service compatibility from recorded leaf status.

## Acceptance criteria and verification

- [ ] Check examples from each category against the source report and verify an alias maps correctly. Report unsupported paths distinctly from commands outside the inventory.
- [ ] Build offline without a current-run report, verify no runtime file dependency and measure executable size impact. Reject stale or mismatched snapshot input during generation.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
