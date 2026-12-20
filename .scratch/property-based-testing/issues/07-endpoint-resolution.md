# 07: Property-test endpoint and region resolution

**What to build:** Ensure requests and work-request polling reach the intended service and realm and honor explicit endpoints.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [ ] Generate supported combinations of service templates, regions and realms using a small independent table of known hosts. Include Object Storage namespace discovery.
- [ ] Compare the resolved host, scheme and service labels with expected values. Check polling that changes service and explicit overrides that must retain the supplied endpoint.
- [ ] Cover invalid region inputs at the validation boundary and verify a representative override using loopback without contacting OCI.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
