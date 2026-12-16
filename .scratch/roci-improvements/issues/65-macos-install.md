# 65: Verify clean macOS installations

**What to build:** Confirm native macOS packages run from a temporary installation on each supported architecture.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Map each macOS archive to its native runner. Extract with normal user permissions, verify the binary architecture and isolate home, configuration and working directory.
2. Invoke the unpacked binary from a directory containing spaces. Exercise version, help and the existing portable configuration or loopback smoke behavior.

## Scope boundaries

Keep package manager installation tests intact and avoid changing system privacy or installation settings.

## Acceptance criteria and verification

- [ ] Record runner architecture, archive digest, executable mode and observed status for each target. Confirm no fallback to an existing installation.
- [ ] Simulate a missing executable or nonexecutable file. Verify the check rejects it and reports unavailable native runners as unverified.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
