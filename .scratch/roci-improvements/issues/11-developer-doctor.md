# 11: Add developer environment diagnostics

**What to build:** Give developers a read-only mise run doctor command that explains which local tasks can run and what is missing.

**Blocked by:** [01 — Introduce mise toolchain configuration](01-mise-toolchain.md)

**Status:** resolved

**Type:** Tooling

**Workstream:** Developer experience · P0

## Implementation approach

1. Group probes by build, reference, isolated test and coverage capabilities. Inspect selected Rust components, Python version, cargo-llvm-cov, strace, ip, unshare and the supported SoftHSM library locations and override.
2. Check actual user and network namespace creation in a temporary process. Report missing or unusable tools separately from optional recommendations such as sccache. Document exit semantics.

## Scope boundaries

Keep contributor tooling separate from the end-user profile diagnostics in 74.

## Acceptance criteria and verification

- [x] Run with all prerequisites present and then hide one tool at a time using isolated test paths. Check the reported capability, remediation and exit status.
- [x] Simulate denied namespace creation and an invalid module override. Confirm diagnostics neither install anything nor inspect real OCI credentials.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added scripts/doctor.sh + `[tasks.doctor]`: read-only probes grouped by
build / reference / isolated tests / coverage — cargo, rustc, fmt/clippy
components, Python 3.12, unshare/ip/strace, actual namespace creation,
SoftHSM locations + ROCI_TEST_SOFTHSM override, cargo-llvm-cov and
llvm-tools. sccache is an optional note. Exit 0 = all required present,
1 = something required missing/unusable. Installs nothing, never reads
OCI credentials. Separate from end-user diagnostics (ticket 74).

Verified at c25956b + this change:
- All prerequisites present: every probe ok, exit 0 (sccache note only).
- strace hidden via restricted PATH: MISSING with remediation, exit 1.
- Denied namespace (fake unshare): MISSING namespace creation, exit 1.
- Invalid ROCI_TEST_SOFTHSM override: MISSING with fix guidance, exit 1.
