# 03: Extract command resolution and argument parsing

**What to build:** Run CLI argument resolution through the shared engine so a contributor can test an invocation independently of the executable.

**Blocked by:** [02 — Document crate boundaries](02-boundaries.md)

**Status:** ready-for-agent

**Type:** Refactoring

## Acceptance criteria

- [ ] Drive an existing generated list command through the extracted parser and the real CLI. Keep aliases, canonical paths, profile defaults, global flags and explicit overrides consistent.
- [ ] Exercise missing and conflicting parameters, unknown options and help. Verify the first reported error and absence of premature requests or file writes.
- [ ] Keep service exceptions such as transfer namespace handling available through a narrow input from the caller. Prove engine tests run without building the CLI.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
