# 16: Publish compatibility reports in CI

**What to build:** Let reviewers inspect compatibility totals and download detailed evidence from successful and failed CI runs.

**Blocked by:** [15 — Generate a compatibility Markdown report](15-compatibility-markdown.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Arrange for the existing Linux replay to write the report inside the isolated environment to a designated output directory. Render a short job summary and upload JSON and Markdown after replay.
2. Use revision and attempt identifiers to avoid collisions. Keep reporting failures visible, preserve the original replay status and avoid uploading temporary homes or request secrets.

## Scope boundaries

Do not add a second full replay simply to generate artifacts.

## Acceptance criteria and verification

- [ ] Exercise success and an intentional fixture mismatch in a disposable run. Check artifact contents and compare summary counts with the replay log.
- [ ] Simulate early failure before a report exists. Show a missing-report diagnostic without reusing an older file or masking the original failure.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
