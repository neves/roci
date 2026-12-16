# 46: Benchmark command resolution

**What to build:** Measure the end-to-end cost of rendering help at several levels of the command tree.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Select root help, a service, a nested generated path and a custom command. Record expected headings and representative flags for each choice.
2. Build once and run fresh processes with identical output capture, environment, warm-up and sampling rules. Preserve per-command measurements and output byte counts.

## Scope boundaries

Label the metric as resolution plus rendering. Avoid interpreting it as isolated parser CPU time.

## Acceptance criteria and verification

- [ ] Verify each invocation returns the intended help with no requests or configuration side effects. Compare repeated medians and dispersion per path.
- [ ] Test a misspelled path and a fixture returning the wrong help page. Reject both even when the process exits quickly.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
