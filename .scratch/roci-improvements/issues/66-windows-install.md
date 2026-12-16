# 66: Verify clean Windows installations

**What to build:** Ensure the packaged Windows CLI works in paths containing spaces and respects native file and configuration behavior.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Extract the Windows archive to a temporary location and point both profile and home resolution at disposable directories. Invoke the unpacked executable directly with arguments preserved.
2. Reuse existing permission-warning and replacement scenarios against the installed binary. Include version, help and path quoting checks.

## Scope boundaries

Do not change machine-wide permissions or install into a persistent package directory.

## Acceptance criteria and verification

- [ ] Run on a native Windows runner. Compare exit codes, stdout, stderr and replaced file contents, accounting only for documented platform differences.
- [ ] Exercise a failed replacement and missing config. Confirm expected file preservation and no reads from real profiles or fallback to another executable.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
