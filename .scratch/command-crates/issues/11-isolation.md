# 11: Measure compilation isolation

**What to build:** Show whether extracting Object Storage reduces rebuild work and whether further command crates are worthwhile.

**Blocked by:** [01 — Benchmark compilation performance](01-baseline.md), [10 — Extract bulk operations and sync](10-bulk.md)

**Status:** resolved

**Type:** Benchmark

## Acceptance criteria

- [x] Repeat the baseline workloads under matching conditions. Report before and after medians, spread, cache state, final executable cost and any clean-build regression.
- [x] Confirm an Object Storage edit leaves the engine, OCI core and command data fresh. Check the reverse direction with a Compute edit. Distinguish unchanged targets from compiler cache hits.
- [x] Record a proceed or reconsider decision with evidence. If isolation fails or gains are indistinguishable from noise, leave expansion blocked and document the cause for review. Resolve this gate for expansion only when supported by the results.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

Benchmark repeated under matching conditions; full table and decision
recorded in [benchmark-baseline.md](../benchmark-baseline.md#ticket-11-comparison-after-object-storage-extraction).
Isolation confirmed by rebuilt-target sets in both directions, but
elapsed gains are indistinguishable from noise (Object Storage edit
dev 1.763->1.869s, release 83.893->86.848s medians) and clean builds
regressed ~4-6%. Decision: **reconsider** — expansion tickets 12-15
remain blocked pending review; this ticket is intentionally left
claimed, not resolved as proceed. Coverage after ticket 10:
100.00% regions/functions/lines, 0 missed (SoftHSM present).

## Answer

Gate measured and initially left open: isolation is structurally real
(Cargo freshness: Object Storage edit leaves engine/oci-core/command-data
fresh; Compute edit leaves Object Storage fresh) but edit-to-executable
time did not improve (dev OS edit 1.763s -> 1.869s, release 83.893s ->
86.848s; clean builds regressed ~4% dev / ~6% release; release edits
still pay ThinLTO relink). Full medians/spread in
benchmark-baseline.md. Decision recorded 2026-12-16: proceed with
expansion (12-15) anyway, justified by independent group build/test
rather than edit-to-executable speed. Relink cost remains a known
limitation for ticket 16 to record.
