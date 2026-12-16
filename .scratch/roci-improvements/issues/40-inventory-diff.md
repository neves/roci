# 40: Compare command inventories

**What to build:** Identify added, removed and rerouted commands between the accepted and candidate references.

**Blocked by:** [39 — Build isolated candidate reference environments](39-candidate-environment.md)

**Status:** ready-for-agent

**Type:** Reporting

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Run the existing inventory extraction under each explicit interpreter against isolated output locations. Preserve canonical paths, aliases, routing classification and version metadata.
2. Join on exact canonical command paths and compare route metadata separately. Reject duplicate paths and avoid inferring renames from similar names.

## Scope boundaries

Leave option-level differences to 41 and keep the accepted inventory untouched.

## Acceptance criteria and verification

- [ ] Compare synthetic inventories containing additions, removals, a route change and reordered inputs. Verify stable machine-readable output and totals.
- [ ] Compare an environment to itself for an empty diff. Check a failed extraction cannot be interpreted as mass command removal.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
