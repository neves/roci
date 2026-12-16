# 58: Integrate dependency governance into CI

**What to build:** Give contributors a dedicated dependency check that distinguishes advisories, license review and source policy failures from compiler errors.

**Blocked by:** [55 — Introduce dependency advisory checks](55-advisories.md), [56 — Introduce dependency license checks](56-licenses.md), [57 — Enforce dependency source policies](57-dependency-sources.md)

**Status:** resolved

**Type:** CI

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Install the reviewed cargo-deny version and run the three accepted checks against the locked graph. Keep network-dependent database preparation outside the loopback-only test environment.
2. Label each result independently and preserve failure status across summary generation. Use read-only repository permissions and report tool or database failures distinctly.

## Scope boundaries

Keep exception approvals outside automated CI.

## Acceptance criteria and verification

- [x] Run clean and intentionally failing policy fixtures for each category. Confirm the affected package and remediation context appear in the job output.
- [x] Verify a policy failure cannot be hidden by another successful check, and compare repository and lockfile state before and after the job.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added dedicated `dependencies` job to .github/workflows/check.yml
(read-only contents permission, deny.toml added to trigger paths)
running `scripts/dependency-check.sh ci`: pinned cargo-deny install,
advisory database fetched online outside the offline check, then
advisories/licenses/sources/bans each labelled in a log group and
the job summary, aggregate exit status preserved. Tested revision
94cf711 + this change.

Verification:
- Clean local run: all four categories ok, exit 0, summary lines
  written; workflow YAML parses.
- Disposable fixture (exceptions removed, rsa 0.9 + GPL-3.0-only):
  advisories FAILED naming RUSTSEC-2023-0071, licenses FAILED naming
  GPL-3.0-only, sources/bans ok, aggregate exit 1 — failures not
  hidden by successes; summary recorded each result; lockfile
  byte-identical before/after. Source-category failure proven in
  ticket 57 fixture (exit 8).
- No Rust changes; compiler/coverage gates unaffected.

Limitations: hosted runner execution not observed (no push in this
batch); pinned binary is Linux x86_64, matching the CI runner.
