# 52: Automate existing compilation benchmarks

**What to build:** Make the existing clean, warm and single-edit compilation measurements repeatable across development, fast and release profiles.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Extend the current JSON-producing benchmark rather than replacing it. Record compiler, machine, jobs, wrapper state, Cargo freshness and target directories for each profile.
2. Run controlled edits to a group and shared engine in disposable source copies. Preserve the developer’s sources and caches on interruption. Explain that final binary timing includes linking.

## Scope boundaries

Do not change release optimization or report Cargo freshness as a compiler-cache hit.

## Acceptance criteria and verification

- [x] Compare a clean build, unchanged rebuild and independent group edits. Verify which targets actually rebuilt and report medians and spread by profile.
- [x] Simulate failure during an edit and start with unrelated local changes. Check original file digests and existing build artifacts are untouched.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Extended the existing JSON compilation benchmark (`scripts/benchmark-builds.py`, from command-crates tickets 01/11/16) instead of replacing it, and documented it in `docs/performance.md` ("Compilation"). No release optimization changed (`[profile.release]` strip/ThinLTO/panic=abort recorded in every context record and untouched in `Cargo.toml`).

Implementation:
- Defaults are now `--reps 2 --profiles dev,fast,release --edits object-storage,compute,shared` (`--edits all` covers every group plus shared; `--jobs`, `--keep-wrapper`, `--work-dir`, `--remove-work-after`, `--timeout`, `--json-only` added; `--skip-clean` kept).
- Builds run in a disposable source copy (`Cargo.toml`/`Cargo.lock`, `src/`, `crates/`, `data/`, plus `.cargo`/toolchain files if present) with per-profile target directories under the marked work directory `target/benchmark-compilation/` (a `--work-dir` outside `target/`, or a non-empty unmarked directory, is refused; deletion only happens inside the marked directory). Developer sources are never edited, so interruption cannot leave a benchmark edit in the tree; the copy is staged and renamed so a mid-copy interruption cannot leave a partial copy to reuse. Unrelated local changes are allowed, copied as-is and recorded. Original edit-target/Cargo digests, git status and existing `target/{debug,fast,release}/roci` size/mtime/SHA-256 are snapshotted before and verified unchanged after, including on failure/interruption (SIGTERM is converted to the same path; the cargo process group is stopped). Partial rows are appended to `<work-dir>/results.jsonl` as they complete. `TMPDIR` is set to the disk-backed `<work-dir>/tmp`.
- Output is JSON lines: a context record (rustc/cargo versions, host triple, LLVM, machine/CPU model/count/memory/loadavg, jobs requested/env/effective, inherited vs effective `RUSTC_WRAPPER`/`RUSTC_WORKSPACE_WRAPPER` with sccache path/env state, profile definitions, per-profile target directories and whether they existed, source digest/copy reuse, cache state, original-state snapshot), one record per build (seconds, command, rebuilt names/count, fresh count, artifact total), and a summary record with median/min/max/spread and rebuilt sets by profile and scenario, plus a human table unless `--json-only`.
- Rebuilt targets from Cargo JSON (`fresh == false`) are verified exactly before a timing is accepted: warm rebuilds nothing; a group edit rebuilds only that group plus `roci(lib)`/`roci(bin)`; a shared-engine edit rebuilds `roci_cli_engine(lib)`, all five groups and `roci(lib)`/`roci(bin)` (command-data/oci-core stay fresh); clean must rebuild the whole workspace set. Edits accumulate comment markers in the disposable copy, so each timed build is one single-file change from the previous state with no untimed restore build. The wrapper is disabled by default so sccache cannot mask recompilation (`--keep-wrapper` opts in); the context and docs state that Cargo freshness is not a compiler-cache hit, and that the timed whole-`cargo build` interval includes final `roci(bin)` linking (and ThinLTO in release), which Cargo does not split out.
- `scripts/test_benchmark_builds.py` (14 tests, fake cargo/rustc mimicking Cargo freshness) covers freshness parsing, exact rebuilt-set validation including sibling-group and shared cases, median/spread, profile/jobs command construction, wrapper-state recording, work-dir guards, a full isolated run with an unrelated local change, `--skip-clean` settle/reuse, and both fault rehearsals. Wired into `scripts/ci.sh`.

Verification (tested revision `1cd444d` plus these changes; `export PATH="$HOME/.cargo/bin:$PATH"`, `TMPDIR=$PWD/target/tmp`):
- `python3 -m unittest discover -s scripts -p 'test_benchmark_builds.py'` — 14 tests OK (2.7 s). `python3 -m py_compile scripts/benchmark-builds.py scripts/test_benchmark_builds.py` and `bash -n scripts/ci.sh` OK. `--edits nope` exits 1 with the allowed list.
- Main run, started with an unrelated local change present (appended comment in `README.md`, reverted afterwards; the ticket/script changes were also uncommitted) and `RUSTC_WRAPPER=sccache` inherited (sccache not installed; effective wrapper recorded as `""`): `RUSTC_WRAPPER=sccache python3 scripts/benchmark-builds.py --reps 2 --profiles dev,fast,release --edits object-storage,compute,shared` — exit 0 in ~25.6 min on this ~1.5-shared-CPU VM (AMD EPYC 9D25, 4 visible CPUs, 7.8 GiB, rustc/cargo 1.100.1, Cargo default jobs). External `sha256sum -c` over all six edit targets, `Cargo.toml`, `Cargo.lock`, `README.md` and `target/{debug,fast,release}/roci` passed before/after, and the script's own original-state verification passed. Medians in seconds, spread (max-min) in parentheses; clean rebuilt 186 targets (dev) / 191 (fast, release) with 0 fresh, warm rebuilt 0, group edits rebuilt exactly 3, shared edits exactly 8, rebuilt sets consistent across reps:

  | Scenario | dev | fast | release |
  | --- | ---: | ---: | ---: |
  | clean | 91.960 (3.442) | 196.178 (2.285) | 193.177 (1.669) |
  | warm unchanged | 0.677 (0.962) | 0.784 (1.146) | 0.803 (1.138) |
  | edit object-storage | 2.804 (1.207) | 1.244 (0.037) | 87.188 (3.508) |
  | edit compute | 2.307 (0.182) | 1.062 (0.357) | 83.055 (5.357) |
  | edit shared engine | 3.983 (2.208) | 2.727 (1.412) | 96.933 (1.341) |

  Warm rep 1 was 1.16–1.37 s (first-touch filesystem effects) and rep 2 0.20–0.23 s in every profile, so the 2-rep warm median is a midpoint, not a steady state.
- Failure rehearsals with the unrelated change still present, reusing the disposable dirs: `--reps 1 --profiles dev --skip-clean --inject-fault edit-failure` exited 1 (compile error in the disposable copy's `roci-compute`), and `--inject-fault interrupt-after-edit` exited 130; neither emitted a summary record, both printed "original developer state verified unchanged", and the external digest check passed after both. The unrelated `README.md` change was then reverted and the tree contains only this ticket's changes.
- After a final portability tweak to build-process stopping, unit tests were re-run green and a real-cargo check `RUSTC_WRAPPER=sccache python3 scripts/benchmark-builds.py --reps 1 --profiles dev --skip-clean --edits object-storage --json-only` exited 0 (settle/warm rebuilt nothing; edit rebuilt exactly `roci(bin)`, `roci(lib)`, `roci_object_storage(lib)`; original state verified). That single dev edit took 6.320 s, well above the baseline median — shared-CPU noise, recorded here rather than hidden.

Limitations: 2 repetitions on one shared-CPU VM, so small dev/fast differences and the warm median are noise-dominated; comment-only edits measure crate recompilation plus final link, not real codegen changes; link/ThinLTO time is not separable from the binary artifact; the shared Cargo registry cache is warm and builds are `--offline`, so clean means an empty disposable target directory, not cold caches or a cold OS page cache; sccache itself was not installed, so only its recorded wrapper state (inherited `sccache`, effective disabled) was exercised, not a `--keep-wrapper` cache-hit run; the kept work directory is ~1.9 GiB (delete `target/benchmark-compilation/` or pass `--remove-work-after`). Full local CI / parity were not run: this ticket changes only benchmark tooling, its tests and documentation, with no Rust, command-data or dispatch changes.
