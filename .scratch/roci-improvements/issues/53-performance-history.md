# 53: Store historical performance results

**What to build:** Let maintainers retrieve comparable startup samples over time and extend the same storage format to additional benchmark families.

**Blocked by:** [45 — Benchmark executable startup](45-startup.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Performance regression testing · P1

## Implementation approach

1. Define a versioned record with metric, unit, workload, revision, timestamp, environment, profile, sample count and raw values. Import the startup benchmark first.
2. Store immutable run artifacts with an index and documented retention. Use stable run identities for retry handling and require compatible platform, workload and units for comparisons.

## Scope boundaries

Do not set regression thresholds or make future benchmark tickets blockers.

## Acceptance criteria and verification

- [ ] Ingest two revisions, retrieve their samples and recompute statistics from raw data. Reimport one run and check the index remains unambiguous.
- [ ] Reject malformed records and incompatible units. Keep valid but incomparable environments accessible without combining their histories.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
