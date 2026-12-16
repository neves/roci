# 09: Add focused offline parity task

**What to build:** Let a contributor replay one exact command or manifest key using mise run parity-command without running the full corpus.

**Blocked by:** [08 — Add full offline parity task](08-offline-parity.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Reuse the namespace setup from 08. Pass the entire selection as one literal argument and set ROCI_PARITY_COMMAND inside the sanitized environment because the wrapper clears inherited variables.
2. Target the ignored replay_command test explicitly with exact matching and visible output. Preserve a nonzero result for unknown or empty selections.

## Scope boundaries

Keep prefix searches and bulk replay out of this command.

## Acceptance criteria and verification

- [x] Replay iam availability-domain list, compute volume-attachment list and a real engine key. Match selected cases and counts against direct focused replay.
- [x] Pass an unknown path, empty value and input containing shell punctuation. Verify there is no broad fallback, interpolation or accidental zero-test success.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.parity-command]`: one literal argument passed as $1 into
the namespace and set as ROCI_PARITY_COMMAND inside the sanitized
offline environment; targets ignored replay_command with --exact and
visible output.

Verified at bd1d316 + this change:
- iam availability-domain list: 1 PASS; compute volume-attachment list:
  5 PASS; engine key --version: 3 PASS; all exit 0, 1 test executed.
- Unknown path and empty value: exit 101, 0 PASS, no zero-test success.
- Shell punctuation (`; echo PWNED`, `$(echo PWNED)`): exit 101, treated
  literally in the "no recorded parity cases" error, never executed,
  no broad fallback.
