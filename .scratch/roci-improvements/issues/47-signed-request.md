# 47: Benchmark signed request execution

**What to build:** Measure user-visible latency for a signed request, a paginated operation and response rendering under controlled local conditions.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Benchmark

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Extend the existing IAM loopback benchmark with deterministic one-page and multi-page cases. Prepare keys and start the server outside timed sections.
2. Verify signatures, request targets and exact page progression. Record response size, request count, rendering mode and elapsed process time separately for each scenario.

## Scope boundaries

Do not include Internet latency or infer real OCI service performance.

## Acceptance criteria and verification

- [x] Run repeated samples and compare the rendered rows and request log to expected fixtures before accepting timing results.
- [x] Inject a bad signature expectation, missing page and wrong response body. Confirm invalid samples are identified and cannot improve the reported median.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `performance.py signed` extending the IAM loopback benchmark:
deterministic one-page (iam region list, 45 rows, JSON), multi-page
(iam user list --all, 3 pages x 20, exact page-token progression) and
table-rendering scenarios against a Python loopback fixture server.
Keys (openssl, temp home) and server prepared outside timed sections;
fresh process per sample. Each sample validates exit/stderr, exact
request-target sequence, rsa-sha256 signature via OpenSSL verification,
and rendered rows vs fixture before timing is accepted. Response bytes,
request count, rendering mode and elapsed time recorded separately per
scenario in JSON; docs/performance.md baseline added. No Internet
latency or real-OCI inference.

Verification (release binary, revision 436ade8):
- python3 -m unittest test_performance: 16 tests OK incl. fault
  injection at validation boundary.
- Two real runs in loopback namespace, 20 samples/case: one-page JSON
  median 18.59/18.20 ms; paginated 53.79/54.88 ms; table 11.75/11.96 ms.
- Fault rehearsals --inject-fault bad-signature|missing-page|wrong-body
  each exit 1 naming the invalid sample; no median reported.
Limitations: shared-CPU noise (paginated spread up to 32 ms); loopback
server in Python adds its own latency; no Rust changed.
