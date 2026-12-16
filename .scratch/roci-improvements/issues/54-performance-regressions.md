# 54: Detect significant performance regressions

**What to build:** Warn when measured performance deteriorates beyond expected variation and show what evidence supports the warning.

**Blocked by:** [53 — Store historical performance results](53-performance-history.md)

**Status:** resolved

**Type:** Reporting

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Select comparable historical samples, require sufficient observations and use configurable absolute and relative tolerances with a documented measure of spread. Account for higher-is-better throughput.
2. Start with startup history and register other available metrics incrementally. Report baseline, candidate, sample sizes, uncertainty and reason for each classification.

## Scope boundaries

Do not create blocking performance gates until the team reviews measured false positives.

## Acceptance criteria and verification

- [x] Test stable, noisy, improved and consistently worse datasets for latency and throughput. Verify a single outlier cannot masquerade as a sustained regression.
- [x] Return insufficient evidence for new environments or too few samples. Publish warnings without failing ordinary CI during calibration.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added non-blocking regression detection to `scripts/performance_history.py` (`regressions` subcommand), documented in `docs/performance.md` ("Regression warnings"). No Rust code changed and no blocking gate was created.

Implementation:
- `regressions --baseline-revision A --candidate-revision B [--metric] [--workload] [--profile] [--environment] [--relative-tolerance] [--absolute-tolerance] [--min-samples] [--format json|text]` over the ticket-53 history. It starts with startup history and registers every other available metric incrementally: all series present for the candidate revision are compared (command-resolution, signed-request, peak-memory, upload/download latency and throughput, binary size, compilation), with no waiting on unrelated families. Each candidate series matches only baseline runs of the identical compatibility key (metric, unit, direction, workload, profile, platform/environment label); runs of one revision are pooled, with run ids and counts reported.
- Effect is the direction-aware worsening of the median (positive = worse for both latency and higher-is-better throughput). Documented spread measure is the median absolute deviation (robust sigma = 1.4826 × MAD), so a single outlier can neither move the median nor inflate the spread. A `regression` warning requires all of: at least `--min-samples` samples per side (default 10); median worsening beyond BOTH the relative tolerance (default 10%, `--relative-tolerance`) and the absolute tolerance in the metric unit (per-metric calibration defaults — 1 ms latencies, 1 MiB peak memory, 64 KiB binary/archive size, 1 s compilation, 0 for throughput whose scale depends on payload — overridable with `--absolute-tolerance`); worsening beyond 3 combined median standard errors (1.2533 × robust sigma / √n per side); and a sustained shift (≥75% of candidate samples on the worse side of the baseline median).
- Classifications: `regression` (warning), `stable`, `improved` (symmetric evidence), `inconclusive` (beyond tolerances but not sustained/significant against the spread — the noisy case), and `insufficient-evidence` (too few samples, no compatible baseline such as a new environment, or zero baseline median). Every entry reports metric/unit/direction/workload/profile/environment, baseline and candidate medians, MAD, robust sigma, sample/run counts and run ids, effect (absolute, relative, worse/better sample shares), tolerances, uncertainty (combined median standard error, effect in standard errors, required multiples) and a human-readable reason.
- Non-blocking calibration contract: whenever a report is produced the command exits 0, even with warnings (`"blocking": false` in JSON), so ordinary CI can import benchmark output, publish the report as an artifact and never fail on it. Only malformed history or invalid arguments (negative tolerance, `--min-samples < 1`) exit 1. Docs describe the calibration process: review published warnings against known changes, tune defaults to observed runner-pool variation, and only then consider a blocking gate as a separate reviewed change.

Verification (tested revision `9c109cf` plus these changes):
- `python3 -m unittest discover -s scripts -p 'test_performance_history.py'` — 25 tests OK (16 from ticket 53 plus 9 regression tests). Latency and throughput each cover stable, noisy (median beyond tolerances but huge MAD / low consistency → `inconclusive`, no warning), improved and consistently worse (`regression` with effect/tolerances/uncertainty/reason asserted) datasets. A single 1000 ms outlier among 11 normal samples (and a single fast outlier) classifies `stable`, never a sustained regression or fake improvement. Too-few-samples on either side and a candidate in a new environment (Darwin/arm64 vs Linux/x86_64 baseline) return `insufficient-evidence` with reasons; lowering `--min-samples` makes the same data decidable. Absolute and relative tolerances are each shown to be necessary (+25% but +0.5 ms is stable until `--absolute-tolerance 0.1`; +5 ms but +5% is stable until `--relative-tolerance 0.01`). All-metric registration is verified in one report (startup + download throughput warn; peak-memory + compilation stable). Pooling two baseline runs (12 samples, 2 runs) is verified. CLI tests assert exit 0 with a warning in both JSON and text formats, and exit 1 for a negative tolerance.
- Real rehearsal on the ticket-53 scratch history: a second real startup run (`performance.py startup --binary target/release/roci --profile release --samples 20 --warmups 3`, imported as revision `9c109cf`, run `run-c9d1a4e3f2524824acafca05`; the binary is unchanged since `9c109cf` is tooling-only) compared against the `24a4ffe` baseline classified `stable`, 0 warnings, exit 0: baseline median 2.104 ms (20 samples, MAD 0.325) vs candidate 1.925 ms (20 samples, MAD 0.241), −8.5% worsening within the 1 ms / 10% tolerances.
- `python3 -m py_compile scripts/performance_history.py scripts/test_performance_history.py` OK.

Limitations: defaults are calibration starting points, not measured false-positive rates — no CI history exists yet to calibrate against, and this host's startup medians historically varied ~20% run to run, so same-environment repeated runs matter more than the exact thresholds; the report is evidence for review, not a gate. Median/MAD statistics assume pooled samples within a revision are exchangeable; a candidate split across two very different runner pools under one environment label can still look noisy (use `--environment-label` at import). Binary-size series have one value per run, so they need ≥10 runs per revision at the default `--min-samples` (or an explicit lower value) before they can warn. Full local CI/parity were not run: this ticket changes only Python benchmark tooling, its tests and documentation, with no Rust, command-data or dispatch changes.
