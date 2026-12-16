# 35: Centralize reference version pins

**What to build:** Give maintainers one authoritative source for the supported Python, OCI CLI and SDK versions used by generation and reference testing.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Type:** Tooling

**Workstream:** Automated Oracle OCI CLI upgrades · P1

## Implementation approach

1. Inventory version consumers and define a small machine-readable record for Python 3.12, OCI CLI 3.98.0 and SDK 2.194.0. Validate required fields and exact distribution pins.
2. Make preparation and generation tools consume that record. Add a consistency check for unavoidable duplicated declarations and distinguish historical snapshots from active configuration.

## Scope boundaries

Keep production Rust independent of Python. Do not upgrade the supported reference here.

## Acceptance criteria and verification

- [ ] Resolve all three versions through each active consumer and reproduce a representative existing fixture without changing its behavior.
- [ ] Test missing fields, incompatible interpreter and conflicting pins. Require a clear error before any accepted data is written.
- [ ] Follow the [shared verification rules](../spec.md#verification) for this change. Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments
