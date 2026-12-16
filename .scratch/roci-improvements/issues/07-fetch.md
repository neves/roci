# 07: Add offline dependency preparation

**What to build:** Prepare locked host dependencies with mise run fetch so contributors can work after network access is disabled.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Resolve the host triple from the selected Rust compiler, fail if unavailable and run a locked Cargo fetch for that host. Keep this explicitly online step separate from tests.
2. Respect the selected Cargo home and existing registry configuration. Explain when a toolchain or lockfile change requires another fetch.

## Scope boundaries

Do not install system packages, reference tools or cross-compilation targets.

## Acceptance criteria and verification

- [ ] Use an empty temporary registry and an already installed toolchain. Fetch once, then compile the locked workspace from a fresh target directory with networking disabled.
- [ ] Repeat the fetch and verify the lockfile is unchanged. Demonstrate that a missing dependency in an unprepared cache fails offline without a network fallback.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
