# 48: Measure peak memory consumption

**What to build:** Report peak resident memory for startup, a representative list and a larger response using a documented platform-specific method.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Measure each CLI child independently so fixture servers and previous processes do not inflate its peak. Record raw units, conversion to bytes and operating-system details.
2. Use deterministic inputs, identical output handling and a fresh process for each sample. Mark unsupported collection methods explicitly.

## Scope boundaries

Do not enforce a memory budget or compare unrelated operating systems here.

## Acceptance criteria and verification

- [x] Check the measurement with a controlled child that touches a known allocation. Run small and large responses and record their peaks and correct output.
- [x] Verify failed processes and missing measurements are not stored as zero. Repeat the sequence in reverse order to detect accidental cumulative accounting.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `performance.py memory` + scripts/peak-rss.c native helper:
per-child wait4 ru_maxrss (raw unit recorded, KiB Linux/bytes macOS,
converted to bytes), fresh process per sample, deterministic inputs,
identical output capture. Scenarios: startup --version, representative
iam region list (45 rows), larger response (5000 rows), output rows and
request targets validated. Unsupported platform/compiler fails
explicitly; failed processes and missing/zero measurements rejected.
Key finding: ru_maxrss high-water mark is inherited across fork, so
measuring from Python reported parent peak (17-22 MiB, order-dependent);
native helper floor ~1.2 MiB. Docs/performance.md records method.

Verification (release binary, revision 768d4ac, Linux):
- python3 -m unittest test_performance: 19 tests OK; controlled child
  touching 64 MiB measured >=64 MiB and <64+128 MiB; small/large/small
  sequence shows no cumulative accounting; failed child exit preserved.
- Real runs in loopback namespace, 10 samples/case, forward and
  --reverse: startup median 3.64/3.65 MiB, 45-row list 7.36/7.39 MiB,
  5000-row list 10.00/10.04 MiB; correct output every sample.
Limitations: Linux exercised only (macOS unit handled, untested);
helper needs a C compiler; no budget enforced per scope; no Rust changed.
