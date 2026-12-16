# Independently buildable command groups

[Ticket map](map.md)

## Goal

A contributor editing a custom command should be able to build and test its group independently. A full CLI build should reuse unchanged sibling crates. Roci continues to ship as one standalone executable. Relinking and release ThinLTO can still cost time, so measure the whole edit-to-executable cycle.

## Scope

Keep generated operations together in the command data crate and reuse OCI core. Extract shared CLI behavior behind working command paths. The executable composes command groups, and the engine must remain usable without depending on those groups. Keep existing routes available during migration and retire each adapter when its final caller moves.

Pilot Object Storage first. Compare repeatable local builds against the pre-extraction revision before expanding to Compute, Database, Setup and Session. Use Cargo freshness evidence alongside elapsed time. Runner queue times and compiler cache hits alone cannot demonstrate isolation. If the pilot is inconclusive, record the findings in ticket 11 and revisit the design before expanding.

## Verification

- For documentation and measurement work, validate links, assumptions and reproducibility. Record the revision and any limitations.
- For implementation work, keep each migration independently buildable and CI green. Run focused package tests and replay affected commands against the recorded OCI CLI 3.98.0 cases for Python 3.12. Preserve exit status, stdout, stderr, signed requests, validation order and side effects.
- Use temporary credentials and loopback fixtures in the repository’s offline Linux network namespace. Run the full manifest_status replay for shared execution or command data changes. Keep workspace coverage requirements intact and check that moved tests still run.
- Follow the [development instructions](../../README.md#development) and [compatibility notes](../../docs/compatibility.md). Record commands, outcomes and any blocked checks under Answer. Never treat a skipped check as a pass.
