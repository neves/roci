# 07: Add offline dependency preparation

**What to build:** Prepare locked host dependencies with mise run fetch so contributors can work after network access is disabled.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Resolve the host triple from the selected Rust compiler, fail if unavailable and run a locked Cargo fetch for that host. Keep this explicitly online step separate from tests.
2. Respect the selected Cargo home and existing registry configuration. Explain when a toolchain or lockfile change requires another fetch.

## Scope boundaries

Do not install system packages, reference tools or cross-compilation targets.

## Acceptance criteria and verification

- [x] Use an empty temporary registry and an already installed toolchain. Fetch once, then compile the locked workspace from a fresh target directory with networking disabled.
- [x] Repeat the fetch and verify the lockfile is unchanged. Demonstrate that a missing dependency in an unprepared cache fails offline without a network fallback.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.fetch]`: resolves the host triple from `rustc -vV` (fails
clearly if unavailable) and runs `cargo fetch --locked --target <host>`,
respecting CARGO_HOME/registry config. Explicitly online, separate from
tests; description notes rerunning after toolchain/lockfile changes.

Verified at 9b92410 + this change:
- Empty temporary CARGO_HOME: fetch exit 0, 122M registry populated.
- Fresh target dir, loopback-only namespace, offline wrapper:
  `cargo build --locked --workspace` exit 0 in 1m46s using only the
  fetched cache.
- Repeat fetch: Cargo.lock sha256 unchanged.
- Unprepared empty cache offline: exit 101, "no matching package named
  base64 found", no network fallback.
