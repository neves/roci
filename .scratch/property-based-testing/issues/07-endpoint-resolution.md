# 07: Property-test endpoint and region resolution

**What to build:** Ensure requests and work-request polling reach the intended service and realm and honor explicit endpoints.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [x] Generate supported combinations of service templates, regions and realms using a small independent table of known hosts. Include Object Storage namespace discovery.
- [x] Compare the resolved host, scheme and service labels with expected values. Check polling that changes service and explicit overrides that must retain the supplied endpoint.
- [x] Cover invalid region inputs at the validation boundary and verify a representative override using loopback without contacting OCI.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 107 covers public, UK government and dedicated domains, case-insensitive aliases, invalid regions, namespace discovery and work-request polling. The explicit override is verified by an HTTP request to a temporary loopback server.

Both focused offline runs passed. The warm workspace run passed 727 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
