# 13: Extract Database commands

**What to build:** Run Database listing and patch preflight through an independent Database crate.

**Blocked by:** [11 — Measure compilation isolation](11-isolation.md)

**Status:** resolved

**Type:** Refactoring

## Acceptance criteria

- [x] Preserve DB Home resolution, pagination, filters and result limits for database listing. Compare explicit and inferred inputs.
- [x] Replay successful and failing patch preflight. Verify failed resolution prevents mutation and successful calls retain their signed request sequence.
- [x] Remove superseded Database adapters. Run focused crate tests and verify a Database-only edit leaves Object Storage and the engine fresh.
- [x] Complete the applicable [verification steps](../spec.md#verification) and record evidence in the ticket.

## Comments

## Answer

New unpublished `roci-database` crate (crates/database) owns database
listing (DB Home resolution, pagination, filters, overall limit) and patch
preflight (blank-ID validation, DB Home lookup, signed-request
preparation), moved unchanged from src/database/ (deleted). Depends only
on roci-cli-engine, roci-oci-core, serde_json. Executable registers
DatabaseHandler for `db database list` and `db patch* by-database`;
ExecutionHooks listing/patch delegates to the crate, so failed resolution
still prevents mutation and successful calls keep their signed sequence.
Lockfile delta is edges only.
Verified before commit, offline: fmt clean; clippy workspace clean;
cargo test -p roci-database 4 passed; roci lib 10 + bin 55 passed;
parity database_ group 10 passed (patch resolve/reject/validation-order,
list homes/limit/empty/pages/filters).
Freshness: comment edit in crates/database rebuilt only roci-database and
roci; engine and Object Storage stayed fresh (probe reverted).
