# 04: Add workspace testing

**What to build:** Make mise run test exercise every workspace member. Plain Cargo testing defaults to the root package and can miss group tests.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Run locked workspace tests through the existing offline wrapper in a fresh loopback-only Linux namespace. Preserve Cargo test discovery and the project’s ignored-test conventions.
2. Use Cargo’s workspace selection so new crates are included automatically. Explain the Linux prerequisites and how to populate the cache separately.

## Scope boundaries

Do not replace this with the full coverage pipeline or download dependencies inside isolation.

## Acceptance criteria and verification

- [ ] Compare package and test identities with direct workspace discovery at the same revision. Account for ignored tests, integration targets and doctests.
- [ ] Introduce a failing test in a disposable member. Verify nonzero status and confirm missing namespace support stops execution before any tests start.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
