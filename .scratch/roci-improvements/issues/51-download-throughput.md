# 51: Benchmark Object Storage downloads

**What to build:** Measure download throughput to files and streamed output without counting fixture setup or terminal rendering.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Serve deterministic payloads from loopback. Use a fresh temporary destination per sample and drain streaming output promptly while computing its digest.
2. Record payload size, destination mode, elapsed time, request count and completion status. Keep setup and post-run file checks outside the timed interval where possible.

## Scope boundaries

Keep upload scenarios and real service performance outside this ticket.

## Acceptance criteria and verification

- [x] Run empty, small and large payloads. Compare destination bytes, digest and CLI result with the source and confirm cleanup.
- [x] Simulate a short response and failed destination. Exclude invalid samples and check file state against the documented download behavior.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `performance.py download`, extending the ticket-50 loopback
TransferServer with HEAD/GET: deterministic payloads served from
127.0.0.1 only, fresh temporary destination per sample, streamed
stdout drained promptly in chunks while SHA-256 digesting (no terminal
rendering, no whole-buffer). Cases: empty/small (64 KiB)/large
(8 MiB) to file, empty/large to streamed stdout. Setup (payloads,
keys, server, destination) and post-run byte/digest/CLI-result checks
are outside the timed whole-CLI interval. JSON records payload
size+digest, destination mode, raw samples_ms, median/spread, request
count (2: HEAD probe + GET), completion status, verified cleanup,
and verified useful bytes/sec (empty payloads report no rate, not a
manufactured zero). Docs baseline added to docs/performance.md.

Verification (offline namespace, release binary, revision label
da62bc6; no Rust changed, so parity/coverage gates not applicable and
not claimed):
- `python3 -m unittest test_performance`: 41 tests OK, including new
  download validation (empty/small/large file+stream, short file and
  short streamed rejected, failed CLI excluded, wrong request
  sequence rejected, streaming runner drains/digests 4 MiB).
- Two real runs, 10 samples/2 warmups each, cleanup verified per
  sample and temporary_files_removed true, no leftovers. Medians
  run1/run2: empty file 19.70/19.75 ms; small file 3.2/3.2 MiB/s
  (19.63/19.46 ms); large file 67.6/67.5 MiB/s (118.36/118.55 ms,
  spread 1.45/1.81 ms); empty streamed 19.94/19.20 ms; large
  streamed 47.5/47.5 MiB/s (168.57/168.35 ms, spread ~51-52 ms).
- Fault rehearsals, both exit 1 with no sample reported:
  `--inject-fault short-response` (full Content-Length declared,
  1,000 bytes withheld): fresh destination absent, no temp leftovers;
  pre-existing destination content intact (atomic save); streamed
  mode emitted 8,387,608 of 8,388,608 partial bytes then CLI failed.
  `--inject-fault failed-destination`: missing-parent and
  destination-is-a-directory both exited nonzero, nothing created,
  directory intact and empty. Invalid samples excluded throughout.
- Upload benchmark re-run after the shared-server extension
  (2 samples, all 3 cases OK) to confirm no regression.
Limitations: loopback whole-CLI throughput including startup and two
signed requests; streamed rate includes Python harness drain+hash;
file rate includes atomic temp-file persist; not real OCI service
performance; multipart download (>128 MiB threshold) not exercised.
