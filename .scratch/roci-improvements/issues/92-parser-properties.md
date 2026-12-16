# 92: Property-test CLI parsing invariants

**What to build:** Detect changes in how the shared parser resolves equivalent invocations and rejects invalid combinations across generated and custom commands.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Build constrained argument generators using real command metadata. Select a small set of accepted equivalent option spellings, aliases and global flag placements from pinned cases. Include values with spaces and explicit empty strings.
2. Compare canonical path, effective values and remaining arguments for equivalent inputs. Generate malformed variants separately and compare first errors with independent examples from reference fixtures. Bound generated argument length and count.

## Scope boundaries

Only assume equivalence established by the reference. Preserve ordering of repeated values and distinguish omission from an explicit empty argument. Avoid starting Python for every generated input.

## Acceptance criteria and verification

- [ ] Verify canonical and alias forms plus supported flag placements agree for one generated route and one custom route. Include rc defaults overridden by explicit input.
- [ ] Check missing values, an unknown option and two simultaneous validation errors. Assert deterministic diagnostics and no premature request or file write.
- [ ] Reproduce a minimized failure using the seed and promote an externally visible example into isolated parity replay. Run full manifest_status for shared parser changes.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
