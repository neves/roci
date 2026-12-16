# 24: Expand unsupported-input parity testing

**What to build:** Catch validation drift for unknown options, malformed values and conflicting flags across generated and custom commands.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Select a small table of representative paths and capture missing values, invalid enumerations, mutually exclusive flags and unknown command combinations from the pinned CLI.
2. Include cases with two simultaneous faults and record which validation wins. Snapshot temporary files and the fixture request log alongside status and output.

## Scope boundaries

Keep the corpus targeted. File unrelated behavioral fixes separately.

## Acceptance criteria and verification

- [ ] Replay every row through the normal parity harness. Confirm exact diagnostics and absence of unexpected requests, prompts and writes.
- [ ] Demonstrate a changed diagnostic and an unexpected request each fail independently. Promote reproducible failures without editing reference output to match Rust.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
