# 95: Verify self-update recovery state transitions

**What to build:** Give maintainers an executable description of which installed versions are valid after each update step, including interrupted retries.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Derive a transition table from direct-install staging, digest and provenance verification, candidate version checks, replacement and cleanup. Track the installed artifact separately from staged files and record legal terminal states.
2. Enumerate bounded sequences of failures and restarts against a small independent model. Compare representative traces with temporary fake-tool integration fixtures and reuse interruption cases from ticket 73 when available.

## Scope boundaries

Ticket 73 covers concrete installation failures. Focus here on sequences, invalid transitions and recovery across invocations. Do not add a public rollback mechanism or assume atomicity beyond the platform contract.

## Acceptance criteria and verification

- [ ] Prove by enumerating the stated finite cases that no transition selects an unverified candidate and a verification failure preserves the previously installed executable.
- [ ] Exercise failure followed by retry, interrupted cleanup and a managed installation. Compare the real fixture binary digest, version and tool invocation order to model predictions.
- [ ] Temporarily allow an invalid replacement in the model or fixture and demonstrate a failing trace. Record explored bounds and behavior outside the model.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
