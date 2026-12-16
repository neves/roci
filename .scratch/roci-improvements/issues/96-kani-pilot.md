# 96: Evaluate bounded Rust verification with Kani

**What to build:** Determine whether bounded verification can check a real arithmetic invariant beyond the examples covered by ordinary tests, at acceptable maintenance cost.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Research

**Workstream:** Agent engineering and code quality · P2

## Implementation approach

1. Choose one pure multipart sizing calculation and document its valid input domain, integer widths, overflow behavior and postconditions. Build an opt-in Kani harness invoking the actual production calculation with symbolic inputs.
2. Check that a successful size is positive and representable and respects the part-count bound. Treat documented rejected inputs separately. Record toolchain, assumptions, proof limits, elapsed time and reproducible setup.

## Scope boundaries

Keep verification tooling optional and isolated from production dependencies and routine CI. Report unsupported operations and timeouts as inconclusive results.

## Acceptance criteria and verification

- [ ] Show valid and rejected inputs are reachable under the assumptions. Run the harness and distinguish proven conditions, counterexamples and unverified paths.
- [ ] Introduce a controlled boundary defect in a disposable copy and reproduce the counterexample as an ordinary Rust test. Confirm the original calculation passes that example.
- [ ] Document a recommendation to adopt, narrow or defer Kani based on measured coverage, setup burden and runtime. Do not claim a whole-program proof.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
