# 03: Add release builds

**What to build:** Give maintainers a mise run release task that produces the same optimized standalone CLI as the distribution build.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Call the workspace’s locked release build from the repository root. Inherit the release profile, including ThinLTO, stripping and panic behavior.
2. Document the artifact location and distinguish compilation from packaging. Verify the command respects an alternate target directory.

## Scope boundaries

Do not change release settings, tag versions or trigger distribution.

## Acceptance criteria and verification

- [x] Compare version, root help and nested command help with a direct locked release build at the same revision.
- [x] Run a representative signed loopback case against the built binary. Confirm no fast-profile artifact was substituted and no archive was published.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.release]`: `cargo build --locked --release`, inheriting
ThinLTO/strip/panic settings; README documents target/release/roci,
$CARGO_TARGET_DIR override, and compilation vs packaging. No release
settings, tags, or distribution changed.

Verified at 53e23cb + this change:
- Empty CARGO_TARGET_DIR: `mise run release` built in 3m07s,
  19,488,328-byte executable at verify-release/release/roci; no archive
  produced.
- --version, --help, and `iam availability-domain list --help` byte-
  identical (cmp) to direct `cargo build --locked --release` binary,
  same exit codes.
- Signed loopback replay against the built release binary via
  ROCI_TEST_BIN inside the offline namespace:
  PASS generated-iam-availability-domain-list, 1 passed.
