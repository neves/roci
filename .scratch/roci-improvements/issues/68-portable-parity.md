# 68: Establish portable parity subsets

**What to build:** Make the same representative compatibility cases run on Linux, macOS and Windows with explicit reasons for exclusions.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Release engineering · P2

## Implementation approach

1. Classify fixtures by OS assumptions such as permissions, path separators, process handling and unavailable system tools. Select a stable set of portable IDs covering success and failure.
2. Reuse fixture comparison and temporary credentials. Enforce local-only endpoints and isolation equivalent to the existing supported platform harness, documenting any environment limitations.

## Scope boundaries

Do not normalize away real behavior differences or treat a portable subset as full parity.

## Acceptance criteria and verification

- [ ] Compare selected and executed IDs on all three platforms. Record a reason and scope for every exclusion and fail on unexpected omissions or empty selection.
- [ ] Inject a platform-independent output mismatch and confirm it fails everywhere exercised. Keep the complete Linux manifest and coverage gates intact.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
