# 91: Property-test pagination invariants

**What to build:** Protect paginated Object Storage listings against incomplete traversal, repeated cursors and processing beyond the last valid page.

**Blocked by:** [90 — Introduce property-based testing infrastructure](90-property-harness.md)

**Status:** ready-for-agent

**Type:** Testing

**Workstream:** Agent engineering and code quality · P1

## Implementation approach

1. Generate bounded sequences of opaque page tokens, names and errors. Include empty pages with a continuation, a terminal page, repeated tokens and cycles longer than one step. Keep the expected traversal in an independent small model.
2. Exercise the listing cursor logic and connect representative generated cases to the loopback request recorder. Bound the test harness independently of the implementation so a cursor regression fails promptly.

## Scope boundaries

Start with the Object Storage cursor contract. Do not impose it on unrelated OCI services or change reference-defined ordering and limits.

## Acceptance criteria and verification

- [ ] Check acyclic sequences visit each permitted page once and retain item order. Verify terminal responses produce no trailing request.
- [ ] Check repeated cursors and page failures terminate with the expected error. Confirm a failed listing is never treated as complete by a destructive consumer.
- [ ] Replay a minimized cycle and a successful multi-page case with recorded request targets. Keep the regression seed and run the relevant bulk tests.
- [ ] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
