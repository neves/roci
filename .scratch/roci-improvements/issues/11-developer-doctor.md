# 11: Add developer environment diagnostics

**What to build:** Give developers a read-only mise run doctor command that explains which local tasks can run and what is missing.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Group probes by build, reference, isolated test and coverage capabilities. Inspect selected Rust components, Python version, cargo-llvm-cov, strace, ip, unshare and the supported SoftHSM library locations and override.
2. Check actual user and network namespace creation in a temporary process. Report missing or unusable tools separately from optional recommendations such as sccache. Document exit semantics.

## Scope boundaries

Keep contributor tooling separate from the end-user profile diagnostics in 74.

## Acceptance criteria and verification

- [ ] Run with all prerequisites present and then hide one tool at a time using isolated test paths. Check the reported capability, remediation and exit status.
- [ ] Simulate denied namespace creation and an invalid module override. Confirm diagnostics neither install anything nor inspect real OCI credentials.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
