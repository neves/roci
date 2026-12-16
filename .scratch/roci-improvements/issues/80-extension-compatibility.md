# 80: Verify Roci extension compatibility

**What to build:** Show that Roci extensions remain discoverable while preserving the pinned OCI command surface and established error behavior.

**Blocked by:** [74 — Introduce roci doctor](74-doctor.md), [75 — Add machine-readable doctor results](75-doctor-json.md), [76 — Introduce shell completion generation](76-completion.md), [77 — Introduce command compatibility inspection](77-compatibility-command.md), [78 — Add offline command search](78-offline-search.md), [79 — Improve self-update diagnostics](79-update-diagnostics.md)

**Status:** ready-for-agent

**Type:** Verification

**Workstream:** User-facing improvements · P2

## Implementation approach

1. Inventory extension names, aliases and help entries. Compare them against upstream canonical paths and exercise collisions, global flags, invalid arguments and nested help.
2. Run each extension through the packaged executable with temporary configuration. Document supported syntax, status semantics, offline behavior and the distinction between Roci features and upstream commands.

## Scope boundaries

Record final evidence and remaining platform gaps. Avoid adding further extensions during qualification.

## Acceptance criteria and verification

- [ ] Replay the complete manifest and compare case and leaf classifications with the accepted baseline. Require unchanged upstream routing, output and request behavior.
- [ ] Run extension success and failure cases including structured diagnostics and check-only update. Verify no extension shadows an OCI route or changes the upstream inventory counts.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
