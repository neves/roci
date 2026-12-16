# 45: Benchmark executable startup

**What to build:** Measure how long a fresh Roci process takes to return version output, with enough context to reproduce the result.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Reuse the existing startup harness where possible. Build once, execute a fresh process per sample with an isolated home and measure elapsed time using a monotonic clock.
2. Define warm-ups, repetitions and timeout behavior. Record raw samples, median, spread, executable identity, profile and host details. Describe operating-system cache conditions.

## Scope boundaries

Exclude compilation, help rendering and network work from the startup metric.

## Acceptance criteria and verification

- [x] Verify every sample reports the expected version, exit status and streams. Repeat a run on the same machine and compare variation.
- [x] Use a failing executable and timeout fixture. Confirm failures and invalid output cannot appear as fast successful samples.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built scripts/performance.py `startup` subcommand reusing the existing
fresh-process --version workload from tests/iam_smoke.rs startup_benchmark,
with isolated home, monotonic clock (perf_counter), configurable warm-ups/
samples/timeout, and JSON output: raw samples, median/p95/min/max/spread/
stdev, binary bytes+sha256, profile, revision, host, warm-cache note.
Every sample (warm-ups included) must exit 0 with exact "<version>\n"
stdout and empty stderr or the run aborts with no timing reported.
Procedure and baseline recorded in docs/performance.md. Compilation, help
rendering and network excluded per scope.

Verification (revision 5f68292, rustc 1.100.1, release ThinLTO binary
19,645,624 bytes built once with cargo build --locked --release):
- python3 -m unittest test_performance (in scripts/): 9 tests OK,
  including failing executable, wrong version, stderr noise, missing
  executable and timeout fixtures, none reported as samples.
- Two real runs in loopback-only namespace via scripts/offline.sh,
  50 samples/5 warm-ups each: run 1 median 7.12 ms (min 5.78, p95 8.27,
  max 8.66, spread 2.88); run 2 median 5.77 ms (min 5.52, p95 6.78,
  max 6.89, spread 1.37). Every sample verified version 0.0.1, exit 0,
  empty stderr.
Limitations: shared-CPU VM (~1.5 CPUs, 4 visible) gives ~20% run-to-run
median variation; warm page cache only, no cold-cache measurement; no
Rust changed, so coverage/manifest not rerun.
