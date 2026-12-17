# 81: Enforce workspace dependency boundaries

**What to build:** Give contributors an immediate, actionable failure when a workspace package takes a dependency that violates the agreed architecture.

**Blocked by:** None (can start immediately)

**Status:** resolved

**Type:** Architecture

**Workstream:** Agent engineering and code quality · P0

## Implementation approach

1. Read the locked Cargo metadata graph and resolve local package identities even when dependencies are renamed. Check direct production edges against the architecture guide. Treat the executable as the composition root, keep service groups independent, permit their engine and core dependencies and keep the engine independent of groups.
2. Account separately for build, development, optional and target-specific dependencies. Report the offending edge, its kind and permitted alternatives. Give new workspace members a clear classification error and run the check locally and in CI.

## Scope boundaries

Check direct edges only. Avoid treating transitive dependencies as direct imports or banning established test helpers. Command dispatch ownership belongs to 88.

## Acceptance criteria and verification

- [x] Run on the current workspace and compare the reported package roles with the documented architecture.
- [x] Feed synthetic metadata for a sibling import, a reverse core dependency and a renamed group dependency. Confirm each fails with both package names and the violated rule.
- [x] Verify an allowed group-to-core edge, a transitive dependency and a permitted test-only edge pass. An unclassified package must request review.
- [x] Follow the [shared verification rules](../spec.md#verification). Record the revision, exact checks, observed results and limitations in the answer, then update the [map](../map.md).

## Comments

## Answer

Built `scripts/check_workspace_boundaries.py`: reads locked Cargo
metadata (`cargo metadata --locked --no-deps`, or a saved document via
`--metadata` for rehearsals), resolves local package identities by
path so renamed dependencies still resolve, and checks direct edges
only — transitive dependencies are never treated as direct imports.
Roles: `roci` executable (composition root, may depend on every
workspace package), five command groups (compute, database,
object-storage, session, setup; may depend only on `roci-cli-engine`
and `roci-oci-core`), CLI engine (only `roci-command-data` and
`roci-oci-core`), command data and OCI core (no workspace imports).
Normal and build edges are enforced, including optional and
target-specific ones (reported with kind/rename/optional/target);
dev dependencies are accounted separately and exempt so test helpers
are not banned. Violations name both packages, their roles, the
violated rule and the permitted alternatives. An unclassified new
workspace member fails asking for an architecture review and
classification in the checker and `docs/architecture.md`. Wired into
`scripts/ci.sh`, exposed as `mise run boundaries`, documented in
`docs/architecture.md`. Tested revision: cdb37fb plus this change.

Verification:
- `python3 scripts/check_workspace_boundaries.py` on the current
  workspace: all 9 packages reported with roles matching
  `docs/architecture.md`, "workspace dependency boundaries OK", exit 0.
  Same result invoked from `crates/compute/` (nested directory).
- `python3 -m unittest discover -s scripts -p
  'test_check_workspace_boundaries.py'`: 10 tests OK, covering
  synthetic metadata for a sibling import, a reverse OCI-core
  dependency, an engine-imports-group edge and a renamed group
  dependency (each fails naming both packages and the rule), an
  allowed group-to-core edge, transitive-only presence, a permitted
  dev edge, build/optional/target-specific violations, external
  dependencies ignored, an unclassified package requesting review,
  and CLI exit codes 0/1 via `--metadata` files in a disposable
  directory.
- No Rust changed, so no coverage/parity rerun; the checker itself is
  exercised by the new unit tests in CI via `scripts/ci.sh`.

Limitations: direct edges only by design (command dispatch ownership
is ticket 88); dev-dependency crossings are permitted without
review; classification is a hand-maintained table that must be
updated when a group is added.
