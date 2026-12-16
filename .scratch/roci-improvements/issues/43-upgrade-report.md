# 43: Produce differential upgrade reports

**What to build:** Explain how a candidate changes observable CLI behavior and which Roci cases need attention.

**Blocked by:** [42 — Stage candidate operation and fixture regeneration](42-candidate-generation.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Replay equivalent cases against the supported and candidate references with matching fixture responses and isolated homes. Compare Roci with each available expectation for affected paths.
2. Classify status, output, validation order, signed request and file differences. Separate new or removed commands from comparisons with two valid outcomes. Include reproducible case identifiers.

## Scope boundaries

Keep all candidate expectations staged for review.

## Acceptance criteria and verification

- [ ] Inject controlled output, request and validation changes. Verify the report attributes each difference to the right reference pair without exposing temporary credentials.
- [ ] Run equivalent references for an empty semantic diff and fail one replay to confirm missing evidence remains explicit. Include enough seed and version data to reproduce a result.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
