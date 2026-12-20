# 05: Property-test Object Storage download integrity

**What to build:** Verify which local files may change during a bulk download, including dry runs, conflicts and interrupted transfers.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [ ] Generate small temporary directory trees with nested names, pre-existing files, file and directory conflicts and a controlled sibling directory. Record initial paths and bytes.
- [ ] Check that successful writes stay under the destination, unrelated entries survive and dry runs leave the tree unchanged. Check conflict handling against recorded behavior.
- [ ] Serve complete and truncated payloads over loopback. Verify failure status and preservation of previously installed data for interrupted staged downloads, including temporary file cleanup.
- [ ] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [ ] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [ ] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.
