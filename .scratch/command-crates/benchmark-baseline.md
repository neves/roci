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

## Ticket 11 comparison (after Object Storage extraction)

Repeated 2026-12-15 on the same machine/toolchain (rustc 1.100.1),
`python3 scripts/benchmark-builds.py --reps 3`, revision `a717d7b`
plus the benchmark script's edit-target paths updated to the migrated
files (`crates/object-storage/src/copy.rs`,
`crates/cli-engine/src/client/attempt.rs`; Compute target unchanged).
Same profiles, disposable target dirs, sccache disabled, comment edits
reverted byte-for-byte.

| Profile | Scenario | Baseline median | After median | After range | Rebuilt after |
| --- | --- | ---: | ---: | --- | --- |
| dev | clean | 86.666 | 90.036 | 89.367–91.624 | 182 targets |
| dev | warm | 0.259 | 0.216 | 0.216–1.563 | none |
| dev | edit object-storage | 1.763 | 1.869 | 1.800–2.042 | `roci_object_storage(lib)`, `roci(lib)`, `roci(bin)` |
| dev | edit compute | 1.892 | 1.558 | 1.306–2.701 | `roci(bin)` |
| dev | edit shared | 1.727 | 2.474 | 2.014–5.312 | `roci_cli_engine(lib)`, `roci_object_storage(lib)`, `roci(lib)`, `roci(bin)` |
| release | clean | 176.036 | 186.055 | 181.740–186.447 | 187 targets |
| release | warm | 0.244 | 0.204 | 0.196–0.974 | none |
| release | edit object-storage | 83.893 | 86.848 | 85.338–87.463 | `roci_object_storage(lib)`, `roci(lib)`, `roci(bin)` |
| release | edit compute | 82.830 | 81.306 | 75.900–83.681 | `roci(bin)` |
| release | edit shared | 83.834 | 92.824 | 91.704–93.640 | `roci_cli_engine(lib)`, `roci_object_storage(lib)`, `roci(lib)`, `roci(bin)` |

### Reading the comparison

- **Isolation works structurally.** An Object Storage edit rebuilds
  only `roci_object_storage(lib)` plus the executable's lib/bin;
  engine, OCI core, and command data stay fresh (Cargo
  `fresh == false` artifact evidence, sccache disabled, so these are
  not cache hits). The reverse holds: a Compute edit rebuilds only
  `roci(bin)` and leaves Object Storage fresh. A shared engine edit
  rebuilds engine + Object Storage + executable, as expected from the
  dependency direction.
- **Elapsed gains are absent.** The Object Storage edit median got
  slightly worse in both profiles (dev 1.763→1.869s, release
  83.893→86.848s); ranges overlap the baseline spread, so any
  difference is indistinguishable from noise and certainly not an
  improvement. Clean builds regressed ~4% (dev) and ~6% (release),
  consistent with two more workspace crates to compile/link.
- **Final executable cost dominates release.** Every release edit,
  whatever its location, still pays ThinLTO + relink of `roci(bin)`
  (~76–94s); crate extraction cannot avoid that while one standalone
  executable ships. The benefit that does exist is independent
  build/test of the group (`cargo test -p roci-object-storage`), not
  edit-to-executable time on this machine.

### Decision: reconsider before expanding (gate not passed)

Per ticket 11's gate, expansion to Compute/Database/Setup/Session
(tickets 12–15) stays **blocked** pending review: isolation is real,
but measured build-time gains are indistinguishable from noise and
clean builds regressed. Proceeding would need a justification other
than compilation speed (e.g. independent group testing/ownership) or
a design change that attacks the release relink cost. Ticket 11 is
left claimed, not resolved as proceed.

## Fast profile (post-migration, 2026-12-16)

`[profile.fast]` inherits `release` with `lto = false` and
`incremental = true`, added for development and CI testing.
Distributed release binaries keep ThinLTO until benchmarks establish
whether it is worthwhile. Measured on the same machine/toolchain,
sccache disabled, disposable `target/benchmark/fast`, comment edit to
`crates/object-storage/src/copy.rs` reverted byte-for-byte:

| Scenario | Fast | Comparison |
|---|---:|---|
| clean build (1 run) | 207.347s | release clean after extraction 186.055s median; single run, shared-CPU noise, incremental metadata cost |
| warm unchanged | 2.097s | release warm 0.204s median (includes namespace startup here) |
| edit object-storage (3 reps) | 4.841 / 3.387 / 3.800s, median 3.800s | dev edit 1.869s, release edit 86.848s (after extraction); baseline release 83.893s |

Rebuilt on edit: `roci_object_storage`, `roci(lib)`, `roci(bin)` —
engine, OCI core, and command data stayed fresh. Removing ThinLTO
from the edit cycle cuts the release-profile edit cost by ~23x,
which is the relink cost crate extraction alone could not remove.

## Final verification (ticket 16, 2026-12-16)

All groups extracted. `scripts/benchmark-builds.py --reps 1
--profiles dev,fast,release --skip-clean` (edit targets updated to
the migrated paths; clean timings from tickets 01/11 and the fast
section above; warm fast/release rows rebuilt the workspace crates
because documentation edits landed between the warm-up builds and
the measured run, so they are not unchanged-warm numbers — dev warm
0.947s rebuilt nothing):

| Edit | dev | fast | release | Rebuilt |
|---|---:|---:|---:|---|
| object-storage | 1.638 | 1.131 | 84.131 | group + roci lib/bin |
| compute | 4.070 | 1.054 | 77.847 | group + roci lib/bin |
| database | 3.190 | 0.927 | 77.505 | group + roci lib/bin |
| setup | 2.287 | 1.018 | 82.917 | group + roci lib/bin |
| session | 1.798 | 0.913 | 82.277 | group + roci lib/bin |
| shared (engine) | 3.046 | 2.007 | 95.464 | engine + all groups + roci lib/bin |

Single rep per scenario on the shared-CPU machine; treat small
dev/fast differences as noise. Conclusions: every group edit is
isolated (only that group plus the executable rebuild; engine, OCI
core, command data, and sibling groups stay fresh); a shared engine
edit invalidates all groups, as the dependency direction requires;
release edits still pay ~78–95s ThinLTO relink regardless of group,
while `fast` edits cost ~1s. Clean-build regression vs baseline
remains ~4% dev / ~6% release (ticket 11). CI therefore tests with
`--profile fast` and keeps the `--release` build step; distributed
binaries keep ThinLTO until benchmarks justify changing it.
