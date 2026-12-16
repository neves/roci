# 50: Benchmark Object Storage uploads

**What to build:** Measure single-part and multipart upload throughput with controlled payload sizes and parallelism.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Generate deterministic files outside timing. Configure a loopback server to accept the expected upload sequence and collect per-part offsets, byte counts and content digests.
2. Measure transfer duration separately from fixture creation. Record part size, concurrency, retries, total payload and verified useful bytes per second.

## Scope boundaries

Never contact a real bucket or tune production transfer defaults here.

## Acceptance criteria and verification

- [ ] Cover a small object, an exact part boundary and a final short part. Validate reconstructed content and completion ordering before accepting a sample.
- [ ] Inject a failed part and duplicate delivery. Ensure partial uploads never count as successful throughput and teardown removes temporary files.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
