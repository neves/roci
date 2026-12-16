# 85: Validate generated operation and fixture consistency

**What to build:** Detect drift between the checked-in generated operation records and their replay cases before accepting a change to command data.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Compatibility

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Validate both record streams independently before building lookup tables. Enforce unique ordered canonical paths, parseable payloads and exact pairing within the generated set. Reconcile identities with the pinned inventory while allowing custom routes that reuse generated operations.
2. Reuse the generator’s method, success and path rules, including multi-step cases where the effective request is a later page. Report both sides of mismatches. Run the check against committed data independently of generation.

## Scope boundaries

This check establishes structural consistency. Reference correctness belongs to 84. Do not regenerate data or require all inventory entries to be generated.

## Acceptance criteria and verification

- [ ] Check the full corpus and a small fixture containing default GET, explicit methods, a multi-step lookup and a legitimate custom override.
- [ ] Inject missing and extra cases, duplicate keys, unsorted paths, malformed records and method drift. Verify each fails with the offending identity or line.
- [ ] Run isolated manifest_status after integrating the check. Show an unrelated custom route is not incorrectly counted as a missing generated pair.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
