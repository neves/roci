# 75: Add machine-readable doctor results

**What to build:** Let automation consume stable diagnostic findings without parsing human messages.

**Blocked by:** [74 — Introduce roci doctor](74-doctor.md)

**Status:** ready-for-agent

**Type:** Feature

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Render the same diagnosis result through a documented JSON mode. Include stable finding codes, severity, safe context, message and suggested action. Define ordering and status semantics.
2. Keep human output as the default and reserve stdout for valid structured output in JSON mode. Ensure formatting errors cannot be mistaken for healthy results.

## Scope boundaries

Do not duplicate checks or alter the upstream-compatible profile command.

## Acceptance criteria and verification

- [ ] Parse JSON for healthy, warning and failing fixtures. Compare finding identities and exit statuses with equivalent human runs and validate deterministic ordering.
- [ ] Use values requiring JSON escaping and synthetic secrets. Verify escaping, redaction and absence of progress text or duplicate diagnostics on stdout.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
