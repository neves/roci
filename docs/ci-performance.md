# CI performance

Measurements for the `Rust checks` workflow (`.github/workflows/check.yml`).
Raw sanitized inputs and the repeatable calculation live in
`.scratch/roci-improvements/ci-baseline-data.json` and
`scripts/ci_timing.py`:

```sh
python3 scripts/ci_timing.py collect <run-id>... -o data.json
python3 scripts/ci_timing.py analyze data.json --markdown
python3 -m unittest scripts.test_ci_timing  # from scripts/ directory
```

Only run/job/step identity and timestamps are stored. Cancelled runs,
failed runs, retries (attempt > 1, whose `created_at` predates the
attempt and inflates queue delay), and jobs with missing steps are
excluded from medians and listed separately.

## Baseline (ticket 26, 2026-12-16)

Ten runs collected; seven eligible (successful first attempts):
four pre-rust-cache (6264a8f…bf5748b) and three with
Swatinem/rust-cache (92f7cb1…af48644). Workflow structure (linux +
macos-15 + windows-2022 platform-smoke) was constant; code and cache
state were not, so era comparisons are indicative, not controlled.

| Era | n | Wall median (range) | Queue median | Runner-min median |
|---|---:|---|---|---|
| pre-cache | 4 | 528.5s (443–761) | 4s | 14.4 |
| rust-cache | 3 | 336s (321–372) | 4s | 10.5 |

Job duration medians: linux 516.5s → 332s, macos-15 139.5s → 120s,
windows-2022 216.5s → 186s. The linux job is the critical path in
every eligible run; its dominant step is "Verify and measure
coverage" (median 425s pre-cache, 274s with cache), followed by
"Prepare tools and locked dependencies" (84.5s → 24s; note this step
also shrank because `cargo install cargo-llvm-cov` hits the restored
cache — ticket 28). Cache restore itself costs a median 15s (linux),
8s (macos), 9s (windows); post-job save rounds to 0s in step
timestamps.

Queue delay to first job is negligible (median 4s), but individual
jobs can start late: in run 49664913867 (bf5748b) the macos-15 job
started 606s after run creation, extending wall time to 761s even
though the linux job took 624s. Wall time therefore cannot be
inferred from the critical job alone; the calculation reports queue,
wall, and summed runner minutes separately.

Excluded examples kept in the data: attempt 2 of 49679442578
(queue would read 537s), failed 49798434616, cancelled 49779588647.
