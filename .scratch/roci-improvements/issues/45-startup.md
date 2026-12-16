# 45: Benchmark executable startup

**What to build:** Measure how long a fresh Roci process takes to return version output, with enough context to reproduce the result.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Reuse the existing startup harness where possible. Build once, execute a fresh process per sample with an isolated home and measure elapsed time using a monotonic clock.
2. Define warm-ups, repetitions and timeout behavior. Record raw samples, median, spread, executable identity, profile and host details. Describe operating-system cache conditions.

## Scope boundaries

Exclude compilation, help rendering and network work from the startup metric.

## Acceptance criteria and verification

- [ ] Verify every sample reports the expected version, exit status and streams. Repeat a run on the same machine and compare variation.
- [ ] Use a failing executable and timeout fixture. Confirm failures and invalid output cannot appear as fast successful samples.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
