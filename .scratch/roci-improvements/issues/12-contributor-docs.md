# 12: Refresh developer and agent documentation

**What to build:** Give new contributors and agents an accurate route from a command name to its owning crate, local build and relevant verification tasks.

**Blocked by:** [02 — Add fast development builds](02-fast-build.md), [03 — Add release builds](03-release-build.md), [04 — Add workspace testing](04-workspace-tests.md), [05 — Add focused command-group testing](05-group-tests.md), [06 — Add formatting and lint tasks](06-lint.md), [07 — Add offline dependency preparation](07-fetch.md), [08 — Add full offline parity task](08-offline-parity.md), [09 — Add focused offline parity task](09-focused-parity.md), [10 — Add full local CI task](10-local-ci.md), [11 — Add developer environment diagnostics](11-developer-doctor.md)

**Status:** ready-for-agent

**Type:** Documentation

**Workstream:** Developer experience · P0

## Implementation approach

1. Audit the README, architecture guide and agent instructions against current Cargo metadata and dispatch. Replace obsolete pre-migration locations and future-tense migration guidance.
2. Document a clean setup, online preparation, focused tests, full replay and CI. Pair mise tasks with working direct alternatives and distinguish Linux-only steps from portable commands.

## Scope boundaries

Do not change runtime requirements or imply contributors must install the Python reference for recorded tests.

## Acceptance criteria and verification

- [ ] Follow the documented sequence in a clean checkout. Verify referenced paths, task names and links, then repeat a focused build and test without mise.
- [ ] Trace one generated command, one transfer and one setup command through the revised guidance. Record any platform steps that could not be exercised.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
