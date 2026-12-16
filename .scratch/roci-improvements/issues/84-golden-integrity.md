# 84: Protect golden fixture integrity

**What to build:** Prevent a changed expectation from concealing a Roci regression by requiring evidence from the pinned Oracle CLI for affected golden cases.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Compare the proposed corpus with a trusted base by stable case identity. Include hand-written, generated and promoted cases. Separate additions, removals, expectation edits and formatting-only changes. Treat missing comparison history as incomplete verification.
2. For supported changed cases, independently capture the pinned reference with loopback fixtures, disposable homes and synthetic credentials. Compare status, streams, files and normalized signed requests using existing rules. Report uncapturable cases and intentional divergences for explicit review without rewriting expectations.

## Scope boundaries

Preserve Python-free normal replay. Run reference capture only for relevant changes in a prepared environment. Keep candidate upgrade outputs separate and allow no automatic acceptance of deletions.

## Acceptance criteria and verification

- [ ] Change an expected value to match a deliberately wrong Rust result. Demonstrate ordinary replay can pass while the independent reference check rejects it.
- [ ] Verify an authentic reference change with capture evidence passes and a serialization-only edit does not require unrelated captures. Test an unreviewed deletion and a missing reference.
- [ ] Check failures preserve original fixtures, retain case-level diagnostics and omit all temporary credentials from evidence. Demonstrate an unchanged corpus needs no Python execution.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
