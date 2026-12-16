# 58: Integrate dependency governance into CI

**What to build:** Give contributors a dedicated dependency check that distinguishes advisories, license review and source policy failures from compiler errors.

**Blocked by:** [55 — Introduce dependency advisory checks](55-advisories.md), [56 — Introduce dependency license checks](56-licenses.md), [57 — Enforce dependency source policies](57-dependency-sources.md)

**Status:** ready-for-agent

**Type:** CI

**Workstream:** Security and supply chain · P1

## Implementation approach

1. Install the reviewed cargo-deny version and run the three accepted checks against the locked graph. Keep network-dependent database preparation outside the loopback-only test environment.
2. Label each result independently and preserve failure status across summary generation. Use read-only repository permissions and report tool or database failures distinctly.

## Scope boundaries

Keep exception approvals outside automated CI.

## Acceptance criteria and verification

- [ ] Run clean and intentionally failing policy fixtures for each category. Confirm the affected package and remediation context appear in the job output.
- [ ] Verify a policy failure cannot be hidden by another successful check, and compare repository and lockfile state before and after the job.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
