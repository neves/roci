# 76: Introduce shell completion generation

**What to build:** Allow users to print a supported shell’s completion definition to stdout without modifying shell startup files.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Reuse the existing setup autocomplete command tree and rendering logic. Separate the generation step from installation and register a Roci-specific output command.
2. Document supported shell selectors and unsupported-shell errors. Ensure deterministic output and keep status or warning text out of the generated script.

## Scope boundaries

Do not install completions or expand shell support in this ticket.

## Acceptance criteria and verification

- [ ] Generate each supported shell’s output twice, compare with existing completion behavior and check shell syntax where an interpreter is available.
- [ ] Snapshot a temporary home before and after valid and invalid requests. Confirm no writes, no network use and unchanged behavior for the existing installer.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
