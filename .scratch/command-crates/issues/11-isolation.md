# 11: Measure compilation isolation

**What to build:** Show whether extracting Object Storage reduces rebuild work and whether further command crates are worthwhile.

**Blocked by:** [01 — Benchmark compilation performance](01-baseline.md), [10 — Extract bulk operations and sync](10-bulk.md)

**Status:** ready-for-agent

**Type:** Benchmark

## Acceptance criteria

- [ ] Repeat the baseline workloads under matching conditions. Report before and after medians, spread, cache state, final executable cost and any clean-build regression.
- [ ] Confirm an Object Storage edit leaves the engine, OCI core and command data fresh. Check the reverse direction with a Compute edit. Distinguish unchanged targets from compiler cache hits.
- [ ] Record a proceed or reconsider decision with evidence. If isolation fails or gains are indistinguishable from noise, leave expansion blocked and document the cause for review. Resolve this gate for expansion only when supported by the results.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
