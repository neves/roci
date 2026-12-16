# 14: Generate service-level compatibility summaries

**What to build:** Show maintainers how many commands each service has verified and where coverage is missing, including services with no gaps.

**Blocked by:** [13 — Export machine-readable parity results](13-parity-json.md)

**Status:** resolved

**Type:** Reporting

**Workstream:** Compatibility reporting and gap reduction · P0

## Implementation approach

1. Use the pinned inventory’s top-level service and canonical leaf identity. Aggregate the report once per leaf, retaining the distinction between missing, failed, partial and verified results.
2. Define the denominator and rounding explicitly. Keep engine keys and individual case totals outside command percentages. Sort service names deterministically.

## Scope boundaries

Do not infer support for every option from a single verified response.

## Acceptance criteria and verification

- [x] Check a fixture with two cases for one command, a fully verified service and a service with no cases. Confirm the latter still appears.
- [x] Reconcile all service totals to the inventory. Reject duplicate or unknown identities and never report a partial run as complete.
- [x] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Added scripts/compatibility_report.py with a `summary` subcommand that
reads a schema-version-1 parity report (ticket 13) and aggregates once
per leaf by top-level service (first token of the canonical path).
Denominator is the pinned leaf count per service; verified_percent is
verified/total at one decimal, rounded half-up. Columns keep verified,
partial (request-only + error-only), untested, missing and failed
distinct; engine keys and case totals stay outside command percentages,
and a verified leaf does not imply every option is supported. Services
with only missing leaves still appear; rows sort by service name.
Validation rejects duplicate identities, unknown kind/classification,
unsupported schema and totals that do not reconcile with entries; a
failed/incomplete report yields complete=false, never a complete
summary.

Verification:
- python3 -m unittest discover -s scripts -p 'test_*.py': 5 passed
  (new scripts/test_compatibility_report.py): two cases for one command
  counted once, fully verified service at 100.0%, no-case service
  present, partial-run handling, duplicate/unknown/unreconciled
  rejection, half-up rounding.
- Against the full-run report from ticket 13: 178 services, totals
  reconcile to 9397 pinned leaves, complete=true.
- Intentional failures: malformed and missing report files exit 1 with
  a diagnostic.
Limitation: service is the first path token, matching the pinned
inventory's top-level naming; finer grouping is out of scope.
