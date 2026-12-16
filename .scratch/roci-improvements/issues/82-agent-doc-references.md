# 82: Validate agent documentation references

**What to build:** Catch obsolete navigation instructions when contributors move code, rename tasks or change the reference environment. Provide a local check that CI can reproduce.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Start with the active agent guide and linked development instructions. Resolve local Markdown links relative to their source, repository paths relative to the root and documented mise task names against the actual task definitions.
2. Parse supported references without executing examples. Distinguish literal paths, documented globs, generated outputs, external URLs and placeholder arguments. Emit file, line and actionable diagnostics. Compare explicit active version pins with their authoritative declaration when available.

## Scope boundaries

Keep historical tickets and archived benchmark notes out of the active guidance set. Content quality and contradictions belong to 98 and 99.

## Acceptance criteria and verification

- [ ] Check the current post-migration Compute, parser and Setup references. Confirm invocation from a nested directory yields the same result.
- [ ] Introduce a deleted module reference, broken local anchor and misspelled task in disposable documents. Require a distinct nonzero diagnostic for each.
- [ ] Test a valid glob, external URL, fenced shell pipeline and placeholder. Confirm the checker makes no network calls and executes no examples.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
