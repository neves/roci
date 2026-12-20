# 05: Property-test Object Storage download integrity

**What to build:** Verify which local files may change during a bulk download, including dry runs, conflicts and interrupted transfers.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Testing

**Priority:** P1

## Acceptance criteria

- [x] Generate small temporary directory trees with nested names, pre-existing files, file and directory conflicts and a controlled sibling directory. Record initial paths and bytes.
- [x] Check that successful writes stay under the destination, unrelated entries survive and dry runs leave the tree unchanged. Check conflict handling against recorded behavior.
- [x] Serve complete and truncated payloads over loopback. Verify failure status and preservation of previously installed data for interrupted staged downloads, including temporary file cleanup.
- [x] Run twice offline with a fixed seed, explicit case and shrink limits and disposable failure persistence. Verify boundary coverage and reproducibility. Promote meaningful minimized failures to stable regressions.
- [x] Check compatibility-sensitive behavior against OCI CLI 3.98.0 on Python 3.12 using recorded cases, loopback fixtures and temporary credentials where applicable.
- [x] Update the [timing report](../timing.md) with the new suite duration, warm workspace total, change from the preceding measurement and cumulative change from baseline. Commit the measurement with the implementation.

## Answer

Seed 105 runs 64 generated sync downloads with a test signer and loopback responses. All six scenarios are required. Snapshots include sibling paths, directories and every byte. The existing truncated-transfer executable regression checks the exit status. The focused time is from the second run because this test shares a binary. An initial workspace attempt stopped on Text file busy in the package-managed update test, which passed in isolation and on the unchanged rerun.

Both focused offline runs passed. The warm workspace run passed 722 tests with 2 ignored, including a successful manifest replay. See the [timing report](../timing.md) for the measured costs.
