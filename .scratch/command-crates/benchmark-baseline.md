# Compilation benchmark baseline (ticket 01)

Pre-extraction baseline for ticket 11 to repeat exactly. Procedure is
implemented in [`scripts/benchmark-builds.py`](../../scripts/benchmark-builds.py):

```sh
export PATH="$HOME/.cargo/bin:$PATH"
python3 scripts/benchmark-builds.py --reps 3
```

## Pinned conditions

- Revision: `78e683c` (Document command crate migration plan), clean tree
  apart from the benchmark script and ticket files.
- Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1,
  LLVM 23.1.5, host x86_64-unknown-linux-gnu.
- Machine: AMD EPYC 9D25 host, VM with ~1.5 shared CPUs (nproc 4),
  7.8 GiB RAM. Absolute times are machine-specific; compare medians
  and rebuilt-target sets, not single runs.
- Jobs: Cargo default parallelism (no `-j` override).
- Profiles: workspace defaults; release is `strip = true`,
  `lto = "thin"`, `panic = "abort"` for every run.
- Cache: sccache disabled (`RUSTC_WRAPPER=""`, matching the offline
  runner isolation from commit 980fcf7); `--locked --offline`;
  disposable `CARGO_TARGET_DIR` under `target/benchmark/<profile>`,
  so the developer's `target/` is preserved. Registry cache is shared
  and warm (dependencies already fetched).
- Edits: append one comment line, build, revert byte-for-byte, untimed
  restore build. Targets: Object Storage handler
  `src/object_storage/copy.rs`, unrelated Compute handler
  `src/compute/volume_attachment_list.rs`, shared execution code
  `src/client/attempt.rs`. Edit order rotates per repetition.
- Rebuilt targets: Cargo JSON artifact messages with `fresh == false`.
  The `roci(bin)` artifact includes final linking (and ThinLTO in
  release); Cargo does not report link time separately, so the
  release edit numbers are compile+ThinLTO+link combined.

## Raw results (seconds, 3 repetitions each)

| Profile | Scenario | Rep 1 | Rep 2 | Rep 3 | Median | Range | Rebuilt |
| --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| dev | clean | 85.893 | 86.744 | 86.666 | 86.666 | 85.893–86.744 | 180 targets |
| dev | warm | 1.298 | 0.259 | 0.191 | 0.259 | 0.191–1.298 | none |
| dev | edit object-storage | 1.830 | 1.763 | 1.658 | 1.763 | 1.658–1.830 | `roci(bin)` |
| dev | edit compute | 2.426 | 1.892 | 1.689 | 1.892 | 1.689–2.426 | `roci(bin)` |
| dev | edit shared | 1.706 | 1.757 | 1.727 | 1.727 | 1.706–1.757 | `roci(bin)` |
| release | clean | 174.746 | 176.036 | 178.837 | 176.036 | 174.746–178.837 | 185 targets |
| release | warm | 1.382 | 0.244 | 0.242 | 0.244 | 0.242–1.382 | none |
| release | edit object-storage | 83.893 | 84.621 | 83.222 | 83.893 | 83.222–84.621 | `roci(bin)` |
| release | edit compute | 82.830 | 84.151 | 82.152 | 82.830 | 82.152–84.151 | `roci(bin)` |
| release | edit shared | 82.372 | 84.687 | 83.834 | 83.834 | 82.372–84.687 | `roci(bin)` |

Clean builds rebuild every dependency plus `roci(lib)`, `roci(bin)`,
`roci_command_data(lib)`, and `roci_oci_core(lib)` (180 dev / 185
release artifact messages; the difference is profile-specific
dependency variants). Warm rep 1 includes first-touch filesystem
effects after the clean build; reps 2–3 are the steady state.

## Reading the baseline

- Before extraction, every handler lives in the single `roci(bin)`
  crate, so any single-file edit — Object Storage, Compute, or shared
  — rebuilds exactly that one target. Edit location does not matter
  yet; that is the isolation the migration has to create.
- Dev edit cycle is already fast (~1.7–1.9s) thanks to incremental
  compilation. The expensive cycle is release: ~83s per edit,
  dominated by recompiling the binary crate with ThinLTO and
  relinking, even for a comment-only change.
- Ticket 11 should therefore judge isolation primarily on (a) which
  targets rebuild for an Object Storage edit vs a Compute edit, and
  (b) the release edit median, while checking dev does not regress.
  If the release relink still dominates after extraction, that is a
  finding to record, not a failure to hide.

## Limitations

- Comment-only edits measure crate recompilation, not codegen changes
  from real edits; a large handler change costs more in either layout.
- Shared-CPU VM: medians are stable (clean spread <2.5%), but warm
  first reps and dev compute rep 1 show filesystem/scheduling noise.
- Link time is not separable from the binary artifact timing.
- One machine, one toolchain; rerun ticket 11 on the same machine and
  toolchain for a valid comparison.
