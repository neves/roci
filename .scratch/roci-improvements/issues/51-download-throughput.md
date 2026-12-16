# 51: Benchmark Object Storage downloads

**What to build:** Measure download throughput to files and streamed output without counting fixture setup or terminal rendering.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Serve deterministic payloads from loopback. Use a fresh temporary destination per sample and drain streaming output promptly while computing its digest.
2. Record payload size, destination mode, elapsed time, request count and completion status. Keep setup and post-run file checks outside the timed interval where possible.

## Scope boundaries

Keep upload scenarios and real service performance outside this ticket.

## Acceptance criteria and verification

- [ ] Run empty, small and large payloads. Compare destination bytes, digest and CLI result with the source and confirm cleanup.
- [ ] Simulate a short response and failed destination. Exclude invalid samples and check file state against the documented download behavior.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
