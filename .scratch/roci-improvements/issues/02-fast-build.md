# 02: Add fast development builds

**What to build:** Let contributors build the CLI with the existing fast profile using mise run build. A small command change should reuse unchanged dependencies.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Invoke Cargo from the workspace root with locked dependencies and the fast profile. Use the existing profile settings and forward Cargo’s output and exit status.
2. Document where the executable lands under both the default and an overridden Cargo target directory. Avoid imposing a compiler wrapper.

## Scope boundaries

Keep distribution builds and any profile tuning separate.

## Acceptance criteria and verification

- [ ] Start with a temporary empty target directory. Build, run the resulting version command and check the version against package metadata.
- [ ] Repeat without edits and confirm Cargo reports fresh dependencies. Force a compilation failure in a disposable copy and confirm the task fails.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
