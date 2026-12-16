# 09: Add focused offline parity task

**What to build:** Let a contributor replay one exact command or manifest key using mise run parity-command without running the full corpus.

**Blocked by:** [08 — Add full offline parity task](08-offline-parity.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Reuse the namespace setup from 08. Pass the entire selection as one literal argument and set ROCI_PARITY_COMMAND inside the sanitized environment because the wrapper clears inherited variables.
2. Target the ignored replay_command test explicitly with exact matching and visible output. Preserve a nonzero result for unknown or empty selections.

## Scope boundaries

Keep prefix searches and bulk replay out of this command.

## Acceptance criteria and verification

- [ ] Replay iam availability-domain list, compute volume-attachment list and a real engine key. Match selected cases and counts against direct focused replay.
- [ ] Pass an unknown path, empty value and input containing shell punctuation. Verify there is no broad fallback, interpolation or accidental zero-test success.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
