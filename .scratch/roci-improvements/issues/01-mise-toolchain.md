# 01: Introduce mise toolchain configuration

**What to build:** Give contributors a project-local Rust stable and Python 3.12 environment. This removes dependence on whatever tool versions happen to be active globally.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Declare both tools in the root mise configuration. Follow the existing Rust toolchain and reference requirements, documenting how contributors review, trust and install the project configuration.
2. Resolve Cargo, rustc and Python from inside the checkout and record how to inspect their versions. Keep Python reference packages in a separate environment.

## Scope boundaries

Leave build tasks to 02–03 and reference package installation to 36.

## Acceptance criteria and verification

- [ ] Install with isolated mise state. Verify the Rust channel and Python minor version from the project and a nested directory.
- [ ] With mise deactivated and a normal Rust installation, build the locked CLI and run its version command. Confirm no global tool defaults changed.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
