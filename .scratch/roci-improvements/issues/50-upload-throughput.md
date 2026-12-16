# 50: Benchmark Object Storage uploads

**What to build:** Measure single-part and multipart upload throughput with controlled payload sizes and parallelism.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Generate deterministic files outside timing. Configure a loopback server to accept the expected upload sequence and collect per-part offsets, byte counts and content digests.
2. Measure transfer duration separately from fixture creation. Record part size, concurrency, retries, total payload and verified useful bytes per second.

## Scope boundaries

Never contact a real bucket or tune production transfer defaults here.

## Acceptance criteria and verification

- [x] Cover a small object, an exact part boundary and a final short part. Validate reconstructed content and completion ordering before accepting a sample.
- [x] Inject a failed part and duplicate delivery. Ensure partial uploads never count as successful throughput and teardown removes temporary files.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `performance.py upload`: deterministic payload files generated
outside timing, loopback-only fixture server (never a real bucket, no
production defaults tuned) accepting the expected sequence and
recording per-part offsets/byte counts/SHA-256 digests. Cases: small
single-part 64 KiB; exact boundary 8 MiB as 8x1 MiB parts
(--part-size 1, --parallel-upload-count 4); final short part
8 MiB + 512 KiB as 9 parts. Every sample validates create/part/commit
ordering, commit part list order, each delivery's digest, CLI
stdout/stderr/exit, and reconstructed-object digest before its timing
counts. JSON records part size, concurrency, retry config
(--no-retry baseline), observed retries, payload+digest, raw
samples_ms, median/spread summary, and verified useful bytes/sec
(payload counted once). Temporary files/home removal is verified
(`temporary_files_removed: true`, no leftovers found). Docs baseline
added to docs/performance.md.

Verification (offline namespace, release binary 19,645,624 bytes,
revision label 6e7c309; no Rust changed, so parity/coverage gates not
applicable and not claimed):
- `python3 -m unittest test_performance`: 35 tests OK, including new
  upload validation: exact boundary has no short/empty part, final
  short part size, duplicate identical counted once, conflicting
  duplicate rejected, partial upload rejected, failed CLI/missing
  commit rejected, commit order enforced, reconstruction mismatch
  rejected.
- Two real runs, 10 samples/2 warmups each. Median verified useful
  throughput run1/run2: small 4.9/5.1 MiB/s (12.66/12.35 ms, 1
  request); exact boundary 121.5/131.1 MiB/s (65.86/61.10 ms, 10
  requests, 8 deliveries, 0 retries); final short part
  111.4/116.2 MiB/s (76.29/73.25 ms, 11 requests, 9 deliveries).
  Multipart spread 12.6-39.7 ms on this shared-CPU host.
- Fault rehearsals: `--inject-fault failed-part` exited 1, sequence
  create+9 part deliveries, no commit, no sample reported (partial
  never counts). `--inject-fault duplicate-part` (part 2 first
  delivery HTTP 500, client retry redelivers) succeeded with
  retries=1, 10 deliveries for 9 parts, payload 8,912,896 bytes
  counted once, 7.54 MiB/s including retry backoff.
Limitations: whole-CLI-invocation loopback throughput including
startup/signing/create/commit; small-object rate is startup-bound;
not real OCI service performance; 1 MiB parts via explicit
--part-size, production 128 MiB default not exercised.
