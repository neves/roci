# 03: Add release builds

**What to build:** Give maintainers a mise run release task that produces the same optimized standalone CLI as the distribution build.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Call the workspace’s locked release build from the repository root. Inherit the release profile, including ThinLTO, stripping and panic behavior.
2. Document the artifact location and distinguish compilation from packaging. Verify the command respects an alternate target directory.

## Scope boundaries

Do not change release settings, tag versions or trigger distribution.

## Acceptance criteria and verification

- [ ] Compare version, root help and nested command help with a direct locked release build at the same revision.
- [ ] Run a representative signed loopback case against the built binary. Confirm no fast-profile artifact was substituted and no archive was published.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
