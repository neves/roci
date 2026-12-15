# 30: Verify workspace CI and full offline compatibility

**What to build:** A fresh checkout exercises core and Roci together and detects compatibility regressions in the normal CI workflow.

**Blocked by:** 29

**Status:** ready-for-agent

**Type:** Integration verification

## Implementation order

1. Inspect the actual CI entry point, offline guard, formatting, lint, release build, test and coverage package selection. Confirm the core tests are discovered by name. Use explicit workspace or package selection wherever defaults miss intended members.
2. Ensure core is included in coverage instrumentation and reporting. Keep zero uncovered lines, functions and regions. Preserve existing generated-data treatment, release profiles, locked builds and offline isolation. Fix missing tests instead of excluding moved code.
3. Run the repository CI entry point in its loopback-only namespace with all prerequisites. Also run the locked release workspace suite and explicit manifest_status replay. Check for skipped suites, missing SoftHSM and unavailable coverage tools.

## Acceptance criteria

- [ ] Record actual commands, test counts, coverage totals and parity summary. Verify all command cases match the pinned baseline, including status, stdout, stderr, signed exchanges and side-effect order. No updated goldens or real credentials.
- [ ] Confirm default release build still produces roci. Document the workspace test invocation in development guidance if changed. Record blocked checks explicitly and keep the ticket open until the required checks pass.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
