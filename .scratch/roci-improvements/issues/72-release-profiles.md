# 72: Evaluate alternative release optimization profiles

**What to build:** Give maintainers an evidence-based decision about the distribution profile and the cost of ThinLTO.

**Blocked by:** [45 — Benchmark executable startup](45-startup.md), [49 — Track release executable size](49-binary-size.md), [52 — Automate existing compilation benchmarks](52-compilation.md)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Release engineering · P2

## Implementation approach

1. Build the current release profile and controlled alternatives from one revision in separate target directories. Distinguish local LTO from explicitly disabled LTO and hold unrelated flags constant.
2. Reuse the startup, artifact size and compilation benchmarks. Include clean and edited builds, executable size, startup latency and a representative command workload. Record variability and environment.

## Scope boundaries

Any proposed production profile change needs its own reviewed implementation.

## Acceptance criteria and verification

- [x] Verify equivalent CLI behavior on all candidates using the same inputs. Report repeated measurements with the baseline and confidence limitations.
- [x] Record the recommendation, trade-offs and rollback procedure. Show that normal release artifacts and settings were not overwritten during the experiment.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Evaluated ThinLTO (current) vs LTO disabled vs fat LTO at 1a44b37 in
separate target dirs via CARGO_PROFILE_RELEASE_LTO overrides, other
flags constant. Full table in docs/performance.md. Headlines: clean
3m16s/3m05s/2m57s; one-group edit rebuild 83.2s/14.2s/67.8s; size
19,663,232/19,473,256/18,842,680 B; startup medians (2x30)
1.58+1.49/1.65+1.43/1.43+1.35 ms; signed medians within spread
(one-page 5.95/5.65/5.38, paginated 10.77/11.05/10.50, table
5.47/5.62/5.26 ms). Runtime differences are within host noise; no
verified improvement claimed.

Behavior equivalence: --version/root --help/nested help
byte-identical across candidates; compute volume-attachment list
parity replay 5/5 PASS against each candidate via ROCI_TEST_BIN in
offline namespace. Normal release artifact/settings untouched
(separate target/prof-* dirs, removed after; edit probe reverted,
tree clean).

Recommendation: retain ThinLTO. Fat LTO is promising (4.2% smaller,
no measured penalty) but needs its own reviewed change with release
matrix link time/memory evidence; no-LTO edit speed already covered
by profile.fast. Rollback = single lto line + rebuild + gates.

Limitations: single clean-build run per candidate with warming
caches, one target/host, shared-CPU noise (startup spread 1.2-2.2ms,
signed up to 14.5ms), peak memory not compared.
