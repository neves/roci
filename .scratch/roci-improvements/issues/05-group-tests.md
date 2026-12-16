# 05: Add focused command-group testing

**What to build:** Let contributors run mise run group followed by a package suffix such as object-storage, without testing sibling services.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Accept one literal positional argument, resolve the roci-prefixed package through Cargo and select only that package. Preserve hyphens and reject patterns that could select multiple packages.
2. Use the normal locked test profile and retain package-specific test failures. Document the difference between compiling transitive dependencies and running sibling tests.

## Scope boundaries

Avoid a second hard-coded registry of workspace members.

## Acceptance criteria and verification

- [ ] Exercise compute, database, object-storage, setup, session and cli-engine. Capture test identities and inspect a clean Compute build for unrelated group artifacts.
- [ ] Check missing, unknown, wildcard and multiword inputs. Each must fail clearly without starting the workspace suite or treating input as shell syntax.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
