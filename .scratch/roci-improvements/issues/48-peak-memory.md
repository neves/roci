# 48: Measure peak memory consumption

**What to build:** Report peak resident memory for startup, a representative list and a larger response using a documented platform-specific method.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Measure each CLI child independently so fixture servers and previous processes do not inflate its peak. Record raw units, conversion to bytes and operating-system details.
2. Use deterministic inputs, identical output handling and a fresh process for each sample. Mark unsupported collection methods explicitly.

## Scope boundaries

Do not enforce a memory budget or compare unrelated operating systems here.

## Acceptance criteria and verification

- [ ] Check the measurement with a controlled child that touches a known allocation. Run small and large responses and record their peaks and correct output.
- [ ] Verify failed processes and missing measurements are not stored as zero. Repeat the sequence in reverse order to detect accidental cumulative accounting.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
