# 101: Benchmark coverage test workers

**Status:** resolved

**Type:** Benchmark

**Blocked by:** None

Compare one, two, and four test workers in the loopback-only namespace with strict SoftHSM checks. Use a warm, shared instrumented build and fresh coverage data per run. Compare test outcomes, the parity report, and the zero-uncovered coverage gate before choosing a worker count.

## Answer

Measured revision `cd598cd` on a Linux host with four logical CPUs, Rust 1.100.1, and cargo-llvm-cov 0.9.4. Ran each setting once in sequence through `scripts/offline.sh` with only loopback available and `ROCI_REQUIRE_TESTS=1`. Built the instrumented workspace once with `cargo llvm-cov --locked --workspace --no-report -- --list`. Before each timed run, cleared the raw profiles with `cargo llvm-cov clean --profraw-only`, then used the same test and report commands as `scripts/coverage.sh` with a separate parity output path.

| Test workers | Tests | Tests and report | Result |
| ---: | ---: | ---: | --- |
| 1 | 273 s | 289 s | Passed |
| 2 | 235 s | 251 s | Passed |
| 4 | 197 s | 211 s | Stopped early after a transport test failure |

The two successful runs each passed 714 tests with the same two ignored tests, including a passing SoftHSM signing test. The coverage tables and parity reports were byte-for-byte identical. Coverage reported zero missed regions, functions, and lines. All 9,575 recorded parity cases passed, including in the four-worker run. Its `backup_copy_polls_the_destination_region` test failed while waiting for the CLI's connection, so Cargo skipped the remaining test binaries and the coverage report failed its thresholds. That run's elapsed time represents incomplete work.

Set the coverage runner to two workers. It saved 38 seconds (13%) in the warm local comparison. A separate run of the updated `scripts/coverage.sh` through the loopback-only wrapper passed with its normal workspace cleanup and reproduced the serial test outcomes, coverage table, and parity JSON.
