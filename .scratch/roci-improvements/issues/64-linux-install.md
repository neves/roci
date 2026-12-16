# 64: Verify clean Linux installations

**What to build:** Show that an extracted Linux release runs independently of the checkout, developer tools and Oracle CLI.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** Release engineering · P2

## Implementation approach

1. Use the staged Linux archive on a compatible clean runner. Extract into a temporary directory with a new home and a restricted executable search path. Keep the test harness outside the installed product.
2. Run the installed executable by absolute path from an unrelated directory. Check version, nested help and a signed loopback request using disposable credentials.

## Scope boundaries

Do not publish or install into system locations.

## Acceptance criteria and verification

- [ ] Verify archive contents, executable permissions and notice. Compare output and request evidence against expected results with no source directory mounted.
- [ ] Remove an expected archive member in a fixture and verify the check fails instead of finding a developer-installed binary. Confirm temporary files are cleaned up.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
