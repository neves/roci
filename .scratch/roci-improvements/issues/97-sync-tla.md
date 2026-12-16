# 97: Model Object Storage synchronization with TLA+

**What to build:** Check whether concurrent sync workers can reach a deletion step before all required listing and transfer conditions hold.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Research

**Workstream:** Agent engineering and code quality · P2

## Implementation approach

1. Model listing pages, pending and completed workers, failures, dry-run mode, selected paths and deletion eligibility in a small TLA+ specification. Map each action to an observed implementation event in both sync directions.
2. Define invariants for incomplete listings, failed transfers, filtered entries and dry runs. Explore finite configurations with different completion orders, including a late failure. Include a reachable successful deletion so the invariant cannot pass vacuously.

## Scope boundaries

Keep the model independent of the Rust property harness. Document abstractions such as bounded item counts and excluded filesystem behavior. A model check alone cannot certify the implementation.

## Acceptance criteria and verification

- [ ] Run the model checker for the documented bounds and record state counts, tool version and invariant outcomes. Include an explicit successful sync trace.
- [ ] Remove one deletion precondition in a temporary model and show a counterexample. Translate its event order into an existing or new loopback regression scenario.
- [ ] Compare model decisions with representative Rust traces and record mismatches or modeling assumptions. Recommend whether the model merits continued maintenance.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
