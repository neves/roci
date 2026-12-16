# 47: Benchmark signed request execution

**What to build:** Measure user-visible latency for a signed request, a paginated operation and response rendering under controlled local conditions.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Extend the existing IAM loopback benchmark with deterministic one-page and multi-page cases. Prepare keys and start the server outside timed sections.
2. Verify signatures, request targets and exact page progression. Record response size, request count, rendering mode and elapsed process time separately for each scenario.

## Scope boundaries

Do not include Internet latency or infer real OCI service performance.

## Acceptance criteria and verification

- [ ] Run repeated samples and compare the rendered rows and request log to expected fixtures before accepting timing results.
- [ ] Inject a bad signature expectation, missing page and wrong response body. Confirm invalid samples are identified and cannot improve the reported median.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
