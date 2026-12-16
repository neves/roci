# 46: Benchmark command resolution

**What to build:** Measure the end-to-end cost of rendering help at several levels of the command tree.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Select root help, a service, a nested generated path and a custom command. Record expected headings and representative flags for each choice.
2. Build once and run fresh processes with identical output capture, environment, warm-up and sampling rules. Preserve per-command measurements and output byte counts.

## Scope boundaries

Label the metric as resolution plus rendering. Avoid interpreting it as isolated parser CPU time.

## Acceptance criteria and verification

- [x] Verify each invocation returns the intended help with no requests or configuration side effects. Compare repeated medians and dispersion per path.
- [x] Test a misspelled path and a fixture returning the wrong help page. Reject both even when the process exits quickly.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `performance.py help`: root, service (iam), nested generated
(iam availability-domain list) and custom (compute volume-attachment
list) help in fresh processes, identical capture/env/warm-up/sampling.
Per-case expected exit/stream (service help stderr+exit 2 per reference),
usage heading and representative flags pinned, output byte counts must
be stable, isolated home snapshot must stay empty (no config side
effects/requests). Labeled resolution plus rendering in output and
docs/performance.md, with baseline table.

Verification (release binary from 74b0e8f tree, rustc 1.100.1):
- python3 -m unittest test_performance: 13 tests OK, including wrong
  help page, misspelled-path error page, side-effect-creating fixture
  and unknown case, all rejected.
- Two real runs in loopback namespace via scripts/offline.sh, 30
  samples/case: root 25,782 B median 7.22/6.31 ms; iam 2,892 B
  12.36/11.81 ms; generated 2,569 B 10.55/10.41 ms; custom 3,775 B
  12.54/11.90 ms. Repeated medians within ~1 ms per path; spreads
  1.18-9.94 ms recorded per run in JSON.
Limitations: shared-CPU host noise (service spread ~9 ms); warm cache;
no Rust changed, coverage/manifest not rerun.
