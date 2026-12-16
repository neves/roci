# 86: Detect disabled and weakened tests

**What to build:** Make loss of regression protection visible in review even when the remaining suite still passes.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Compare test discovery and changed test definitions against a base revision. Identify removed or newly ignored tests, narrower selection, dropped fixture assertions and changes that bypass a required comparison. Match moved tests by stable identity where possible.
2. Separate measurable execution loss from heuristic warnings about test strength. Provide a review report with old and new evidence. Require explicit handling of confirmed losses and keep ambiguous edits advisory. Reuse required-test evidence from 83 when available.

## Scope boundaries

Avoid a universal assertion-count threshold. A syntactic diff cannot establish semantic equivalence. Do not flag routine moves as intentional weakening.

## Acceptance criteria and verification

- [ ] Use disposable examples with a new ignore marker, removed assertion, early return and narrowed test filter. Record the expected severity and diagnostic for each.
- [ ] Move a test between crates and replace multiple assertions with one equivalent helper. Confirm these remain reviewable without an automatic failure based only on line counts.
- [ ] Verify absent base history or failed discovery is surfaced as incomplete analysis. Compare normal execution time and document false positives before enabling mandatory rules.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
