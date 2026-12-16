# 01: Benchmark compilation performance

**What to build:** Give contributors a repeatable way to measure the cost of editing one command group before and after extraction.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

## Acceptance criteria

- [ ] Pin the pre-extraction revision, toolchain, machine, job count, profiles and cache settings. Use disposable build directories and preserve the developer’s existing cache.
- [ ] Measure clean, warm unchanged and single-edit builds in development and release. Repeat each scenario and report medians, spread and which workspace targets Cargo rebuilt.
- [ ] Use reproducible edits to an Object Storage handler, an unrelated Compute handler and shared code. Distinguish compilation from final linking where observable. Keep ThinLTO settings consistent.
- [ ] Record the procedure and raw results so ticket 11 can repeat the workloads even if development has moved on.
- [ ] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments
