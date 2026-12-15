# 29: Remove temporary adapters and unused dependencies

**What to build:** The CLI and existing library users reach one implementation per extracted behavior through a one-way dependency graph.

**Blocked by:** 03, 05, 07, 09, 12, 15, 16, 20, 21, 23, 28

**Status:** ready-for-agent

**Type:** Refactoring

## Implementation order

1. Inventory remaining forwarding functions, re-exports, duplicated helpers and direct dependency uses across production, tests and build scripts. Classify each as public compatibility, CLI policy, error translation or redundant forwarding.
2. Remove only redundant private forwarding and unreferenced copies. Keep roci::federation and roci::session imports working. Retain CLI-owned prompts, configuration, renewal, persistence and side effects. Preserve distinct request and login expiry rules.
3. Inspect Cargo dependency trees and feature sets. Core must build without roci or roci-command-data. Remove unused direct dependencies only after checking test-only uses. Keep the pinned versions and shared lockfile. Avoid unrelated module renaming.

## Acceptance criteria

- [ ] Build core independently and run its tests in isolation. Compile the full workspace and all targets. Existing external-style certificate and session tests compile without import rewrites. Compare dependency and public-import inventories before and after.
- [ ] Run workspace formatting, lint and tests plus full manifest parity. Review the diff for fixture changes, duplicate implementations and moved CLI policy. Record any adapter retained and why.
- [ ] Run the [shared verification steps](../spec.md#verification) and record the results. Preserve recorded outputs and request order. Report any blocked checks explicitly.

## Comments
