# 05: Add focused command-group testing

**What to build:** Let contributors run mise run group followed by a package suffix such as object-storage, without testing sibling services.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Accept one literal positional argument, resolve the roci-prefixed package through Cargo and select only that package. Preserve hyphens and reject patterns that could select multiple packages.
2. Use the normal locked test profile and retain package-specific test failures. Document the difference between compiling transitive dependencies and running sibling tests.

## Scope boundaries

Avoid a second hard-coded registry of workspace members.

## Acceptance criteria and verification

- [x] Exercise compute, database, object-storage, setup, session and cli-engine. Capture test identities and inspect a clean Compute build for unrelated group artifacts.
- [x] Check missing, unknown, wildcard and multiword inputs. Each must fail clearly without starting the workspace suite or treating input as shell syntax.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added `[tasks.group]` taking one literal suffix argument, validating it
(lowercase/digits/single hyphens only), and running
`cargo test --locked -p roci-<suffix>` offline in the loopback namespace.
No hard-coded member registry; Cargo resolves the package. Also taught
scripts/offline.sh to preserve CARGO_TARGET_DIR when set.

Verified at 68b5ea7 + this change:
- compute 2, database 4, object-storage 45, setup 24, session 11,
  cli-engine 55 tests passed, exit 0 each.
- Empty, wildcard, multiword, shell-punctuation and path inputs: exit 2
  with usage, no tests started. Unknown suffix: Cargo error exit 101.
  Missing argument: mise usage error exit 1.
- Clean CARGO_TARGET_DIR Compute build compiled only roci-compute plus
  transitive roci-cli-engine/command-data/oci-core; no sibling group
  artifacts.
