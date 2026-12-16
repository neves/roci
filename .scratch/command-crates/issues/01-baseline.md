# 01: Benchmark compilation performance

**What to build:** Give contributors a repeatable way to measure the cost of editing one command group before and after extraction.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

## Acceptance criteria

- [x] Pin the pre-extraction revision, toolchain, machine, job count, profiles and cache settings. Use disposable build directories and preserve the developer’s existing cache.
- [x] Measure clean, warm unchanged and single-edit builds in development and release. Repeat each scenario and report medians, spread and which workspace targets Cargo rebuilt.
- [x] Use reproducible edits to an Object Storage handler, an unrelated Compute handler and shared code. Distinguish compilation from final linking where observable. Keep ThinLTO settings consistent.
- [x] Record the procedure and raw results so ticket 11 can repeat the workloads even if development has moved on.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

Baseline recorded in [benchmark-baseline.md](../benchmark-baseline.md),
procedure implemented as `scripts/benchmark-builds.py` for ticket 11 to
repeat exactly (`python3 scripts/benchmark-builds.py --reps 3`).

Pinned: revision 78e683c, rustc/cargo 1.100.1, AMD EPYC VM (~1.5 shared
CPUs, nproc 4, 7.8 GiB), Cargo default jobs, workspace profiles
(release ThinLTO), sccache disabled (`RUSTC_WRAPPER=""`, matching the
980fcf7 offline isolation), `--locked --offline`, disposable
`target/benchmark/<profile>` dirs preserving the developer `target/`.
Edits append one comment line and revert byte-for-byte (verified clean
tree afterwards): Object Storage `src/object_storage/copy.rs`, Compute
`src/compute/volume_attachment_list.rs`, shared `src/client/attempt.rs`.
Rebuilt targets from Cargo JSON artifacts (`fresh == false`); the
`roci(bin)` artifact includes linking/ThinLTO, which Cargo does not
report separately.

Medians of 3 (range in baseline doc): dev clean 86.666s (180 targets),
warm 0.259s (none), edits object-storage 1.763s / compute 1.892s /
shared 1.727s (each rebuilds only `roci(bin)`). Release clean 176.036s
(185 targets), warm 0.244s (none), edits 83.893s / 82.830s / 83.834s
(each only `roci(bin)`). Before extraction edit location does not
matter; the release ThinLTO relink dominates the edit cycle. Ticket 11
should judge isolation on rebuilt-target sets and the release edit
median. Limitations: comment-only edits, shared-CPU noise (warm rep 1),
link time inseparable, single machine/toolchain. No production code
changed; script syntax-checked with `python3 -m py_compile`.
